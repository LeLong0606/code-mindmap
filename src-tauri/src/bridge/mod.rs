use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use crossbeam_channel::Receiver;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeMeta {
    pub port: u16,
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveFileEvent {
    pub rel_path: String,
    pub action: String,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub ts: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BridgeStatusPayload {
    pub connected: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone)]
pub enum BridgeMsg {
    Event(LiveFileEvent),
    Status(BridgeStatusPayload),
}

pub fn default_ale_meta_path() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".orca")
        .join("plugin-data")
        .join("agent-live-explorer")
        .join("ale-query.json")
}

pub fn spawn_bridge_thread<F>(initial_path: PathBuf, path_rx: Receiver<PathBuf>, emit: F)
where
    F: Fn(BridgeMsg) + Send + 'static,
{
    std::thread::spawn(move || {
        let mut meta_path = initial_path;
        let mut backoff_secs = 1u64;

        loop {
            while let Ok(next_path) = path_rx.try_recv() {
                meta_path = next_path;
                backoff_secs = 1;
            }

            match connect_and_stream(&mut meta_path, &path_rx, &emit) {
                Ok(()) => {
                    backoff_secs = 1;
                }
                Err(reason) => {
                    emit(BridgeMsg::Status(BridgeStatusPayload {
                        connected: false,
                        reason: Some(reason),
                    }));
                    let steps = backoff_secs * 4;
                    for _ in 0..steps {
                        if let Ok(next_path) = path_rx.try_recv() {
                            meta_path = next_path;
                            backoff_secs = 1;
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(250));
                    }
                    backoff_secs = match backoff_secs {
                        1 => 2,
                        _ => 5,
                    };
                }
            }
        }
    });
}

fn connect_and_stream<F>(
    meta_path: &mut PathBuf,
    path_rx: &Receiver<PathBuf>,
    emit: &F,
) -> Result<(), String>
where
    F: Fn(BridgeMsg),
{
    let bytes =
        fs::read(meta_path.as_path()).map_err(|_| "ale-query.json not found".to_string())?;
    let meta: BridgeMeta =
        serde_json::from_slice(&bytes).map_err(|_| "invalid ale-query.json".to_string())?;
    if meta.port == 0 || meta.token.is_empty() {
        return Err("empty port/token".to_string());
    }

    let addr: SocketAddr = ([127, 0, 0, 1], meta.port).into();
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))
        .map_err(|_| format!("ALE offline (port {})", meta.port))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

    let req = format!(
        "GET /v1/live-events HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nAccept: text/event-stream\r\n\r\n",
        meta.port, meta.token
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("write failed: {e}"))?;
    stream.flush().map_err(|e| format!("flush failed: {e}"))?;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .map_err(|e| format!("read status failed: {e}"))?;
    if !status_line.contains("200") {
        return Err(format!("HTTP {}", status_line.trim()));
    }

    loop {
        let mut hdr = String::new();
        reader
            .read_line(&mut hdr)
            .map_err(|e| format!("read header failed: {e}"))?;
        if hdr.trim().is_empty() {
            break;
        }
    }

    emit(BridgeMsg::Status(BridgeStatusPayload {
        connected: true,
        reason: None,
    }));

    loop {
        if let Ok(next_path) = path_rx.try_recv() {
            *meta_path = next_path;
            return Ok(());
        }
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => return Err("stream closed".to_string()),
            Ok(_) => {
                let trimmed = line.trim();
                if let Some(json_str) = trimmed.strip_prefix("data:") {
                    let payload = json_str.trim();
                    if let Ok(ev) = serde_json::from_str::<LiveFileEvent>(payload) {
                        emit(BridgeMsg::Event(ev));
                    }
                }
            }
            Err(ref e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(e) => return Err(format!("stream error: {e}")),
        }
    }
}

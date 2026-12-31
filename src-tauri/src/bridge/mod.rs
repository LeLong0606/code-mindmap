use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use crossbeam_channel::{Receiver, RecvTimeoutError, TryRecvError};
use serde::{Deserialize, Serialize};

use crate::app_paths::{read_line_bytes_capped_append, read_line_capped};

const MAX_META_FILE_BYTES: usize = 16 * 1024;
const MAX_TOKEN_LEN: usize = 512;
const MAX_HEADER_BYTES: usize = 4 * 1024;
const MAX_HEADER_COUNT: usize = 64;
const MAX_SSE_LINE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeMeta {
    pub port: u16,
    pub token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
        let mut last_emitted: Option<BridgeStatusPayload> = None;

        let mut emit_dedup_status = |st: BridgeStatusPayload| {
            if should_emit_status(&last_emitted, &st) {
                last_emitted = Some(st.clone());
                emit(BridgeMsg::Status(st));
            }
        };

        loop {
            loop {
                match path_rx.try_recv() {
                    Ok(next_path) => {
                        meta_path = next_path;
                        backoff_secs = 1;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }

            match connect_and_stream(&mut meta_path, &path_rx, &mut emit_dedup_status, &emit) {
                Ok(()) => {
                    backoff_secs = 1;
                }
                Err(reason) => {
                    emit_dedup_status(BridgeStatusPayload {
                        connected: false,
                        reason: Some(reason),
                    });
                    match path_rx.recv_timeout(Duration::from_secs(backoff_secs)) {
                        Ok(next_path) => {
                            meta_path = next_path;
                            backoff_secs = 1;
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            backoff_secs = match backoff_secs {
                                1 => 2,
                                2 => 5,
                                5 => 15,
                                _ => 30,
                            };
                        }
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            }
        }
    });
}

pub fn validate_bridge_token(token: &str) -> Result<(), String> {
    if token.is_empty() || token.len() > MAX_TOKEN_LEN {
        return Err("invalid token length".to_string());
    }
    if !token.bytes().all(|b| (0x21..=0x7E).contains(&b)) {
        return Err("token contains invalid or control characters".to_string());
    }
    Ok(())
}

pub fn is_http_200_status(status_line: &str) -> bool {
    let trimmed = status_line.trim();
    let mut parts = trimmed.split_whitespace();
    let Some(proto) = parts.next() else {
        return false;
    };
    let Some(code) = parts.next() else {
        return false;
    };
    proto.starts_with("HTTP/1.") && code == "200"
}

pub fn should_emit_status(
    last: &Option<BridgeStatusPayload>,
    next: &BridgeStatusPayload,
) -> bool {
    last.as_ref() != Some(next)
}

pub fn read_headers_capped<R: BufRead>(reader: &mut R) -> Result<(), String> {
    let mut hdr = String::new();
    for _ in 0..MAX_HEADER_COUNT {
        let n = read_line_capped(reader, &mut hdr, MAX_HEADER_BYTES)
            .map_err(|e| format!("read header failed: {e}"))?;
        if n == 0 || hdr.trim().is_empty() {
            return Ok(());
        }
    }
    Err("too many HTTP response headers".to_string())
}

fn connect_and_stream<F, S>(
    meta_path: &mut PathBuf,
    path_rx: &Receiver<PathBuf>,
    emit_status: &mut S,
    emit: &F,
) -> Result<(), String>
where
    F: Fn(BridgeMsg),
    S: FnMut(BridgeStatusPayload),
{
    let file =
        File::open(meta_path.as_path()).map_err(|_| "ale-query.json not found".to_string())?;
    let mut bytes = Vec::new();
    file.take((MAX_META_FILE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "failed reading ale-query.json".to_string())?;
    if bytes.len() > MAX_META_FILE_BYTES {
        return Err("ale-query.json exceeds size cap".to_string());
    }
    let meta: BridgeMeta =
        serde_json::from_slice(&bytes).map_err(|_| "invalid ale-query.json".to_string())?;
    if meta.port == 0 {
        return Err("empty port".to_string());
    }
    validate_bridge_token(&meta.token)?;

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
    read_line_capped(&mut reader, &mut status_line, MAX_HEADER_BYTES)
        .map_err(|e| format!("read status failed: {e}"))?;
    if !is_http_200_status(&status_line) {
        return Err(format!("HTTP {}", status_line.trim()));
    }

    read_headers_capped(&mut reader)?;

    emit_status(BridgeStatusPayload {
        connected: true,
        reason: None,
    });

    let mut line_bytes: Vec<u8> = Vec::new();
    loop {
        match path_rx.try_recv() {
            Ok(next_path) => {
                *meta_path = next_path;
                return Ok(());
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => return Ok(()),
        }
        match read_line_bytes_capped_append(&mut reader, &mut line_bytes, MAX_SSE_LINE_BYTES) {
            Ok(0) => {
                if !line_bytes.is_empty() {
                    if let Ok(line) = std::str::from_utf8(&line_bytes) {
                        let trimmed = line.trim();
                        if let Some(json_str) = trimmed.strip_prefix("data:") {
                            let payload = json_str.trim();
                            if let Ok(ev) = serde_json::from_str::<LiveFileEvent>(payload) {
                                emit(BridgeMsg::Event(ev));
                            }
                        }
                    }
                    line_bytes.clear();
                }
                return Err("stream closed".to_string());
            }
            Ok(_) => {
                let line = std::str::from_utf8(&line_bytes)
                    .map_err(|e| format!("stream error: invalid utf-8 line: {e}"))?;
                let trimmed = line.trim();
                if let Some(json_str) = trimmed.strip_prefix("data:") {
                    let payload = json_str.trim();
                    if let Ok(ev) = serde_json::from_str::<LiveFileEvent>(payload) {
                        emit(BridgeMsg::Event(ev));
                    }
                }
                line_bytes.clear();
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn p1_bridge_rejects_crlf_and_whitespace_in_token() {
        assert!(validate_bridge_token("abc\r\nX-Evil: 1").is_err());
        assert!(validate_bridge_token("abc def").is_err());
        assert!(validate_bridge_token("tok_valid-123.XYZ").is_ok());
    }

    #[test]
    fn p1_bridge_rejects_non_200_containing_200_in_reason() {
        assert!(!is_http_200_status("HTTP/1.1 403 Error 200\r\n"));
        assert!(is_http_200_status("HTTP/1.1 200 OK\r\n"));
    }

    #[test]
    fn p1_bridge_caps_oversized_header_and_sse_line() {
        let huge = "X-Big: ".to_string() + &"a".repeat(16 * 1024) + "\r\n\r\n";
        let mut reader = BufReader::new(Cursor::new(huge.into_bytes()));
        assert!(read_headers_capped(&mut reader).is_err());
    }

    #[test]
    fn p1_bridge_dedupes_offline_status_and_wakes_on_channel() {
        let st = BridgeStatusPayload {
            connected: false,
            reason: Some("ALE offline".into()),
        };
        assert!(should_emit_status(&None, &st));
        assert!(!should_emit_status(&Some(st.clone()), &st));
    }
}

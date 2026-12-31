use std::fs::{self, File};
use std::io::{self, BufRead, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(32);
    for b in digest.iter().take(16) {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

pub fn sha256_full_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in &digest {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Resolves the per-user private local data directory for Code MindMap.
/// Falls back to a user-scoped home directory when invoked outside Tauri (e.g. `--mcp` or tests).
pub fn app_local_data_dir() -> PathBuf {
    let base = default_user_data_base();
    let dir = base.join("CodeMindMap").join("data");
    ensure_private_dir(&dir);
    dir
}

/// Resolves the per-user private cache directory for Code MindMap.
pub fn app_private_cache_dir() -> PathBuf {
    let base = default_user_cache_base();
    let dir = base.join("CodeMindMap").join("cache");
    ensure_private_dir(&dir);
    dir
}

fn default_user_data_base() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(p) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(p);
        }
        if let Some(p) = std::env::var_os("APPDATA") {
            return PathBuf::from(p);
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Library").join("Application Support");
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            return PathBuf::from(xdg);
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".local").join("share");
        }
    }
    std::env::temp_dir().join("code-mindmap-private-data")
}

fn default_user_cache_base() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(p) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(p);
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Library").join("Caches");
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME") {
            return PathBuf::from(xdg);
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".cache");
        }
    }
    std::env::temp_dir().join("code-mindmap-private-cache")
}

pub fn ensure_private_dir(dir: &Path) {
    let _ = fs::create_dir_all(dir);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
}

/// Appends raw bytes up to `max_bytes` total into `buf` from a line-delimited
/// reader, preserving partial multi-byte UTF-8 sequences across
/// `WouldBlock`/`TimedOut` retries until `\n`, EOF, or `max_bytes` overflow.
pub fn read_line_bytes_capped_append<R: BufRead>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max_bytes: usize,
) -> io::Result<usize> {
    if buf.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("line exceeded maximum allowed length of {max_bytes} bytes"),
        ));
    }
    let remaining = max_bytes - buf.len();
    let mut limited = reader.by_ref().take((remaining + 1) as u64);
    let n = limited.read_until(b'\n', buf)?;
    if buf.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("line exceeded maximum allowed length of {max_bytes} bytes"),
        ));
    }
    Ok(n)
}

/// Reads at most `max_bytes` from a line-delimited reader, returning an explicit error if exceeded.
pub fn read_line_capped<R: BufRead>(
    reader: &mut R,
    buf: &mut String,
    max_bytes: usize,
) -> io::Result<usize> {
    buf.clear();
    let mut raw = Vec::new();
    let n = read_line_bytes_capped_append(reader, &mut raw, max_bytes)?;
    let text = String::from_utf8(raw)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    *buf = text;
    Ok(n)
}

pub fn read_confined_bytes_capped_canon(
    canon_root: &Path,
    path: &Path,
    max_bytes: usize,
) -> io::Result<(Vec<u8>, bool)> {
    let canon_file = fs::canonicalize(path)?;
    if !canon_file.starts_with(canon_root) || !canon_file.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "path escapes workspace root or is not a regular file",
        ));
    }
    let file = File::open(&canon_file)?;
    let mut buf = Vec::new();
    file.take((max_bytes + 1) as u64).read_to_end(&mut buf)?;
    let truncated = buf.len() > max_bytes;
    if truncated {
        buf.truncate(max_bytes);
    }
    Ok((buf, truncated))
}

pub fn read_confined_bytes_capped(
    root: &Path,
    path: &Path,
    max_bytes: usize,
) -> io::Result<(Vec<u8>, bool)> {
    let canon_root = fs::canonicalize(root)?;
    read_confined_bytes_capped_canon(&canon_root, path, max_bytes)
}

pub fn read_confined_file_capped(
    root: &Path,
    path: &Path,
    max_bytes: usize,
) -> io::Result<(String, bool)> {
    let (bytes, truncated) = read_confined_bytes_capped(root, path, max_bytes)?;
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if truncated && text.ends_with('\u{FFFD}') {
        // Trim partial multi-byte UTF-8 replacement char at cut boundary if raw tail was valid UTF-8 prefix
        text.pop();
    }
    Ok((text, truncated))
}

pub fn read_file_prefix_capped(path: &Path, max_bytes: usize) -> io::Result<(Vec<u8>, bool)> {
    let file = File::open(path)?;
    let mut buf = Vec::new();
    file.take((max_bytes + 1) as u64).read_to_end(&mut buf)?;
    let truncated = buf.len() > max_bytes;
    if truncated {
        buf.truncate(max_bytes);
    }
    Ok((buf, truncated))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

    #[test]
    fn p2_read_file_content_blocks_symlink_escape_and_truncates_over_cap() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("repo");
        let outside = tmp.path().join("secret.txt");
        fs::create_dir_all(&root).unwrap();
        fs::write(&outside, b"secret").unwrap();
        assert!(read_confined_file_capped(&root, &outside, 1024).is_err());

        let inside = root.join("big.txt");
        fs::write(&inside, "a".repeat(200)).unwrap();
        let (txt, truncated) = read_confined_file_capped(&root, &inside, 64).unwrap();
        assert!(truncated);
        assert_eq!(txt.len(), 64);
    }

    struct ChunkedTimeoutReader {
        steps: std::collections::VecDeque<io::Result<Vec<u8>>>,
    }

    impl Read for ChunkedTimeoutReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.steps.pop_front() {
                Some(Ok(chunk)) => {
                    let n = chunk.len().min(buf.len());
                    buf[..n].copy_from_slice(&chunk[..n]);
                    if n < chunk.len() {
                        self.steps.push_front(Ok(chunk[n..].to_vec()));
                    }
                    Ok(n)
                }
                Some(Err(e)) => Err(e),
                None => Ok(0),
            }
        }
    }

    #[test]
    fn read_line_bytes_capped_append_preserves_multibyte_utf8_across_timed_out() {
        let full = "data: {\"relPath\":\"src/Việt.ts\",\"action\":\"edit\"}\n".as_bytes();
        // Split right inside the 3-byte UTF-8 character 'ệ'
        let split_idx = full.windows(3).position(|w| w == "ệ".as_bytes()).unwrap() + 1;
        let reader = ChunkedTimeoutReader {
            steps: std::collections::VecDeque::from([
                Ok(full[..split_idx].to_vec()),
                Err(io::Error::new(io::ErrorKind::TimedOut, "timed out")),
                Ok(full[split_idx..].to_vec()),
            ]),
        };
        let mut buf_reader = BufReader::new(reader);
        let mut line_bytes = Vec::new();

        let first = read_line_bytes_capped_append(&mut buf_reader, &mut line_bytes, 1024);
        assert_eq!(first.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert_eq!(line_bytes, full[..split_idx]);

        let n = read_line_bytes_capped_append(&mut buf_reader, &mut line_bytes, 1024).unwrap();
        assert!(n > 0);
        assert_eq!(
            std::str::from_utf8(&line_bytes).unwrap(),
            "data: {\"relPath\":\"src/Việt.ts\",\"action\":\"edit\"}\n"
        );

        // Enforce cap across partial accumulation
        let reader2 = ChunkedTimeoutReader {
            steps: std::collections::VecDeque::from([
                Ok(b"12345".to_vec()),
                Err(io::Error::new(io::ErrorKind::TimedOut, "timed out")),
                Ok(b"67890\n".to_vec()),
            ]),
        };
        let mut buf_reader2 = BufReader::new(reader2);
        let mut line2 = Vec::new();
        assert_eq!(
            read_line_bytes_capped_append(&mut buf_reader2, &mut line2, 8)
                .unwrap_err()
                .kind(),
            io::ErrorKind::TimedOut
        );
        let overflow = read_line_bytes_capped_append(&mut buf_reader2, &mut line2, 8);
        assert_eq!(overflow.unwrap_err().kind(), io::ErrorKind::InvalidData);
    }
}

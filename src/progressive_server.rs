//! Minimal local HTTP server that serves progressively downloaded media files.
//!
//! The download task appends bytes to a `.part` file and publishes how many
//! bytes are available (and the final size once known). libmpv reads from this
//! local endpoint instead of opening a second network stream to YouTube, so
//! playback and the full-buffer download share the exact same bytes. When mpv
//! reads faster than the download, the response simply waits until more data
//! arrives; when the download is complete the `.part` is renamed to `.mp4`
//! and new requests are served from the final file.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Debug)]
pub struct ProgressiveFileState {
    pub part_path: PathBuf,
    pub final_path: PathBuf,
    pub downloaded: AtomicU64,
    pub total: AtomicU64,
    pub finished: AtomicBool,
    pub failed: AtomicBool,
}

impl ProgressiveFileState {
    pub fn new(part_path: PathBuf, final_path: PathBuf) -> Self {
        let existing = std::fs::metadata(&part_path)
            .map(|m| m.len())
            .unwrap_or(0);
        Self {
            part_path,
            final_path,
            downloaded: AtomicU64::new(existing),
            total: AtomicU64::new(0),
            finished: AtomicBool::new(false),
            failed: AtomicBool::new(false),
        }
    }

    pub fn mark_failed(&self) {
        self.failed.store(true, Ordering::Release);
        self.finished.store(true, Ordering::Release);
    }
}

/// Starts a loopback-only HTTP server for the given video/audio files.
/// Returns `(video_url, audio_url)`.
pub async fn start_progressive_server(
    video_state: Arc<ProgressiveFileState>,
    audio_state: Option<Arc<ProgressiveFileState>>,
) -> Option<(String, Option<String>)> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.ok()?;
    let port = listener.local_addr().ok()?.port();

    let accept_video = video_state.clone();
    let accept_audio = audio_state.clone();
    tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let v = accept_video.clone();
                    let a = accept_audio.clone();
                    tokio::spawn(async move {
                        handle_connection(stream, v, a).await;
                    });
                }
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        }
    });

    let base = format!("http://127.0.0.1:{port}");
    let video_url = format!("{base}/video");
    let audio_url = audio_state.as_ref().map(|_| format!("{base}/audio"));
    Some((video_url, audio_url))
}

async fn handle_connection(
    mut stream: TcpStream,
    video_state: Arc<ProgressiveFileState>,
    audio_state: Option<Arc<ProgressiveFileState>>,
) {
    let mut header_buf: Vec<u8> = Vec::with_capacity(2048);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if header_buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
        if header_buf.len() > 16 * 1024 {
            return;
        }
        let mut chunk = [0u8; 1024];
        let res = tokio::time::timeout_at(deadline, stream.read(&mut chunk)).await;
        match res {
            Ok(Ok(0)) => return,
            Ok(Ok(n)) => header_buf.extend_from_slice(&chunk[..n]),
            _ => return,
        }
    }

    let text = String::from_utf8_lossy(&header_buf);
    let mut lines = text.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let path = target.split('?').next().unwrap_or("");
    let range_header = lines.find_map(|line| {
        let (k, v) = line.split_once(':')?;
        if k.eq_ignore_ascii_case("range") {
            Some(v.trim().to_string())
        } else {
            None
        }
    });

    let (state, content_type) = if path.ends_with("/video") {
        (video_state, "video/mp4")
    } else if path.ends_with("/audio") {
        match audio_state {
            Some(s) => (s, "audio/mp4"),
            None => {
                let _ = write_simple_response(&mut stream, "404 Not Found", "text/plain", "not found").await;
                return;
            }
        }
    } else {
        let _ = write_simple_response(&mut stream, "404 Not Found", "text/plain", "not found").await;
        return;
    };

    // Wait until the downloader knows the final size. Usually this takes only
    // as long as the first CDN response headers.
    let wait_start = Instant::now();
    let total = loop {
        let total = state.total.load(Ordering::Acquire);
        if total > 0 {
            break total;
        }
        if state.failed.load(Ordering::Acquire) {
            let _ = write_simple_response(&mut stream, "503 Service Unavailable", "text/plain", "download failed").await;
            return;
        }
        if state.finished.load(Ordering::Acquire) {
            let done = state.downloaded.load(Ordering::Acquire);
            if done > 0 {
                break done;
            }
            let _ = write_simple_response(&mut stream, "503 Service Unavailable", "text/plain", "empty file").await;
            return;
        }
        if wait_start.elapsed() > Duration::from_secs(90) {
            let _ = write_simple_response(&mut stream, "503 Service Unavailable", "text/plain", "timeout").await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };

    let parsed_range = range_header.as_deref().and_then(|h| parse_range(h, total));
    if range_header.is_some() && parsed_range.is_none() {
        let resp = format!(
            "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let _ = stream.write_all(resp.as_bytes()).await;
        return;
    }

    let (status, start, end) = match parsed_range {
        Some((s, e)) => {
            if s >= total {
                let resp = format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                return;
            }
            ("206 Partial Content", s, e.min(total.saturating_sub(1)))
        }
        None => ("200 OK", 0, total.saturating_sub(1)),
    };

    if method.eq_ignore_ascii_case("HEAD") {
        let mut header = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\n",
            end.saturating_sub(start) + 1
        );
        if status.starts_with("206") {
            header.push_str(&format!("Content-Range: bytes {start}-{end}/{total}\r\n"));
        }
        header.push_str("Connection: close\r\n\r\n");
        let _ = stream.write_all(header.as_bytes()).await;
        return;
    }

    let mut header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\n",
        end.saturating_sub(start) + 1
    );
    if status.starts_with("206") {
        header.push_str(&format!("Content-Range: bytes {start}-{end}/{total}\r\n"));
    }
    header.push_str("Connection: close\r\n\r\n");
    if stream.write_all(header.as_bytes()).await.is_err() {
        return;
    }

    // Choose the file that currently holds the data. During download it is
    // the `.part` file; after completion (and on a platform where the rename
    // succeeded) it is the final `.mp4`. Existing open handles keep reading
    // the renamed file on Unix.
    let path = if state.part_path.exists() {
        state.part_path.clone()
    } else if state.final_path.exists() {
        state.final_path.clone()
    } else {
        return;
    };
    let mut file = match tokio::fs::File::open(&path).await {
        Ok(f) => f,
        Err(_) => match tokio::fs::File::open(&state.final_path).await {
            Ok(f) => f,
            Err(_) => return,
        },
    };
    if file.seek(tokio::io::SeekFrom::Start(start)).await.is_err() {
        return;
    }

    let mut pos = start;
    let mut buf = vec![0u8; 64 * 1024];
    while pos <= end {
        let available = state.downloaded.load(Ordering::Acquire);
        if pos < available {
            let remaining = end.saturating_sub(pos) + 1;
            let can_read = available.saturating_sub(pos).min(remaining);
            let to_read = can_read.min(buf.len() as u64) as usize;
            if to_read == 0 {
                break;
            }
            match file.read(&mut buf[..to_read]).await {
                Ok(0) => {
                    // The writer may not have flushed yet or the request can
                    // race with the rename; wait briefly before deciding.
                    if state.finished.load(Ordering::Acquire) {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(15)).await;
                    continue;
                }
                Ok(n) => {
                    if stream.write_all(&buf[..n]).await.is_err() {
                        return;
                    }
                    pos += n as u64;
                }
                Err(_) => break,
            }
        } else if state.finished.load(Ordering::Acquire) {
            break;
        } else {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    let _ = stream.flush().await;
}

fn parse_range(value: &str, total: u64) -> Option<(u64, u64)> {
    let spec = value.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (start_str, end_str) = first.split_once('-')?;
    if start_str.is_empty() {
        let suffix: u64 = end_str.trim().parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        Some((start, total.saturating_sub(1)))
    } else {
        let start: u64 = start_str.trim().parse().ok()?;
        let end = if end_str.trim().is_empty() {
            total.saturating_sub(1)
        } else {
            end_str.trim().parse().ok()?
        };
        if end < start {
            return None;
        }
        Some((start, end))
    }
}

async fn write_simple_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &str,
) -> std::io::Result<()> {
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(resp.as_bytes()).await
}

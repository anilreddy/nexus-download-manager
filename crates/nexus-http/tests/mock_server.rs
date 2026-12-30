//! Minimal local mock HTTP server for integration tests. It speaks just
//! enough HTTP/1.1 to exercise the engine: HEAD/GET, Range, redirects,
//! chunked bodies, flaky responses and disconnects. No external crates.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub fn byte_at(index: usize) -> u8 {
    (index % 251) as u8
}

fn body_chunk(start: usize, len: usize) -> Vec<u8> {
    (0..len).map(|i| byte_at(start + i)).collect()
}

#[derive(Debug, Default)]
pub struct ServerState {
    pub flaky_failures_left: usize,
    pub drop_once: bool,
    pub stall_once: bool,
    pub etag: String,
}

impl ServerState {
    pub fn new() -> Self {
        Self {
            flaky_failures_left: 0,
            drop_once: false,
            stall_once: false,
            etag: "\"v1\"".to_owned(),
        }
    }
}

pub struct MockServer {
    pub base_url: String,
    /// Shared mutable behaviour; used by tests that change server state
    /// mid-test. Not every test crate reads it.
    #[allow(dead_code)]
    pub state: Arc<Mutex<ServerState>>,
}

pub async fn start_server() -> MockServer {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(Mutex::new(ServerState::new()));
    let server_state = state.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let state = server_state.clone();
            tokio::spawn(async move {
                handle_connection(stream, state).await;
            });
        }
    });
    MockServer {
        base_url: format!("http://{addr}"),
        state,
    }
}

fn parse_range(header: Option<&str>, len: usize) -> Option<(usize, usize)> {
    let header = header?;
    let rest = header.strip_prefix("bytes=")?;
    let (start, end) = rest.split_once('-')?;
    let start: usize = start.parse().ok()?;
    let end: usize = if end.is_empty() {
        len.saturating_sub(1)
    } else {
        end.parse().ok()?
    };
    if start >= len || end < start {
        return None;
    }
    Some((start, end.min(len - 1)))
}

async fn handle_connection(mut stream: TcpStream, state: Arc<Mutex<ServerState>>) {
    let mut buffer = vec![0_u8; 8192];
    let mut request = Vec::new();
    loop {
        let Ok(read) = stream.read(&mut buffer).await else {
            return;
        };
        if read == 0 {
            return;
        }
        request.extend_from_slice(&buffer[..read]);
        if request.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
        if request.len() > 16_384 {
            return;
        }
    }
    let text = String::from_utf8_lossy(&request).into_owned();
    let mut lines = text.lines();
    let Some(request_line) = lines.next() else {
        return;
    };
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let path = parts.next().unwrap_or("/");
    let mut headers: HashMap<String, String> = HashMap::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let is_head = method.eq_ignore_ascii_case("HEAD");
    let range = parse_range(headers.get("range").map(String::as_str), 0);
    let _ = range;

    // Control endpoint used by tests to mutate server behaviour.
    if let Some(query) = path.strip_prefix("/__control") {
        let query = query.to_owned();
        {
            let mut guard = state.lock().unwrap();
            for pair in query.trim_start_matches('?').split('&') {
                if let Some((key, value)) = pair.split_once('=') {
                    match key {
                        "etag" => guard.etag = format!("\"{value}\""),
                        "flaky" => guard.flaky_failures_left = value.parse().unwrap_or(0),
                        "drop_once" => guard.drop_once = value == "1",
                        _ => {}
                    }
                }
            }
        }
        let _ = stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .await;
        return;
    }

    // Route bodies. Sizes are small enough to generate on the fly.
    let (size, accept_ranges, etag, last_modified): (usize, bool, String, bool) = match path {
        "/file" => (256 * 1024, true, state.lock().unwrap().etag.clone(), true),
        "/large" => (8 * 1024 * 1024, true, "\"large-v1\"".to_owned(), true),
        "/large-slow" => (
            8 * 1024 * 1024,
            true,
            state.lock().unwrap().etag.clone(),
            true,
        ),
        "/no-range" => (128 * 1024, false, "\"nr-v1\"".to_owned(), true),
        "/changing" => (512 * 1024, true, state.lock().unwrap().etag.clone(), true),
        "/chunked" | "/no-length" | "/redirect" | "/file-disposition" | "/flaky" => {
            (128 * 1024, true, "\"v1\"".to_owned(), true)
        }
        "/bad-range" => (1000, true, "\"v1\"".to_owned(), true),
        "/drop-once" => (128 * 1024, true, "\"v1\"".to_owned(), true),
        "/slow" => (512 * 1024, true, "\"v1\"".to_owned(), true),
        "/stall" => (512 * 1024, true, "\"stall-v1\"".to_owned(), true),
        _ => (0, false, String::new(), false),
    };

    if path == "/redirect" {
        let body = "HTTP/1.1 302 Found\r\nLocation: /file\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(body.as_bytes()).await;
        return;
    }
    if path == "/redirect-loop" {
        let body = "HTTP/1.1 302 Found\r\nLocation: /redirect-loop\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(body.as_bytes()).await;
        return;
    }
    if path == "/error404" {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await;
        return;
    }
    if path == "/error500" {
        let _ = stream
            .write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await;
        return;
    }
    if path == "/flaky" && !is_head {
        let should_fail = {
            let mut guard = state.lock().unwrap();
            if guard.flaky_failures_left > 0 {
                guard.flaky_failures_left -= 1;
                true
            } else {
                false
            }
        };
        if should_fail {
            let _ = stream
                .write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
            return;
        }
    }
    if path == "/drop-once" && !is_head {
        let should_drop = {
            let mut guard = state.lock().unwrap();
            if guard.drop_once {
                guard.drop_once = false;
                true
            } else {
                false
            }
        };
        if should_drop {
            // Send half the body, then close abruptly.
            let half = 64 * 1024;
            let headers = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n",
                128 * 1024
            );
            let _ = stream.write_all(headers.as_bytes()).await;
            let _ = stream.write_all(&body_chunk(0, half)).await;
            let _ = stream.shutdown().await;
            return;
        }
    }
    if path == "/bad-range" && method.eq_ignore_ascii_case("GET") {
        // Always answers a GET with a Content-Range that does not match
        // the requested range, so the engine must reject it.
        let body = "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 999-1098/1000\r\nContent-Length: 100\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(body.as_bytes()).await;
        let _ = stream.write_all(&body_chunk(0, 100)).await;
        return;
    }

    let range_header = headers.get("range").cloned();
    let (start, end) = if accept_ranges {
        match range_header.as_deref() {
            Some(header) => match parse_range(Some(header), size) {
                Some((start, end)) => (start, end),
                None => {
                    let _ = stream
                        .write_all(b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */0\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    return;
                }
            },
            None => (0, size.saturating_sub(1)),
        }
    } else {
        (0, size.saturating_sub(1))
    };
    let is_partial = start != 0 || end != size.saturating_sub(1);
    let body_len = end - start + 1;

    let mut header_lines = Vec::new();
    if is_partial {
        header_lines.push("HTTP/1.1 206 Partial Content".to_owned());
        header_lines.push(format!("Content-Range: bytes {start}-{end}/{size}"));
    } else {
        header_lines.push("HTTP/1.1 200 OK".to_owned());
    }
    if path != "/chunked" && path != "/no-length" {
        header_lines.push(format!("Content-Length: {body_len}"));
    }
    if accept_ranges {
        header_lines.push("Accept-Ranges: bytes".to_owned());
    }
    if !etag.is_empty() {
        header_lines.push(format!("ETag: {etag}"));
    }
    if last_modified {
        header_lines.push("Last-Modified: Wed, 01 Jan 2025 00:00:00 GMT".to_owned());
    }
    if path == "/file-disposition" {
        header_lines
            .push("Content-Disposition: attachment; filename*=UTF-8''caf%C3%A9.pdf".to_owned());
    }
    header_lines.push("Connection: close".to_owned());
    if path == "/chunked" {
        header_lines.push("Transfer-Encoding: chunked".to_owned());
    }
    let header_block = header_lines.join("\r\n") + "\r\n\r\n";
    if stream.write_all(header_block.as_bytes()).await.is_err() {
        return;
    }
    if is_head {
        return;
    }
    let stall = path == "/stall" && {
        let mut guard = state.lock().unwrap();
        if guard.stall_once {
            guard.stall_once = false;
            true
        } else {
            false
        }
    };
    if stall {
        let chunk_len = body_len.min(64 * 1024);
        if stream
            .write_all(&body_chunk(start, chunk_len))
            .await
            .is_err()
        {
            return;
        }
        let _ = stream.flush().await;
        // Keep the response open after one chunk so shutdown must checkpoint
        // an active transfer rather than a normally paused one.
        std::future::pending::<()>().await;
        return;
    }
    // Write the body in 64 KiB slices; slow routes drip.
    let slow = path == "/large-slow";
    let very_slow = path == "/slow";
    let mut offset = start;
    while offset <= end {
        let remaining = end - offset + 1;
        let chunk_len = remaining.min(64 * 1024);
        let chunk = body_chunk(offset, chunk_len);
        if path == "/chunked" {
            let frame = format!("{:x}\r\n", chunk.len());
            if stream.write_all(frame.as_bytes()).await.is_err() {
                return;
            }
            if stream.write_all(&chunk).await.is_err() {
                return;
            }
            if stream.write_all(b"\r\n").await.is_err() {
                return;
            }
        } else {
            if stream.write_all(&chunk).await.is_err() {
                return;
            }
        }
        offset += chunk_len;
        if slow {
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        if very_slow {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        }
    }
    if path == "/chunked" {
        let _ = stream.write_all(b"0\r\n\r\n").await;
    }
    let _ = stream.flush().await;
}

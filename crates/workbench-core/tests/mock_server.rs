// SPDX-License-Identifier: GPL-3.0-or-later
//! Minimal loopback HTTP mock server for client/draft tests (stdlib only).
#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct MockServer {
    pub base_url: String,
    pub requests: Arc<Mutex<Vec<String>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

fn read_request(stream: &mut TcpStream) -> String {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    // Read headers first.
    let mut header_end: usize = 0;
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = find_double_crlf(&buf) {
                    header_end = pos;
                    break;
                }
                if buf.len() > 65536 {
                    header_end = buf.len();
                    break;
                }
            }
            Err(_) => {
                header_end = buf.len();
                break;
            }
        }
    }
    let header_text = String::from_utf8_lossy(&buf[..header_end.min(buf.len())]).to_lowercase();
    let mut content_length: usize = 0;
    for line in header_text.lines() {
        if let Some(v) = line.strip_prefix("content-length:") {
            content_length = v.trim().parse().unwrap_or(0);
        }
    }
    let body_start = header_end;
    while buf.len() < body_start + content_length {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn find_double_crlf(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4)
}

impl MockServer {
    /// Serve the canned responses in order, one per accepted connection.
    pub fn start(responses: Vec<(u16, String)>) -> Self {
        Self::start_on(TcpListener::bind("127.0.0.1:0").unwrap(), responses)
    }

    pub fn start_on(listener: TcpListener, responses: Vec<(u16, String)>) -> Self {
        let addr = listener.local_addr().unwrap();
        let requests: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let req_clone = requests.clone();
        let handle = std::thread::spawn(move || {
            for (status, body) in &responses {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let req = read_request(&mut stream);
                        req_clone.lock().unwrap().push(req);
                        let resp = format!(
                            "HTTP/1.1 {status} Mock\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.flush();
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base_url: format!("http://{addr}"),
            requests,
            handle: Some(handle),
        }
    }

    pub fn request_count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    pub fn captured(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }

    pub fn finish(mut self) {
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Bind a listener with no accept loop: used to prove no socket is opened.
pub fn bound_listener_no_accept() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    (listener, format!("http://{addr}"))
}

pub fn assert_no_connection(listener: &TcpListener) {
    listener.set_nonblocking(true).unwrap();
    match listener.accept() {
        Ok((_stream, _addr)) => panic!("a TCP connection was opened but none was expected"),
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
        Err(e) => panic!("unexpected listener error: {e}"),
    }
}

//! The door for MCP clients: HTTP on this computer only, with a key. It only carries messages; they
//! are answered on the window's thread by [`MailstashApp::mcp`].

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use serde_json::Value;

use crate::*;

/// The port the program listens on while the server is on.
pub const MCP_PORT: u16 = 47811;
/// The file with the key a client has to show.
pub(crate) const MCP_KEY_FILE: &str = "mcp-token.txt";
/// The largest request read.
const MAX_BODY: usize = 1 << 20;
/// How long a request waits for the window to answer.
const ANSWER: Duration = Duration::from_secs(20);

type Request = (Value, Sender<Option<Value>>);
type Wake = Arc<dyn Fn() + Send + Sync>;

/// A running server; dropping it closes the port.
pub struct McpServer {
    port: u16,
    key: String,
    stop: Arc<AtomicBool>,
    requests: Receiver<Request>,
}

impl McpServer {
    /// Listens on `127.0.0.1:port` (0: any free one). `wake` makes the window look at its requests.
    pub fn start(port: u16, key: String, wake: impl Fn() + Send + Sync + 'static) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let port = listener.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let (sender, requests) = channel();
        let wake: Wake = Arc::new(wake);
        let (stopped, secret) = (stop.clone(), key.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let (sender, secret, wake) = (sender.clone(), secret.clone(), wake.clone());
                std::thread::spawn(move || serve(stream, &secret, &sender, &wake));
            }
        });
        Ok(Self {
            port,
            key,
            stop,
            requests,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The line that makes Claude Code know this server.
    pub fn connect_command(&self) -> String {
        format!(
            "claude mcp add --transport http mailstash http://127.0.0.1:{}/mcp --header \"Authorization: Bearer {}\"",
            self.port, self.key
        )
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // The accepting thread waits for a connection: give it one, so that it ends.
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
    }
}

/// A new key, from the system's random numbers.
fn new_key() -> std::io::Result<String> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// The key in `path`, made and written there the first time.
fn key_from(path: &std::path::Path) -> std::io::Result<String> {
    if let Ok(text) = std::fs::read_to_string(path)
        && text.trim().len() >= 32
    {
        return Ok(text.trim().to_string());
    }
    let key = new_key()?;
    std::fs::write(path, &key)?;
    Ok(key)
}

/// Status and body of one request.
fn respond(mut stream: &TcpStream, status: &str, body: &str) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

/// Reads one request; the status to answer with when it is not let in.
fn read_request(stream: &TcpStream, key: &str) -> Result<Value, &'static str> {
    const BAD: &str = "400 Bad Request";
    let mut reader = BufReader::new(stream).take((MAX_BODY + 8192) as u64);
    let mut first = String::new();
    reader.read_line(&mut first).map_err(|_| BAD)?;
    let (mut length, mut authorized, mut from_page, mut local) = (0usize, false, false, false);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).map_err(|_| BAD)? == 0 {
            return Err(BAD);
        }
        let Some((name, value)) = line.trim_end().split_once(':') else {
            break;
        };
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.parse().map_err(|_| BAD)?,
            "authorization" => authorized = value.strip_prefix("Bearer ") == Some(key),
            // Only web pages send an origin: none of them belongs here.
            "origin" => from_page = true,
            "host" => local = value.starts_with("127.0.0.1") || value.starts_with("localhost"),
            _ => {}
        }
    }
    if from_page || !local {
        return Err("403 Forbidden");
    }
    if !authorized {
        return Err("401 Unauthorized");
    }
    let mut parts = first.split_whitespace();
    if parts.next() != Some("POST") {
        return Err("405 Method Not Allowed");
    }
    if parts.next() != Some("/mcp") {
        return Err("404 Not Found");
    }
    if length > MAX_BODY {
        return Err("413 Payload Too Large");
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).map_err(|_| BAD)?;
    serde_json::from_slice(&body).map_err(|_| BAD)
}

fn serve(stream: TcpStream, key: &str, requests: &Sender<Request>, wake: &Wake) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let message = match read_request(&stream, key) {
        Ok(message) => message,
        Err(status) => return respond(&stream, status, ""),
    };
    let (answer, answered) = channel();
    if requests.send((message, answer)).is_err() {
        return respond(&stream, "503 Service Unavailable", "");
    }
    wake();
    match answered.recv_timeout(ANSWER) {
        Ok(Some(value)) => respond(&stream, "200 OK", &value.to_string()),
        Ok(None) => respond(&stream, "202 Accepted", ""),
        Err(_) => respond(&stream, "503 Service Unavailable", ""),
    }
}

impl MailstashApp {
    /// Starts or stops the server as the setting says.
    pub(crate) fn sync_mcp(&mut self, ctx: &egui::Context) {
        if !self.state.mcp {
            self.mcp_server = None;
            self.mcp_failed = false;
            return;
        }
        if self.mcp_server.is_some() || self.mcp_failed {
            return;
        }
        let ctx = ctx.clone();
        let started = key_from(std::path::Path::new(MCP_KEY_FILE))
            .and_then(|key| McpServer::start(MCP_PORT, key, move || ctx.request_repaint()));
        match started {
            Ok(server) => {
                self.session
                    .event(format!("MCP-Server läuft auf Port {}", server.port()), None);
                self.mcp_server = Some(server);
            }
            Err(err) => {
                self.mcp_failed = true;
                self.fail(Level::Error, format!("MCP-Server nicht gestartet: {err}"));
            }
        }
    }

    /// Answers what has arrived at the server.
    pub fn serve_mcp(&mut self) {
        let Some(server) = &self.mcp_server else {
            return;
        };
        let waiting: Vec<Request> = server.requests.try_iter().collect();
        for (message, answer) in waiting {
            let _ = answer.send(self.mcp(&message));
        }
    }

    /// Uses a server started by the caller, as a test does.
    pub fn use_mcp_server(&mut self, server: McpServer) {
        self.state.mcp = true;
        self.mcp_server = Some(server);
    }
}

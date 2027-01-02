//! `velt lsp` as a client runs it.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// `velt lsp` over its standard streams.
pub struct Server {
    pub child: Child,
    stdin: ChildStdin,
    messages: Receiver<Value>,
    /// Messages received but not asked for yet, in order.
    skipped: Vec<Value>,
    /// The lines of its standard error.
    says: Receiver<String>,
}

impl Server {
    pub fn start(dir: &Path) -> Server {
        Server::start_with(dir, &[])
    }

    pub fn start_with(dir: &Path, env: &[(&str, &str)]) -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_velt"))
            .arg("lsp")
            .current_dir(dir)
            .env("VELT_BUILD_CACHE", dir.join("cache"))
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start velt lsp");
        let stdin = child.stdin.take().expect("stdin");
        let mut stdout = BufReader::new(child.stdout.take().expect("stdout"));
        let stderr = BufReader::new(child.stderr.take().expect("stderr"));
        let (said, says) = channel();
        std::thread::spawn(move || {
            for line in stderr.lines().map_while(Result::ok) {
                let _ = said.send(line);
            }
        });
        let (tx, messages) = channel();
        std::thread::spawn(move || loop {
            let mut len = 0;
            loop {
                let mut line = String::new();
                if stdout.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let line = line.trim_end();
                if line.is_empty() {
                    break;
                }
                if let Some(n) = line.strip_prefix("Content-Length: ") {
                    len = n.parse().expect("a length");
                }
            }
            let mut body = vec![0; len];
            if stdout.read_exact(&mut body).is_err() {
                return;
            }
            let msg: Value = serde_json::from_slice(&body).expect("a JSON message");
            if tx.send(msg).is_err() {
                return;
            }
        });
        Server {
            child,
            stdin,
            messages,
            skipped: vec![],
            says,
        }
    }

    /// What is said next of a document and the generators: `asked`, `right` when that has ended with
    /// nothing wrong, or `known`.
    /// (`VELT_SEMA_TIMINGS`.)
    pub fn next_ask(&self) -> String {
        loop {
            let line = self.says.recv_timeout(Duration::from_secs(600));
            let line = line.expect("a check asks for generated code");
            if let Some(what) = line.strip_prefix("velt-lsp: generators for ") {
                return what.to_string();
            }
        }
    }

    pub fn send(&mut self, msg: Value) {
        let body = msg.to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).expect("write");
        self.stdin.flush().expect("flush");
    }

    pub fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// The first message not taken yet that `want` accepts; fails after `limit`.
    pub fn wait(&mut self, limit: Duration, want: impl Fn(&Value) -> bool) -> Value {
        if let Some(i) = self.skipped.iter().position(&want) {
            return self.skipped.remove(i);
        }
        let end = Instant::now() + limit;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let msg = (self.messages.recv_timeout(left)).expect("the server answers in time");
            if want(&msg) {
                return msg;
            }
            self.skipped.push(msg);
        }
    }

    pub fn request(&mut self, id: i64, method: &str, params: Value) -> Value {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        self.wait(Duration::from_secs(60), |m| m["id"] == json!(id))
    }

    /// The next diagnostics published for version `version` of the document.
    pub fn diagnostics(&mut self, version: i64) -> Vec<Value> {
        let msg = self.wait(Duration::from_secs(600), |m| {
            m["method"] == "textDocument/publishDiagnostics" && m["params"]["version"] == version
        });
        msg["params"]["diagnostics"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }
}

/// Where the offset `at` of `text` is, for the protocol.
pub fn position(text: &str, at: usize) -> Value {
    let before = &text[..at];
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    // A character counts as in UTF-16.
    let character = before[start..].encode_utf16().count();
    json!({ "line": before.matches('\n').count(), "character": character })
}

/// `text` with `edits` made.
pub fn applied(text: &str, edits: &Value) -> String {
    let offset = |p: &Value| {
        let line = p["line"].as_u64().unwrap() as usize;
        let before: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
        let mut left = p["character"].as_u64().unwrap() as usize;
        let mut chars = text[before..].chars();
        let mut at = before;
        while left > 0 {
            let c = chars.next().expect("a place in the text");
            left -= c.len_utf16().min(left);
            at += c.len_utf8();
        }
        at
    };
    let mut edits: Vec<(usize, usize, String)> = (edits.as_array().into_iter().flatten())
        .map(|e| {
            let range = &e["range"];
            let new = e["newText"].as_str().unwrap().to_string();
            (offset(&range["start"]), offset(&range["end"]), new)
        })
        .collect();
    edits.sort();
    let mut out = text.to_string();
    for (lo, hi, new) in edits.into_iter().rev() {
        out.replace_range(lo..hi, &new);
    }
    out
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn url(path: &Path) -> String {
    let path = path.canonicalize().expect("canonical path");
    let text = path.to_string_lossy().replace('\\', "/");
    let text = text.strip_prefix("//?/").unwrap_or(&text).to_string();
    match text.starts_with('/') {
        true => format!("file://{text}"),
        false => format!("file:///{text}"),
    }
}

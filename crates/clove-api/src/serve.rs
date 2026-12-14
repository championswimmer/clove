//! `clove serve --stdio`: the app on another computer drives this one over
//! `ssh`, one JSON object per line each way.
//!
//! - first out: `{"hello": Hello}`
//! - in: `{"id": 7, "cmd": "clones", "args": {...}}`
//! - out: `{"id": 7, "ok": ...}` or `{"id": 7, "err": CmdError}`, in any order
//! - out: `{"event": "op-event", "payload": ...}` whenever one happens
//!
//! It ends when stdin closes, that is when the app or the connection goes.

use crate::{CmdError, Sink, dispatch, hello};
use anyhow::Result;
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs::File;
use std::io::{BufRead, Write};
use std::os::fd::FromRawFd;
use std::sync::{Arc, Mutex};

#[derive(Deserialize)]
struct Request {
    id: u64,
    cmd: String,
    #[serde(default)]
    args: Value,
}

struct Out(Mutex<File>);

impl Out {
    fn line(&self, v: &Value) {
        if let Ok(mut f) = self.0.lock() {
            let mut s = v.to_string();
            s.push('\n');
            // A gone reader means the app is gone; stdin closing ends us.
            let _ = f.write_all(s.as_bytes());
        }
    }
}

impl Sink for Out {
    fn emit(&self, event: &str, payload: Value) {
        self.line(&json!({ "event": event, "payload": payload }));
    }
}

pub fn run() -> Result<()> {
    // Only this protocol goes to stdout: anything else printing there (a git
    // hook, a step) goes to stderr instead of breaking a line.
    // SAFETY: dup/dup2 on the process's own standard descriptors.
    let out = unsafe {
        let fd = libc::dup(1);
        anyhow::ensure!(fd >= 0, "dup stdout: {}", std::io::Error::last_os_error());
        anyhow::ensure!(
            libc::dup2(2, 1) >= 0,
            "redirect stdout: {}",
            std::io::Error::last_os_error()
        );
        File::from_raw_fd(fd)
    };
    let out = Arc::new(Out(Mutex::new(out)));
    out.line(&json!({ "hello": hello() }));
    clove_core::memo::serve_saved(true);
    let sink: Arc<dyn Sink> = out.clone();
    crate::watch_repos(sink.clone());
    let mut running = vec![];
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let req: Request = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("clove serve: bad request: {e}");
                continue;
            }
        };
        let (out, sink) = (out.clone(), sink.clone());
        running.retain(|h: &std::thread::JoinHandle<()>| !h.is_finished());
        running.push(std::thread::spawn(move || {
            let reply = match dispatch(&req.cmd, req.args, &sink) {
                Ok(v) => json!({ "id": req.id, "ok": v }),
                Err(e) => json!({ "id": req.id, "err": e }),
            };
            out.line(&reply);
        }));
    }
    // Stdin closed: answer what was asked before going.
    for h in running {
        let _ = h.join();
    }
    Ok(())
}

/// The reply to a request, as the app reads it back.
#[derive(Debug, Deserialize)]
pub struct Reply {
    pub id: Option<u64>,
    pub ok: Option<Value>,
    pub err: Option<CmdError>,
    pub event: Option<String>,
    pub payload: Option<Value>,
    pub hello: Option<crate::Hello>,
}

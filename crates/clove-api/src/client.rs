//! The other end of [`crate::serve`]: runs `ssh <machine> clove serve --stdio`
//! and turns requests into replies. One connection carries every request
//! and event; it is dead once ssh exits, and callers connect again.

use crate::serve::Reply;
use crate::{CmdError, Hello, PROTOCOL};
use anyhow::{Context, Result, bail};
use clove_core::machines::Machine;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Pending = Arc<Mutex<HashMap<u64, Sender<Result<Value, CmdError>>>>>;

pub struct Client {
    pub machine: Machine,
    pub hello: Hello,
    child: Mutex<Child>,
    stdin: Mutex<ChildStdin>,
    pending: Pending,
    next: AtomicU64,
    alive: Arc<AtomicBool>,
}

/// The ssh command for a machine's `clove <args>` (see [`Machine::ssh`]).
pub fn ssh(m: &Machine, args: &[String], tty: bool) -> Command {
    m.ssh(args, tty)
}

impl Client {
    /// Connects and waits for the machine's hello, so a missing clove, a
    /// refused key or a protocol mismatch fails here with ssh's own words.
    pub fn connect(m: &Machine, on_event: impl Fn(&str, Value) + Send + 'static) -> Result<Client> {
        let mut child = ssh(m, &["serve".into(), "--stdio".into()], false)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("run ssh")?;
        let stdin = child.stdin.take().context("ssh stdin")?;
        let stdout = child.stdout.take().context("ssh stdout")?;
        let stderr = child.stderr.take().context("ssh stderr")?;
        let tail = Arc::new(Mutex::new(VecDeque::<String>::new()));
        {
            let tail = tail.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if let Ok(mut t) = tail.lock() {
                        t.push_back(line);
                        if t.len() > 8 {
                            t.pop_front();
                        }
                    }
                }
            });
        }
        let pending: Pending = Arc::default();
        let alive = Arc::new(AtomicBool::new(true));
        let (hello_tx, hello_rx) = channel::<Hello>();
        {
            let (pending, alive, tail, name) = (pending.clone(), alive.clone(), tail.clone(), m.name.clone());
            std::thread::spawn(move || {
                let mut hello_tx = Some(hello_tx);
                let mut out = BufReader::new(stdout);
                let mut buf = Vec::new();
                loop {
                    buf.clear();
                    match out.by_ref().take(64 << 20).read_until(b'\n', &mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    // A login shell may print before clove starts: skip non-JSON.
                    let Ok(r) = serde_json::from_slice::<Reply>(&buf) else {
                        continue;
                    };
                    if let Some(h) = r.hello {
                        if let Some(tx) = hello_tx.take() {
                            let _ = tx.send(h);
                        }
                    } else if let Some(ev) = r.event {
                        on_event(&ev, r.payload.unwrap_or(Value::Null));
                    } else if let Some(id) = r.id {
                        let tx = pending.lock().ok().and_then(|mut p| p.remove(&id));
                        if let Some(tx) = tx {
                            let _ = tx.send(match r.err {
                                Some(e) => Err(e),
                                None => Ok(r.ok.unwrap_or(Value::Null)),
                            });
                        }
                    }
                }
                alive.store(false, Ordering::SeqCst);
                let why = lost(&name, &tail);
                if let Ok(mut p) = pending.lock() {
                    for (_, tx) in p.drain() {
                        let _ = tx.send(Err(CmdError::from(why.clone())));
                    }
                }
            });
        }
        let hello = match hello_rx.recv_timeout(Duration::from_secs(20)) {
            Ok(h) => h,
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                // Give stderr's reader a moment to catch ssh's last words.
                std::thread::sleep(Duration::from_millis(100));
                let why = lost(&m.name, &tail);
                if why.contains("unrecognized subcommand 'serve'") {
                    bail!(
                        "{}'s clove is older than remote support (clove serve): upgrade it there (`clove machines install {}` for the latest release)",
                        m.name,
                        m.name
                    );
                }
                bail!("{}", why.replacen("lost the connection to", "couldn't reach", 1));
            }
        };
        if hello.protocol != PROTOCOL {
            let _ = child.kill();
            let _ = child.wait();
            bail!(
                "{} runs clove {} (protocol {}), this clove {} speaks protocol {}: upgrade the older one",
                m.name,
                hello.version,
                hello.protocol,
                env!("CARGO_PKG_VERSION"),
                PROTOCOL
            );
        }
        Ok(Client {
            machine: m.clone(),
            hello,
            child: Mutex::new(child),
            stdin: Mutex::new(stdin),
            pending,
            next: AtomicU64::new(1),
            alive,
        })
    }

    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// Sends one command and waits for its reply.
    pub fn call(&self, cmd: &str, args: Value) -> Result<Value, CmdError> {
        if !self.alive() {
            return Err(format!("lost the connection to {}", self.machine.name).into());
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = channel();
        self.pending
            .lock()
            .map_err(|_| CmdError::from("connection state poisoned".to_string()))?
            .insert(id, tx);
        let mut line = json!({ "id": id, "cmd": cmd, "args": args }).to_string();
        line.push('\n');
        let sent = self
            .stdin
            .lock()
            .map_err(|_| CmdError::from("connection state poisoned".to_string()))
            .and_then(|mut s| {
                s.write_all(line.as_bytes())
                    .and_then(|_| s.flush())
                    .map_err(|e| CmdError::from(format!("send to {}: {e}", self.machine.name)))
            });
        if let Err(e) = sent {
            if let Ok(mut p) = self.pending.lock() {
                p.remove(&id);
            }
            return Err(e);
        }
        rx.recv()
            .unwrap_or_else(|_| Err(format!("lost the connection to {}", self.machine.name).into()))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Ok(mut c) = self.child.lock() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

fn lost(name: &str, tail: &Mutex<VecDeque<String>>) -> String {
    let said: Vec<String> = tail
        .lock()
        .map(|t| t.iter().filter(|l| !l.trim().is_empty()).cloned().collect())
        .unwrap_or_default();
    match said.last() {
        Some(_) => format!("lost the connection to {name}: {}", said.join(" / ")),
        None => format!("lost the connection to {name}"),
    }
}

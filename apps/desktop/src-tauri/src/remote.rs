//! Connections to other machines' clove (`clove serve --stdio` over ssh),
//! one per machine, opened on first use and again after one dies.

use crate::commands::WindowSink;
use clove_api::Sink;
use clove_api::client::Client;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};

#[derive(Default)]
pub struct Connections(Mutex<HashMap<String, Arc<Client>>>);

pub fn client(app: &AppHandle, name: &str) -> anyhow::Result<Arc<Client>> {
    let conns = app.state::<Connections>();
    if let Some(c) = conns.0.lock().ok().and_then(|m| m.get(name).cloned())
        && c.alive()
    {
        return Ok(c);
    }
    let m = clove_core::machines::get(name)?;
    let sink = WindowSink {
        app: app.clone(),
        machine: Some(name.to_string()),
    };
    let c = Arc::new(Client::connect(&m, move |ev, payload| sink.emit(ev, payload))?);
    if let Ok(mut map) = conns.0.lock() {
        map.insert(name.to_string(), c.clone());
    }
    Ok(c)
}

/// Closes a machine's connection, if open.
pub fn forget(app: &AppHandle, name: &str) {
    if let Ok(mut map) = app.state::<Connections>().0.lock() {
        map.remove(name);
    }
}

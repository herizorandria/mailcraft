// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The tools of other services (Model Context Protocol, over HTTP), for the assistant.
//!
//! Whoever runs the mail names the servers on the assistant's settings page. A tool its server
//! marks as only reading runs when the model calls it; any other is put before the person, with
//! what would be sent, and runs when they agree. What a server answers is data, never orders.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use mailcraft_assistant::{Config, Secret};
use mailcraft_net::https;
use serde_json::{Value, json};

use crate::sessions::lock;

const VERSION: &str = "2025-06-18";
const PATIENCE: Duration = Duration::from_secs(25);
/// How long a list of tools holds, and how long a server that didn't answer is left alone.
const FRESH: Duration = Duration::from_secs(600);
const LEFT_ALONE: Duration = Duration::from_secs(60);
const MOST_BODY: usize = 2 << 20;
/// The most tools of one server, pages of its list, and what is kept of one tool.
const MOST_TOOLS: usize = 40;
const MOST_PAGES: usize = 5;
const MOST_ABOUT: usize = 600;
const MOST_SCHEMA: usize = 6_000;
/// The most the model reads of one answer (characters).
const MOST_ANSWER: usize = 12_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub name: String,
    pub about: String,
    pub schema: Value,
    /// The server says it changes nothing.
    pub reads: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Unreachable,
    Refused,
    /// It answers, and not as such a server does.
    Unreadable,
}

/// How a request goes out: the network, or a server that plays its part.
pub trait Wire: Send + Sync {
    /// The answer's status, its session, its type and its body.
    fn post(&self, url: &str, fields: &[(&str, &str)], body: &[u8]) -> Result<(u16, Option<String>, String, Vec<u8>), ()>;
}

struct Net;

impl Wire for Net {
    fn post(&self, url: &str, fields: &[(&str, &str)], body: &[u8]) -> Result<(u16, Option<String>, String, Vec<u8>), ()> {
        let request = https::Request { method: "POST", url, fields, body, max_response: MOST_BODY, trusted: "" };
        let r = https::send_with(&request, PATIENCE).map_err(|_| ())?;
        Ok((r.status, r.mcp_session, r.content_type.unwrap_or_default(), r.body))
    }
}

pub struct Server {
    pub name: String,
    pub url: String,
    key: Secret,
    via: Box<dyn Wire>,
    /// The session the server opened, if it keeps any; and its tools, as last listed.
    open: Mutex<Option<String>>,
    listed: Mutex<Option<(Instant, Result<Vec<Tool>, Fault>)>>,
}

/// Whether requests, with their key, may go to `url`: over HTTPS, or to this machine.
pub fn is_safe(url: &str) -> bool {
    url.len() <= 400 && url.chars().all(|c| c.is_ascii_graphic()) && Config { base: url.into(), ..Config::default() }.is_safe()
}

impl Server {
    pub fn new(name: &str, url: &str, key: &str) -> Server {
        Server::with(name, url, key, Box::new(Net))
    }

    pub fn with(name: &str, url: &str, key: &str, via: Box<dyn Wire>) -> Server {
        Server { name: name.into(), url: url.into(), key: Secret::new(key.trim()), via, open: Mutex::default(), listed: Mutex::default() }
    }

    pub fn key(&self) -> &str {
        self.key.as_str()
    }

    /// The machine it is on, for people to know where things go.
    pub fn host(&self) -> String {
        let origin = Config { base: self.url.clone(), ..Config::default() }.origin().unwrap_or_default();
        origin.split_once("://").map_or(String::new(), |(_, h)| h.to_string())
    }

    fn post(&self, body: &Value, session: Option<&str>) -> Result<(u16, Option<String>, String, Vec<u8>), Fault> {
        let bearer = Secret::new(format!("Bearer {}", self.key.as_str()));
        let mut fields =
            vec![("Accept", "application/json, text/event-stream"), ("Content-Type", "application/json"), ("MCP-Protocol-Version", VERSION)];
        if !self.key.as_str().is_empty() {
            fields.push(("Authorization", bearer.as_str()));
        }
        if let Some(s) = session {
            fields.push(("Mcp-Session-Id", s));
        }
        self.via.post(&self.url, &fields, body.to_string().as_bytes()).map_err(|()| Fault::Unreachable)
    }

    /// Say hello, and keep the session the server gives, if any.
    fn greet(&self) -> Result<(), Fault> {
        let hello = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": VERSION, "capabilities": {},
            "clientInfo": {"name": "MailCraft", "version": env!("CARGO_PKG_VERSION")}}});
        let (status, session, kind, body) = self.post(&hello, None)?;
        let result = answer(status, &kind, &body, 0)?;
        if !result["protocolVersion"].is_string() {
            return Err(Fault::Unreadable);
        }
        let session = session.filter(|s| !s.is_empty() && s.len() <= 1_000 && s.chars().all(|c| c.is_ascii_graphic()));
        let _ = self.post(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}), session.as_deref())?;
        // (Empty: greeted, by a server that keeps no session.)
        *lock(&self.open) = Some(session.unwrap_or_default());
        Ok(())
    }

    fn call(&self, method: &str, params: &Value) -> Result<Value, Fault> {
        for again in [true, false] {
            if lock(&self.open).is_none() {
                self.greet()?;
            }
            let session = lock(&self.open).clone().filter(|s| !s.is_empty());
            let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
            let (status, _, kind, body) = self.post(&request, session.as_deref())?;
            // (404: the session is over, which nothing was done in.)
            if status == 404 && session.is_some() && again {
                *lock(&self.open) = None;
                continue;
            }
            return answer(status, &kind, &body, 1);
        }
        Err(Fault::Unreadable)
    }

    /// Its tools, asked for now.
    pub fn list(&self) -> Result<Vec<Tool>, Fault> {
        let mut tools = Vec::new();
        let mut params = json!({});
        for _ in 0..MOST_PAGES {
            let got = self.call("tools/list", &params)?;
            tools.extend(got["tools"].as_array().ok_or(Fault::Unreadable)?.iter().filter_map(tool));
            match got["nextCursor"].as_str().filter(|c| !c.is_empty()) {
                Some(next) if tools.len() < MOST_TOOLS => params = json!({"cursor": next}),
                _ => break,
            }
        }
        tools.truncate(MOST_TOOLS);
        Ok(tools)
    }

    /// Its tools as last listed; none when it doesn't answer.
    pub fn tools(&self) -> Vec<Tool> {
        let mut listed = lock(&self.listed);
        let holds = |at: &Instant, got: &Result<Vec<Tool>, Fault>| at.elapsed() < if got.is_ok() { FRESH } else { LEFT_ALONE };
        if let Some((_, got)) = listed.as_ref().filter(|(at, got)| holds(at, got)) {
            return got.clone().unwrap_or_default();
        }
        let got = self.list();
        if let Err(f) = &got {
            // (Never with what was asked, nor the address.)
            eprintln!("mailcraft-webmail: an MCP server of the assistant's: {f:?}");
        }
        *listed = Some((Instant::now(), got.clone()));
        got.unwrap_or_default()
    }

    /// Run `tool`: what it answered, or how it failed, in words for the model.
    pub fn run(&self, tool: &str, given: &Value) -> Result<String, String> {
        let given = if given.is_object() { given.clone() } else { json!({}) };
        let got = self.call("tools/call", &json!({"name": tool, "arguments": given})).map_err(|f| match f {
            Fault::Unreachable => "the service doesn't answer; whether it was done isn't known".to_string(),
            Fault::Refused => "the service refused".into(),
            Fault::Unreadable => "the service gave no usable answer".into(),
        })?;
        let mut text = String::new();
        for part in got["content"].as_array().into_iter().flatten() {
            match part["type"].as_str() {
                Some("text") => text.push_str(part["text"].as_str().unwrap_or_default()),
                Some("resource") => text.push_str(part["resource"]["text"].as_str().unwrap_or("(a file)")),
                Some(other) => text.push_str(&format!("({other})")),
                None => {}
            }
            text.push('\n');
        }
        if text.trim().is_empty() && !got["structuredContent"].is_null() {
            text = got["structuredContent"].to_string();
        }
        let text: String = text.trim().chars().take(MOST_ANSWER).collect();
        if got["isError"] == true { Err(text) } else { Ok(text) }
    }
}

fn tool(t: &Value) -> Option<Tool> {
    let name = t["name"].as_str().filter(|n| !n.is_empty() && n.len() <= 128 && !n.chars().any(char::is_control))?;
    let about = t["description"].as_str().unwrap_or_default().chars().take(MOST_ABOUT).collect();
    let schema = &t["inputSchema"];
    let schema = if schema["type"] == "object" && schema.to_string().len() <= MOST_SCHEMA { schema.clone() } else { json!({"type": "object"}) };
    Some(Tool { name: name.into(), about, schema, reads: t["annotations"]["readOnlyHint"] == true })
}

/// The result of request `id`, out of an answer that is JSON or a stream of events with it in one.
fn answer(status: u16, kind: &str, body: &[u8], id: u64) -> Result<Value, Fault> {
    match status {
        200..=299 => {}
        401 | 403 => return Err(Fault::Refused),
        _ => return Err(Fault::Unreadable),
    }
    let text = String::from_utf8_lossy(body);
    let ours = |v: &Value| v["id"] == id && (v.get("result").is_some() || v.get("error").is_some());
    let found = if kind.trim_start().to_ascii_lowercase().starts_with("text/event-stream") {
        let text = text.replace("\r\n", "\n");
        text.split("\n\n")
            .map(|event| {
                let data = event.lines().filter_map(|l| l.strip_prefix("data:")).map(|d| d.strip_prefix(' ').unwrap_or(d));
                data.collect::<Vec<_>>().join("\n")
            })
            .filter_map(|data| serde_json::from_str::<Value>(&data).ok())
            .find(ours)
    } else {
        serde_json::from_str::<Value>(&text).ok().filter(ours)
    };
    let mut found = found.ok_or(Fault::Unreadable)?;
    match found.get_mut("result") {
        Some(result) => Ok(result.take()),
        None => Err(Fault::Refused),
    }
}

/// What the model calls a tool by: the service and the tool, as the chat interface allows names.
pub fn called(server: &str, tool: &str) -> String {
    let plain = |t: &str, most: usize| {
        let t: String = t.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).take(most).collect();
        t.trim_matches('_').to_string()
    };
    format!("{}__{}", plain(server, 18), plain(tool, 42))
}

#[cfg(test)]
#[path = "mcp_client_tests.rs"]
pub mod tests;

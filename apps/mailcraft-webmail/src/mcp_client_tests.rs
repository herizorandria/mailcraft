// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The assistant's way to other services, with a server that plays its part.

use std::sync::{Arc, Mutex};

use super::*;

/// What was asked of it: the session named, and the request.
#[derive(Clone, Default)]
pub struct Played(pub Arc<Mutex<Vec<(String, Value)>>>, pub Arc<Mutex<bool>>);

impl Wire for Played {
    fn post(&self, _: &str, fields: &[(&str, &str)], body: &[u8]) -> Result<(u16, Option<String>, String, Vec<u8>), ()> {
        let asked: Value = serde_json::from_slice(body).unwrap();
        let field = |n: &str| fields.iter().find(|(k, _)| *k == n).map(|(_, v)| v.to_string()).unwrap_or_default();
        assert_eq!(field("Authorization"), "Bearer key-1");
        lock(&self.0).push((field("Mcp-Session-Id"), asked.clone()));
        let json = |v: Value| Ok((200, Some("s1".to_string()), "application/json".to_string(), v.to_string().into_bytes()));
        let result = |r: Value| json!({"jsonrpc": "2.0", "id": asked["id"], "result": r});
        match asked["method"].as_str().unwrap() {
            "initialize" => json(result(json!({"protocolVersion": VERSION, "capabilities": {"tools": {}}}))),
            "notifications/initialized" => Ok((202, None, String::new(), Vec::new())),
            // (Once: the session is over.)
            _ if std::mem::take(&mut *lock(&self.1)) => Ok((404, None, String::new(), Vec::new())),
            "tools/list" if asked["params"]["cursor"].is_null() => json(result(json!({"nextCursor": "2", "tools": [
                {"name": "find client", "description": "Finds", "inputSchema": {"type": "object", "properties": {"q": {"type": "string"}}},
                    "annotations": {"readOnlyHint": true}}]}))),
            "tools/list" => json(result(json!({"tools": [{"name": "create_task", "inputSchema": {"type": "object"}}, {"no": "name"}]}))),
            _ => {
                let said = result(json!({"content": [{"type": "text", "text": format!("did {}", asked["params"]["name"])}, {"type": "image"}]}));
                let events = format!(
                    "event: message\ndata: {{\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}}\n\nevent: message\ndata: {said}\n\n"
                );
                Ok((200, None, "text/event-stream".into(), events.into_bytes()))
            }
        }
    }
}

#[test]
fn it_greets_lists_every_page_and_runs() {
    let played = Played::default();
    let s = Server::with("CRM", "https://crm.example/mcp", "key-1", Box::new(played.clone()));
    let tools = s.tools();
    assert_eq!(tools.iter().map(|t| (t.name.as_str(), t.reads)).collect::<Vec<_>>(), [("find client", true), ("create_task", false)]);
    s.tools();
    assert_eq!(lock(&played.0).len(), 4, "listed once: hello, thanks, two pages");
    *lock(&played.1) = true;
    assert_eq!(s.run("create_task", &json!({"a": 1})).unwrap(), "did \"create_task\"\n(image)");
    let asked = lock(&played.0);
    assert!(asked.last().is_some_and(|(session, a)| session == "s1" && a["params"]["arguments"]["a"] == 1));
    assert_eq!(asked.iter().filter(|(_, a)| a["method"] == "initialize").count(), 2, "a session that is over is opened again");
}

#[test]
fn what_is_no_such_server_is_told_from_one_that_refuses() {
    assert_eq!(answer(401, "", b"", 1), Err(Fault::Refused));
    assert_eq!(answer(404, "", b"", 1), Err(Fault::Unreadable));
    for body in ["<html>", "[]", "{}", r#"{"id":2,"result":{}}"#, "null"] {
        assert_eq!(answer(200, "text/html", body.as_bytes(), 1), Err(Fault::Unreadable), "{body}");
    }
    assert_eq!(answer(200, "application/json", br#"{"id":1,"error":{"code":-1}}"#, 1), Err(Fault::Refused));
}

#[test]
fn keys_go_over_tls_and_names_are_plain() {
    for (url, good) in
        [("https://a.example/mcp", true), ("http://127.0.0.1:5678/mcp", true), ("http://a.example/mcp", false), ("file:///x", false), ("", false)]
    {
        assert_eq!(is_safe(url), good, "{url}");
    }
    assert_eq!(called("CRM NS Conseil", "créer/tâche"), "CRM_NS_Conseil__cr_er_t_che");
    assert!(called(&"x".repeat(200), &"y".repeat(200)).len() <= 64);
}

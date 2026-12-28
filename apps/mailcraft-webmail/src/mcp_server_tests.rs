// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! A mailbox lent to another program: the keys, and what each lets it do.

use mailcraft_model::secret::Secret;

use super::*;
use crate::imap::Desk;
use crate::sessions::Session;
use crate::tests::{ask, header};

fn folder(name: &str) -> std::path::PathBuf {
    let f = std::env::temp_dir().join(format!("mailcraft-mcp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&f);
    f
}

fn person(email: &str) -> Session {
    Session::new(email, Secret::new("secret-2"), Secret::new(""), Desk::new(1))
}

fn post(access: &Access, key: &str, body: Value) -> (u16, Value) {
    let bearer = format!("Bearer {key}");
    let r = handle(access, &ask("POST", "/mcp", &[("authorization", &bearer)], body.to_string().as_bytes()), 1, 1, false, None);
    (r.status, serde_json::from_slice(&r.body).unwrap_or_default())
}

#[test]
fn a_key_opens_one_mailbox_until_it_is_taken_away_and_the_disk_tells_nothing() {
    let f = folder("keys");
    let access = Access::new(&f).unwrap();
    let vola = person("vola@example.org");
    let key = access.make(&vola, " n8n\n ", false).unwrap();
    let kept = access.of("vola@example.org");
    assert_eq!((kept.len(), kept[0].label.as_str(), kept[0].changes), (1, "n8n", false));
    let file = std::fs::read_to_string(f.join(format!("{}.json", kept[0].id))).unwrap();
    assert!(!file.contains("secret-2") && !file.contains(&key) && file.contains("vola@example.org"));
    let open = access.open(&key, 1).unwrap();
    assert_eq!((open.session.email.as_str(), open.session.password.as_str()), ("vola@example.org", "secret-2"));
    assert!(access.open(&format!("{key}0"), 1).is_none() && access.open("mcp_../../x", 1).is_none() && access.open("", 1).is_none());

    // Another person neither sees it nor takes it away.
    access.take_away("hery@example.org", &kept[0].id);
    access.take_away("vola@example.org", "../../etc/passwd");
    assert!(access.of("hery@example.org").is_empty() && access.open(&key, 1).is_some());
    // The file changed to be somebody else's opens nothing.
    std::fs::write(f.join(format!("{}.json", kept[0].id)), file.replace("vola@", "hery@")).unwrap();
    assert!(Access::new(&f).unwrap().open(&key, 1).is_none());
    std::fs::write(f.join(format!("{}.json", kept[0].id)), file).unwrap();

    access.take_away("vola@example.org", &kept[0].id);
    assert!(access.open(&key, 1).is_none() && access.of("vola@example.org").is_empty());
    assert!((0..12).filter_map(|_| access.make(&vola, "x", true)).count() == 10);
    std::fs::remove_dir_all(&f).unwrap();
}

#[test]
fn it_speaks_the_protocol_and_only_offers_what_the_key_allows() {
    let f = folder("speaks");
    let access = Access::new(&f).unwrap();
    let vola = person("vola@example.org");
    let (reads, changes) = (access.make(&vola, "a", false).unwrap(), access.make(&vola, "b", true).unwrap());
    let call = |method: &str, params: Value| json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params});

    let (status, hello) = post(&access, &reads, call("initialize", json!({"protocolVersion": "2025-03-26"})));
    assert_eq!((status, &hello["id"], &hello["result"]["protocolVersion"]), (200, &json!(7), &json!("2025-03-26")));
    assert_eq!(post(&access, &reads, json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).0, 202);
    let names = |key: &str| {
        let (_, v) = post(&access, key, call("tools/list", json!({})));
        v["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    assert_eq!(names(&reads), ["list_folders", "look_for", "read"]);
    assert_eq!(names(&changes), ["list_folders", "look_for", "read", "file", "write_draft"]);
    let (_, no) = post(&access, &reads, call("tools/call", json!({"name": "write_draft", "arguments": {"text": "x"}})));
    assert_eq!(no["error"]["code"], -32602);
    // (No mail server here: said, not hidden.)
    let (_, down) = post(&access, &reads, call("tools/call", json!({"name": "look_for"})));
    assert_eq!(down["result"]["isError"], true);
    assert_eq!(post(&access, &reads, call("nonsense", json!({}))).1["error"]["code"], -32601);

    assert_eq!(post(&access, "mcp_wrong", call("ping", json!({}))).0, 401);
    let from = |origin: &str| {
        let bearer = format!("Bearer {reads}");
        let r = ask("POST", "/mcp", &[("authorization", &bearer), ("origin", origin)], b"{}");
        handle(&access, &r, 1, 1, false, Some("https://webmail.example.org")).status
    };
    assert_eq!((from("https://evil.example"), from("https://webmail.example.org")), (403, 200));
    assert_eq!(handle(&access, &ask("GET", "/mcp", &[], b""), 1, 1, false, None).status, 405);
    std::fs::remove_dir_all(&f).unwrap();
}

#[test]
fn the_page_shows_a_key_once() {
    let f = folder("page");
    let access = Access::new(&f).unwrap();
    let vola = person("vola@example.org");
    let text = |r: &Response| String::from_utf8_lossy(&r.body).into_owned();
    let made = access.page(&ask("POST", "/m/mcp", &[], b"what=make&label=%3Cb%3En8n"), &vola, true);
    assert!(text(&made).contains("value=\"mcp_") && text(&made).contains("https://webmail.example.org/mcp") && text(&made).contains("Lecture seule"));
    let later = text(&access.page(&ask("GET", "/m/mcp", &[], b""), &vola, true));
    assert!(!later.contains("mcp_") && later.contains("&lt;b&gt;n8n"));
    let id = access.of("vola@example.org")[0].id.clone();
    let gone = access.page(&ask("POST", "/m/mcp", &[], format!("what=remove&id={id}").as_bytes()), &vola, true);
    assert_eq!(header(&gone, "location"), Some("/m/mcp"));
    assert!(access.of("vola@example.org").is_empty());
    std::fs::remove_dir_all(&f).unwrap();
}

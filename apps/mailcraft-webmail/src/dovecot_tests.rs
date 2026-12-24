// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The gateway between the JMAP client of the browser app and a real IMAP and SMTP server on this
//! machine, which the test is told of (never a real person's mailbox):
//!
//! ```text
//! MAILCRAFT_TEST_IMAP=1143 MAILCRAFT_TEST_SMTP=1587 cargo test -p mailcraft-webmail -- --ignored
//! ```
//!
//! It wants `rado@example.org` (password `secret-1`) and `vola@example.org` (`secret-2`), with
//! mail in the first's Inbox, one message of it flagged, and a mailbox `Projets.Site`.

use std::sync::atomic::AtomicBool;

use mailcraft_jmap::fetch::fetch_messages;
use mailcraft_jmap::{Connection, Credentials, HttpExchange, HttpRequest, HttpResponse, TransportError, block_on, sync_mail};
use mailcraft_model::sync::{JmapFetchRequest, JmapMailRequest, JmapMailResult, SendOutcome, SendUp};
use mailcraft_model::{Address, Message};
use serde_json::{Value, json};

use crate::gateway::{Gateway, Response};
use crate::site::Site;
use crate::tests::{ask, header, read};

/// The gateway as the client reaches it.
struct Near<'a>(&'a Gateway);

impl HttpExchange for Near<'_> {
    async fn exchange(&self, r: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let path = r.url().strip_prefix("https://webmail.example.org").ok_or(TransportError::Unreachable)?;
        let path = path.split('?').next().unwrap_or(path);
        let fields: Vec<(String, String)> = r.fields().map(|(k, v)| (k.to_ascii_lowercase(), v.to_string())).collect();
        let fields: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let a = self.0.handle(&ask(r.method().as_str(), path, &fields, r.body()));
        let mut out = HttpResponse::new(a.status, a.body.clone());
        for (k, v) in &a.headers {
            out.set_field(k, v);
        }
        Ok(out)
    }
}

fn port(name: &str) -> u16 {
    std::env::var(name).unwrap().parse().unwrap()
}

fn gateway() -> Gateway {
    Gateway::new(port("MAILCRAFT_TEST_IMAP"), port("MAILCRAFT_TEST_SMTP"), Site { index: "<head></head>".into(), ..Default::default() })
}

fn sign_in(g: &Gateway, email: &str, password: &str) -> Response {
    let form = format!("email={}&password={password}", email.replace('@', "%40"));
    g.handle(&ask("POST", "/sign-in", &[("origin", "https://webmail.example.org"), ("x-real-ip", "192.0.2.1")], form.as_bytes()))
}

/// The token the page of who signed in carries.
fn token(g: &Gateway, email: &str, password: &str) -> String {
    let r = sign_in(g, email, password);
    assert_eq!(r.status, 303);
    assert!(r.headers.iter().filter(|(k, _)| *k == "set-cookie").all(|(_, v)| v.contains("; Secure; HttpOnly; SameSite=Strict")));
    let cookie = header(&r, "set-cookie").unwrap().split(';').next().unwrap().to_string();
    let page = String::from_utf8(g.handle(&ask("GET", "/", &[("cookie", &cookie)], b"")).body).unwrap();
    page.split("&quot;token&quot;:&quot;").nth(1).unwrap().split('&').next().unwrap().to_string()
}

fn wants(email: &str) -> JmapMailRequest {
    let session = "https://webmail.example.org/jmap/session".to_string();
    JmapMailRequest { account: 1, email: email.into(), session, bearer: true, window: 50, list_folders: true, ..Default::default() }
}

fn run(g: &Gateway, token: &str, r: &JmapMailRequest) -> Vec<JmapMailResult> {
    let c = block_on(Connection::connect(Near(g), &r.session, Credentials::bearer(token).unwrap())).unwrap();
    let mut out = Vec::new();
    block_on(sync_mail(&c, r, &AtomicBool::new(false), &mut |p| out.push(p)));
    let last = out.last().unwrap();
    assert!(last.whole && last.errors.is_empty(), "{:?}", last.errors);
    out
}

fn call(g: &Gateway, token: &str, method: &str, mut args: Value) -> Value {
    args["accountId"] = json!("a");
    let using = ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail", "urn:ietf:params:jmap:submission"];
    let body = json!({"using": using, "methodCalls": [[method, args, "0"]]}).to_string();
    let bearer = format!("Bearer {token}");
    read(&g.handle(&ask("POST", "/jmap/api", &[("authorization", &bearer)], body.as_bytes())))["methodResponses"][0][1].clone()
}

#[test]
#[ignore = "wants an IMAP and an SMTP server on this machine"]
fn mail_is_read_changed_and_sent_through_a_real_server() {
    let g = gateway();
    assert_eq!(sign_in(&g, "rado@example.org", "wrong").status, 401);
    let rado = token(&g, "rado@example.org", "secret-1");
    let pieces = run(&g, &rado, &wants("rado@example.org"));
    let listing = pieces.iter().find_map(|p| p.listing.clone()).unwrap();
    assert!(listing.complete);
    let folder = |name: &str| listing.folders.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("{name}: {:?}", listing.folders)).clone();
    assert_eq!(folder("Site").parent, folder("Projets").id);
    let inbox = folder("Inbox").id;
    let page = pieces.iter().flat_map(|p| &p.pages).find(|p| p.folder == inbox).unwrap();
    assert!(page.afresh, "the whole of a small mailbox is known to be the whole");
    let mail = |subject: &str| page.messages.iter().find(|m| m.subject == subject).unwrap_or_else(|| panic!("{subject}")).clone();
    let bill = mail("Facture décembre");
    assert_eq!((bill.has_attachments, bill.server.read), (Some(true), Some(true)));
    let meeting = mail("Réunion de mardi");
    assert_eq!((meeting.has_attachments, meeting.server.read), (Some(false), Some(false)));
    assert!(meeting.preview.starts_with("Bonjour Rado"), "{}", meeting.preview);

    // Whole, by its blob.
    let c = block_on(Connection::connect(Near(&g), "https://webmail.example.org/jmap/session", Credentials::bearer(&rado).unwrap())).unwrap();
    let want = JmapFetchRequest {
        account: 1,
        email: "rado@example.org".into(),
        session: wants("").session,
        bearer: true,
        ids: vec![bill.server.id.clone()],
        ..Default::default()
    };
    let got = block_on(fetch_messages(&c, &want, &AtomicBool::new(false)));
    assert_eq!(got.fetched.len(), 1, "{got:?}");
    assert!(got.fetched[0].mime.len() > 200_000);

    // Read, flagged, moved there and back; the name goes with the place.
    let id = meeting.server.id.clone();
    let site = folder("Site").id;
    let patch = |id: &str, p: Value| json!({"update": {id: p}});
    let moved = call(
        &g,
        &rado,
        "Email/set",
        patch(
            &id,
            json!({"keywords/$seen": true, "keywords/$flagged": true, "keywords/projet": true, format!("mailboxIds/{inbox}"): null, format!("mailboxIds/{site}"): true}),
        ),
    );
    let new = moved["updated"][&id]["id"].as_str().unwrap_or_else(|| panic!("{moved}")).to_string();
    let seen = call(&g, &rado, "Email/get", json!({"ids": [new, id], "properties": ["keywords", "mailboxIds"]}));
    assert_eq!(seen["list"][0]["keywords"], json!({"$seen": true, "$flagged": true, "projet": true}));
    assert_eq!(seen["list"][0]["mailboxIds"], json!({site.as_str(): true}));
    assert_eq!(seen["notFound"], json!([id]));
    let back = call(&g, &rado, "Email/set", patch(&new, json!({"keywords": {}, "mailboxIds": {inbox.as_str(): true}})));
    let again = back["updated"][&new]["id"].as_str().unwrap().to_string();
    assert_eq!(call(&g, &rado, "Email/get", json!({"ids": [again], "properties": ["keywords"]}))["list"][0]["keywords"], json!({}));
    let two = call(&g, &rado, "Email/set", patch(&again, json!({format!("mailboxIds/{site}"): true})));
    assert_eq!(two["notUpdated"][&again]["type"], "tooManyMailboxes");

    // Sent: filed in Sent without its draft mark, delivered, and nobody told of the blind copy.
    let subject = format!("Déjeuner {}", mailcraft_time::now());
    let to = |e: &str| vec![Address::new("", e)];
    let message = Message {
        id: 9,
        from: Address::new("Rado", "rado@example.org"),
        to: to("vola@example.org"),
        bcc: to("rado@example.org"),
        subject: subject.clone(),
        message_id: format!("lunch-{}@example.org", mailcraft_time::now()),
        ..Default::default()
    };
    let up = SendUp { message: 9, mime: Some(Box::new(message)), ..Default::default() };
    let pieces = run(&g, &rado, &JmapMailRequest { sends: vec![up], ..wants("rado@example.org") });
    let sent: Vec<_> = pieces.iter().flat_map(|p| &p.sent).collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].outcome, SendOutcome::Sent);
    let filed = pieces.iter().flat_map(|p| &p.pages).find(|p| p.folder == folder("Sent").id).unwrap();
    let copy = filed.messages.iter().find(|m| m.subject == subject).unwrap();
    assert_eq!((copy.server.read, copy.draft), (Some(true), Some(false)));
    let vola = token(&g, "vola@example.org", "secret-2");
    let mut there = None;
    for _ in 0..40 {
        let pieces = run(&g, &vola, &wants("vola@example.org"));
        there = pieces.iter().flat_map(|p| &p.pages).flat_map(|p| &p.messages).find(|m| m.subject == subject).cloned();
        if there.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let there = there.expect("delivered");
    let whole = g.handle(&ask("GET", &format!("/jmap/download/a/{}/m", there.server.id), &[("authorization", &format!("Bearer {vola}"))], b""));
    assert!(!String::from_utf8_lossy(&whole.body).to_lowercase().contains("bcc:"));

    // Nobody reads, or sends as, another.
    let other = call(&g, &vola, "Email/get", json!({"ids": [copy.server.id], "properties": ["id"]}));
    assert_eq!(other["list"], json!([]));
    let forged = call(
        &g,
        &vola,
        "EmailSubmission/set",
        json!({"create": {"s": {"emailId": there.server.id, "identityId": "i", "envelope": {"mailFrom": {"email": "rado@example.org"}, "rcptTo": [{"email": "rado@example.org"}]}}}}),
    );
    assert_eq!(forged["notCreated"]["s"]["type"], "forbiddenMailFrom");
    let forged = call(&g, &vola, "EmailSubmission/set", json!({"create": {"s": {"emailId": there.server.id, "identityId": "i"}}}));
    assert_eq!(forged["notCreated"]["s"]["type"], "forbiddenFrom");

    // Gone for good, and the listing says so.
    let gone = call(&g, &vola, "Email/set", json!({"destroy": [there.server.id, "nonsense"]}));
    assert_eq!((gone["destroyed"].clone(), gone["notDestroyed"]["nonsense"]["type"].clone()), (json!([there.server.id]), json!("notFound")));
    let pieces = run(&g, &vola, &wants("vola@example.org"));
    assert!(pieces.iter().flat_map(|p| &p.pages).flat_map(|p| &p.messages).all(|m| m.subject != subject));
}

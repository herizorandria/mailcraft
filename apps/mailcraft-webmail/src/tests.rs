// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the gateway answers without a mail server, and what it reads out of what one says.

use mailcraft_proto::imap::Mailbox;
use serde_json::{Value, json};

use crate::gateway::{Gateway, Request, Response};
use crate::imap::{Desk, email_id, folders, place};
use crate::sessions::Sessions;
use crate::site::Site;
use crate::{Config, mail, pages};
use mailcraft_model::secret::Secret;

fn site() -> Site {
    let mut s = Site { index: "<html><head><title>x</title></head><body></body></html>".into(), ..Default::default() };
    s.add("app-1.js", "text/javascript", b"let a = 1;\n".repeat(200));
    s
}

/// A gateway in front of nothing: its mail server never answers.
fn alone() -> Gateway {
    Gateway::new(1, 1, site())
}

pub fn ask(method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Request {
    let mut all = vec![("host".to_string(), "webmail.example.org".to_string())];
    all.extend(headers.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    Request { method: method.into(), path: path.into(), query: query.into(), fields: all, body: body.to_vec() }
}

pub fn header<'a>(r: &'a Response, name: &str) -> Option<&'a str> {
    r.fields.iter().find(|(k, _)| *k == name).map(|(_, v)| v.as_str())
}

const HERE: (&str, &str) = ("origin", "https://webmail.example.org");

#[test]
fn nothing_of_the_api_is_answered_to_who_is_not_signed_in() {
    let g = alone();
    for (method, path) in [("GET", "/jmap/session"), ("POST", "/jmap/api"), ("POST", "/jmap/upload/a/"), ("GET", "/jmap/download/a/e/x")] {
        for auth in [None, Some("Bearer 1234"), Some("Basic cmFkbzp4"), Some("Bearer "), Some("x")] {
            let headers: Vec<(&str, &str)> = auth.map(|a| ("authorization", a)).into_iter().collect();
            assert_eq!(g.handle(&ask(method, path, &headers, b"{}")).status, 401, "{path} {auth:?}");
        }
        // A cookie opens the page and never the API.
        assert_eq!(g.handle(&ask(method, path, &[("cookie", "__Host-mailcraft=1")], b"{}")).status, 401);
    }
}

#[test]
fn the_sign_in_page_runs_nothing_and_isnt_framed() {
    let r = alone().handle(&ask("GET", "/", &[("accept-language", "fr-FR,fr;q=0.9")], b""));
    let html = String::from_utf8(r.body.clone()).unwrap();
    assert!(html.contains("Se connecter") && !html.contains("<script"));
    let csp = header(&r, "content-security-policy").unwrap();
    assert!(csp.contains("default-src 'none'") && csp.contains("frame-ancestors 'none'") && !csp.contains("unsafe-inline"));
    assert_eq!(header(&r, "cache-control"), Some("no-store"));
    // With `no-referrer` the form would come from the origin `null`, and be turned away.
    assert_eq!(header(&r, "referrer-policy"), Some("same-origin"));
}

#[test]
fn the_light_version_has_no_app_and_no_api() {
    let mut g = Gateway::new(1, 1, Site::default());
    g.light = true;
    for (method, path) in [("GET", "/jmap/session"), ("POST", "/jmap/api"), ("GET", "/app-1.js"), ("GET", "/index-1_bg.wasm")] {
        assert_eq!(g.handle(&ask(method, path, &[("authorization", "Bearer x")], b"{}")).status, 404, "{path}");
    }
    let page = String::from_utf8(g.handle(&ask("GET", "/", &[], b"")).body).unwrap();
    assert!(page.contains("name=\"password\"") && !page.contains("kept in this browser"));

    let folder = std::env::temp_dir().join(format!("mailcraft-light-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    for name in ["index.html", "app.js", "voice.js", "voice_bg.wasm"] {
        std::fs::write(folder.join(name), "x").unwrap();
    }
    let site = Site::light(&folder);
    let mut names: Vec<&str> = site.files.keys().map(String::as_str).collect();
    names.sort();
    assert_eq!((names, site.index.as_str()), (vec!["voice.js", "voice_bg.wasm"], ""));
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(Site::light(&folder).files.is_empty());
}

#[test]
fn a_form_of_another_site_signs_nobody_in() {
    let g = alone();
    let form = b"email=a%40example.org&password=x";
    for origin in [None, Some("https://evil.example"), Some("null"), Some("http://webmail.example.org")] {
        let headers: Vec<(&str, &str)> = origin.map(|o| ("origin", o)).into_iter().collect();
        assert_eq!(g.handle(&ask("POST", "/sign-in", &headers, form)).status, 403, "{origin:?}");
    }
    // This site's own: tried, and the mail server that isn't there is said.
    assert_eq!(g.handle(&ask("POST", "/sign-in", &[HERE], form)).status, 503);
    // What can't be an address or a password never reaches the mail server.
    for bad in ["email=a&password=x", "email=a%40b%22&password=x", "email=a%40b&password=", "email=a%40b&password=x%0D%0ANOOP", "", "%", "&&=&"] {
        assert_eq!(g.handle(&ask("POST", "/sign-in", &[HERE], bad.as_bytes())).status, 401, "{bad}");
    }
}

#[test]
fn signing_out_takes_the_cookie_and_what_the_browser_kept() {
    let r = alone().handle(&ask("GET", "/sign-out", &[("cookie", "__Host-mailcraft=1")], b""));
    let cookie = header(&r, "set-cookie").unwrap();
    for part in ["__Host-mailcraft=;", "Secure", "HttpOnly", "SameSite=Strict", "Max-Age=0"] {
        assert!(cookie.contains(part), "{cookie}");
    }
    assert_eq!((r.status, header(&r, "clear-site-data")), (303, Some("\"storage\"")));
}

#[test]
fn what_somebody_typed_is_text_on_the_page() {
    let page = pages::sign_in(false, "\"><script>alert(1)</script>", Some(pages::No::Wrong), false);
    assert!(!page.contains("<script"));
    let app = pages::app("<head></head>", "o'\"<b>@example.org", "tok", "https://h", None, false);
    assert!(app.contains("<meta name=\"mailcraft-host\"") && !app.contains("<b>") && !app.contains("m/ask"));
    assert!(pages::app("<head></head>", "a@example.org", "tok", "https://h", None, true).contains("m/ask"));
}

#[test]
fn only_the_apps_own_files_are_served() {
    let g = alone();
    for path in ["/../etc/passwd", "/%2e%2e/x", "/app-1.js/", "//app-2.js", "/index.htm", "/.well-known/x"] {
        assert_eq!(g.handle(&ask("GET", path, &[], b"")).status, 404, "{path}");
    }
    let whole = g.handle(&ask("GET", "/app-1.js", &[], b""));
    let packed = g.handle(&ask("GET", "/app-1.js", &[("accept-encoding", "br, gzip;q=0.8")], b""));
    assert_eq!((whole.status, header(&whole, "content-encoding")), (200, None));
    assert_eq!(header(&packed, "content-encoding"), Some("gzip"));
    assert!(packed.body.len() < whole.body.len());
}

#[test]
fn the_server_can_ask_for_french() {
    let mut s = Site { index: "<html lang=\"en\"><script src=\"./init-1.js\"></script>Loading MailCraft&hellip;".into(), ..Default::default() };
    s.add("init-1.js", "text/javascript", b"start()".to_vec());
    s.in_french();
    assert!(s.index.contains("lang=\"fr\"") && s.index.contains("./init-1.js?fr") && s.index.contains("Chargement"));
    let g = Gateway::new(1, 1, s);
    let js = String::from_utf8(g.handle(&ask("GET", "/init-1.js?fr", &[], b"")).body).unwrap();
    assert!(js.starts_with("Object.defineProperty(navigator") && js.ends_with("start()"));
    let page = String::from_utf8(g.handle(&ask("GET", "/", &[("accept-language", "en")], b"")).body).unwrap();
    assert!(page.contains("Connectez-vous"));
}

#[test]
fn brotli_from_the_package_goes_to_who_takes_it() {
    let folder = std::env::temp_dir().join(format!("mailcraft-br-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    for (name, body) in [("index.html", "<head></head>"), ("app-1.js", "whole"), ("app-1.js.br", "small")] {
        std::fs::write(folder.join(name), body).unwrap();
    }
    let g = Gateway::new(1, 1, Site::load(&folder).unwrap());
    std::fs::remove_dir_all(&folder).unwrap();
    let br = g.handle(&ask("GET", "/app-1.js", &[("accept-encoding", "gzip, br")], b""));
    assert_eq!((header(&br, "content-encoding"), br.body.as_slice()), (Some("br"), b"small".as_slice()));
    assert_eq!(header(&g.handle(&ask("GET", "/app-1.js", &[("accept-encoding", "gzip")], b"")), "content-encoding"), None);
    assert_eq!(g.handle(&ask("GET", "/app-1.js.br", &[], b"")).status, 404);
}

#[test]
fn sessions_end_and_tries_are_counted() {
    let s = Sessions::default();
    let open = |email: &str| s.open(email, Secret::new("p"), Desk::new(1)).unwrap();
    let cookie = open("a@example.org");
    let token = s.of_cookie(&cookie).unwrap().token.as_str().to_string();
    assert!(s.of_token(&token).is_some() && s.of_token(&cookie).is_none() && s.of_cookie(&token).is_none());
    s.close(&cookie);
    assert!(s.of_cookie(&cookie).is_none() && s.of_token(&token).is_none());
    let cookie = open("a@example.org");
    let (one, other) = (s.of_cookie(&cookie).unwrap(), open("a@example.org"));
    s.end(&one);
    assert!(s.of_cookie(&cookie).is_none() && s.of_token(one.token.as_str()).is_none() && s.of_cookie(&other).is_some());
    // The oldest of one address goes when it has too many.
    let first = open("b@example.org");
    for _ in 0..20 {
        open("b@example.org");
    }
    assert!(s.of_cookie(&first).is_none());
    for _ in 0..10 {
        assert!(s.may_try("1.2.3.4", "c@example.org"));
        s.failed("1.2.3.4", "c@example.org");
    }
    assert!(!s.may_try("5.6.7.8", "c@example.org"), "the mailbox is guarded from everywhere");
    assert!(s.may_try("1.2.3.4", "d@example.org"));
    // A connection has a whole /64 of IPv6 addresses, and one count.
    for n in 0..20 {
        s.failed(&format!("2001:db8:1:2::{n:x}"), &format!("{n}@example.org"));
    }
    assert!(!s.may_try("2001:db8:1:2:ffff::1", "e@example.org") && s.may_try("2001:db8:1:3::1", "e@example.org"));
    assert!(s.may_try("::ffff:1.2.3.4", "e@example.org"), "an IPv4 address is counted as itself");
    for _ in 0..10 {
        s.failed("1.2.3.4", "x@example.org");
    }
    assert!(!s.may_try("1.2.3.4", "d@example.org"), "and one address can't try them all");
}

#[test]
fn mailboxes_have_their_place_and_one_role_each() {
    let m = |raw: &str, flags: &[&str], d: char| Mailbox {
        name: raw.into(),
        raw: raw.into(),
        delimiter: Some(d),
        flags: flags.iter().map(|f| f.to_string()).collect(),
    };
    let list = [
        m("INBOX", &[], '.'),
        m("Spam", &["\\Junk"], '.'),
        m("Junk", &[], '.'),
        m("Sent", &[], '.'),
        m("Projets", &[], '.'),
        m("Projets.Site", &[], '.'),
        m("x", &["\\Noselect"], '.'),
    ];
    let f = folders(&list);
    let of = |name: &str| f.iter().find(|x| x.name == name).unwrap();
    assert_eq!((of("Inbox").role, of("Spam").role, of("Junk").role, of("Sent").role), (Some("inbox"), Some("junk"), None, Some("sent")));
    assert_eq!(of("Site").parent.as_ref(), Some(&of("Projets").id));
    assert_eq!(f.len(), 6);
    // With the `INBOX.` namespace they are its fellows.
    let f = folders(&[m("INBOX", &[], '.'), m("INBOX.Sent", &["\\Sent"], '.'), m("INBOX.A.B", &[], '.')]);
    assert!(f.iter().all(|x| x.parent.is_none()), "{f:?}");
}

#[test]
fn a_message_is_named_by_where_it_is() {
    let folder = crate::imap::folder_id("INBOX");
    let id = email_id(&folder, 7, 42);
    assert_eq!(place(&id), Some((folder, 7, 42)));
    for bad in ["", "e", "e-1-2", "x-1-2", "e00000000000000000000-1-0", "e00000000000000000000-1-2-3", "eé-1-2", "u123"] {
        assert_eq!(place(bad), None, "{bad}");
    }
}

#[test]
fn dates_and_headers_are_read_as_they_come() {
    assert_eq!(mail::internal_date("17-Jul-1996 02:44:25 -0700").map(mail::utc_date).as_deref(), Some("1996-07-17T09:44:25Z"));
    for bad in ["", "17-Jul-1996", "99-Jul-1996 02:44:25 -0700", "17-Jul-1996 02:44:25 é7000", "1-Jan-2026 1:1:1 +"] {
        assert_eq!(mail::internal_date(bad), None, "{bad}");
    }
    let got = mail::fields(b"Subject: a\r\n b\r\nnonsense\r\nTo:x\n\nBody: no\r\n");
    assert_eq!(got, [("Subject".to_string(), " a\r\n b".to_string()), ("To".into(), "x".into())]);
    assert!(mail::fields(&[0xff; 50]).is_empty() && mail::fields(b" x").is_empty());
}

#[test]
fn nobody_is_told_of_a_blind_copy() {
    let out = |t: &str| String::from_utf8(crate::send::without_bcc(t.as_bytes())).unwrap();
    assert_eq!(
        out("To: a@b.example\r\nBcc: x@b.example,\r\n y@b.example\r\nSubject: s\r\n\tt\r\n\r\nBcc: in the text\r\n"),
        "To: a@b.example\r\nSubject: s\r\n\tt\r\n\r\nBcc: in the text\r\n"
    );
    assert_eq!(out("BCC : x\nTo: y\n\nz"), "To: y\n\nz");
    for same in ["", "\r\n", "To: a", "Subject: bcc: x\r\n\r\n"] {
        assert_eq!(out(same), same);
    }
}

#[test]
fn it_listens_to_this_machine_alone() {
    let read = |line: &str| Config::read(line.split_whitespace().map(str::to_string));
    assert!(read("--site x").is_ok() && read("--site x --listen [::1]:80 --imap 1143").is_ok());
    assert!(read("--light").is_ok_and(|c| c.light && c.site.is_none()) && read("--light --site x --imap 1143").is_ok_and(|c| c.site.is_some()));
    assert_eq!(read("--site x --listen unix:/run/m/web.sock").unwrap().listen, crate::Listen::Socket("/run/m/web.sock".into()));
    for bad in [
        "",
        "--site",
        "--site x --listen 0.0.0.0:80",
        "--site x --listen 10.0.0.1:80",
        "--site x --listen unix:here",
        "--site x --imap 0",
        "--what x",
    ] {
        assert!(read(bad).is_err(), "{bad}");
    }
}

/// The JSON of an answer.
pub fn read(r: &Response) -> Value {
    serde_json::from_slice(&r.body).unwrap_or(json!(null))
}

#[test]
fn the_light_version_takes_french_and_brotli_too() {
    let folder = std::env::temp_dir().join(format!("mailcraft-light-br-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    for (name, body) in [("voice.js", "whole"), ("voice.js.br", "small")] {
        std::fs::write(folder.join(name), body).unwrap();
    }
    let mut site = Site::light(&folder);
    std::fs::remove_dir_all(&folder).unwrap();
    site.in_french();
    let mut g = Gateway::new(1, 1, site);
    g.light = true;
    let page = String::from_utf8(g.handle(&ask("GET", "/", &[("accept-language", "en")], b"")).body).unwrap();
    assert!(page.contains("Connectez-vous"));
    assert_eq!(g.handle(&ask("GET", "/voice.js", &[("accept-encoding", "br")], b"")).body, b"small");
}

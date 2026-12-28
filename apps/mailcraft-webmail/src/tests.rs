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

#[test]
fn a_download_cut_off_goes_on_from_where_it_was() {
    let mut s = Site { index: "<head></head>".into(), ..Default::default() };
    s.add("app_bg.wasm", "application/wasm", b"0123456789".to_vec());
    let g = Gateway::new(1, 1, s);
    let get = |fields: &[(&str, &str)]| g.handle(&ask("GET", "/app_bg.wasm", fields, b""));
    let whole = get(&[]);
    let mark = header(&whole, "etag").unwrap().to_string();
    assert_eq!((whole.status, header(&whole, "accept-ranges")), (200, Some("bytes")));
    let rest = get(&[("range", "bytes=4-"), ("if-range", &mark)]);
    assert_eq!((rest.status, header(&rest, "content-range"), rest.body.as_slice()), (206, Some("bytes 4-9/10"), b"456789".as_slice()));
    // Another version by now, or a range that isn't the rest: the whole.
    for fields in [
        &[("range", "bytes=4-"), ("if-range", "\"old\"")][..],
        &[("range", "bytes=2-5")],
        &[("range", "bytes=10-")],
        &[("range", "bytes=-3")],
        &[("range", "junk")],
    ] {
        assert_eq!((get(fields).status, get(fields).body.len()), (200, 10), "{fields:?}");
    }
    assert_eq!(get(&[("if-none-match", &mark)]).status, 304);
}

#[test]
fn the_first_page_says_how_far_the_program_is() {
    let folder = std::env::temp_dir().join(format!("mailcraft-part-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let index = "<html lang=\"en\"><script src=\"./init-1.js\"></script><link rel=\"modulepreload\" href=\"./app.js\"><link rel=\"preload\" href=\"./app_bg.wasm\" as=\"fetch\"></head>Loading MailCraft&hellip;";
    for (name, body) in [
        ("index.html", index),
        ("init-1.js", "import init from './app.js';\nconst wasm = await init({ module_or_path: './app_bg.wasm' });\n"),
        ("app_bg.wasm", "wasm"),
    ] {
        std::fs::write(folder.join(name), body).unwrap();
    }
    let mut s = Site::load(&folder).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    s.in_french();
    assert!(
        s.index.contains("mailcraft_part") && s.index.contains("Lire vos mails en attendant") && s.index.contains("modulepreload"),
        "{}",
        s.index
    );
    assert!(!s.without_meanwhile().contains("href=\"m/\"") && s.without_meanwhile().contains("mailcraft_part"));
    assert!(!s.index.contains("app_bg.wasm") && s.index.contains("</head>"), "{}", s.index);
    let js = String::from_utf8(s.files["init-1.js"].whole.clone()).unwrap();
    assert!(js.contains("fetch('./app_bg.wasm')") && js.contains("got * 100 / 4)") && js.contains("module_or_path: await arriving()"), "{js}");
}

#[test]
fn the_light_pages_can_come_first_and_lead_to_the_app() {
    let mut g = alone();
    g.light_first = true;
    let page = |path: &str| g.handle(&ask("GET", path, &[], b""));
    // (Nobody is signed in: the sign-in page either way. Signed in, it is tried with a server in `phone_tests`.)
    assert_eq!((page("/").status, page("/?full").status), (200, 200));
    // The choice is kept in the browser, and taken back.
    let kept = page("/?full");
    assert!(header(&kept, "set-cookie").is_some_and(|c| c.starts_with("__Host-mailcraft-whole=1;") && c.contains("HttpOnly")));
    assert!(header(&page("/"), "set-cookie").is_none());
    let back = page("/?light");
    assert_eq!(header(&back, "location"), Some("/m/"));
    assert!(header(&back, "set-cookie").is_some_and(|c| c.starts_with("__Host-mailcraft-whole=;") && c.contains("Max-Age=0")));
    let read = |line: &str| Config::read(line.split_whitespace().map(str::to_string));
    assert!(read("--site x --light-first").is_ok_and(|c| c.light_first && !c.light) && read("--light-first").is_err());
}

#[test]
fn a_computer_gets_the_app_and_a_phone_the_light_pages() {
    let mut g = alone();
    let cookie = format!("{}={}", "__Host-mailcraft", g.sessions.open("vola@example.org", Secret::new("x"), Desk::new(1)).unwrap());
    let place = |g: &Gateway, path: &str, agent: &str| {
        let r = g.handle(&ask("GET", path, &[("cookie", cookie.as_str()), ("user-agent", agent)], b""));
        (r.status, header(&r, "location").unwrap_or_default().to_string())
    };
    let (computer, phone) = ("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/150.0", "Mozilla/5.0 (Linux; Android 16) Mobile Safari/537.36");
    let to = |p: &str| (303, p.to_string());
    for path in ["/m", "/m/", "/m/folders", "/m/new", "/m/f/m1?p=2"] {
        assert_eq!(place(&g, path, computer), to("/"), "{path}");
        assert_ne!(place(&g, path, phone), to("/"), "{path}");
    }
    assert_eq!(place(&g, "/", computer).0, 200);
    assert_eq!(place(&g, "/", phone), to("/m/"));
    // Where they are asked to come first, a computer has them.
    g.light_first = true;
    assert_eq!(place(&g, "/", computer), to("/m/"));
    assert_ne!(place(&g, "/m/", computer), to("/"));
}

#[test]
fn the_assistant_opens_in_a_frame_of_this_site_only() {
    let g = alone();
    let cookie = format!("__Host-mailcraft={}", g.sessions.open("vola@example.org", Secret::new("x"), Desk::new(1)).unwrap());
    let get = |path: &str, site: &str, dest: &str| {
        g.handle(&ask("GET", path, &[("cookie", cookie.as_str()), ("sec-fetch-site", site), ("sec-fetch-dest", dest)], b""))
    };
    // Back to the list, from the frame, is back to the assistant; the app never opens in itself.
    assert_eq!(get("/m/", "same-origin", "iframe").status, 404);
    g.set_assistant(Some(crate::ask::Assistant::to(mailcraft_assistant::Config::default().with_key("k"))));
    assert_eq!(header(&get("/m/", "same-origin", "iframe"), "location"), Some("/m/ask?about="));
    assert_eq!(header(&get("/m/", "same-origin", "document"), "location"), Some("/"));
    let framed = |r: &Response| {
        (header(r, "x-frame-options").unwrap().to_string(), header(r, "content-security-policy").unwrap().contains("frame-ancestors 'self'"))
    };
    assert_eq!(framed(&get("/m/e/none", "same-origin", "iframe")), ("SAMEORIGIN".into(), true));
    for (site, dest) in [("cross-site", "iframe"), ("same-site", "iframe"), ("same-origin", "document")] {
        assert_eq!(framed(&get("/m/e/none", site, dest)), ("DENY".into(), false), "{site} {dest}");
    }
    assert_eq!(framed(&get("/", "same-origin", "iframe")), ("DENY".into(), false));
    let app = |assistant| pages::app("<head></head>", "a@example.org", "t", "https://w.example", None, assistant);
    assert!(app(true).contains("assistant-panel.js") && !app(false).contains("assistant-panel"));
    assert_eq!((get("/assistant-panel.js", "same-origin", "script").status, get("/assistant-panel.css", "same-origin", "style").status), (200, 200));
}

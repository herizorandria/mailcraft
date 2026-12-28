// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! What each address answers, without a socket: [`Gateway::handle`] takes a request read whole.

use std::io::Write as _;
use std::sync::{Arc, PoisonError, RwLock};

use mailcraft_model::secret::Secret;
use serde_json::{Value, json};

use crate::assistant_settings::{Settings, Then};
use crate::imap::{Desk, Trouble};
use crate::mcp_access::Access;
use crate::pages::{self, No};
use crate::sessions::{Session, Sessions, digest, lock};
use crate::signatures::Signatures;
use crate::site::Site;
use crate::{api, ask, mail, mcp_server, phone};

/// The most a request may be: a call of the API, and a message to be sent.
pub const MAX_API: usize = 8 << 20;
pub const MAX_UPLOAD: usize = 40 << 20;

const COOKIE: &str = "__Host-mailcraft";
/// Whose mail the browser keeps (a digest), so that another's isn't found there.
const WHOSE: &str = "__Host-mailcraft-whose";
/// What puts the assistant beside the app.
const PANEL: &str = include_str!("panel.js");
const PANEL_STYLE: &str = include_str!("panel.css");
/// Set in a browser whose owner prefers the browser app to the light pages.
const WHOLE: &str = "__Host-mailcraft-whole";
const CSP: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' blob: data:; \
                   connect-src 'self'; font-src 'self'; frame-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

pub struct Request {
    pub method: String,
    pub path: String,
    /// What follows the `?`, as it came.
    pub query: String,
    /// Names in lower case.
    pub fields: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    pub fn cookie(&self, name: &str) -> Option<&str> {
        let all = self.fields.iter().filter(|(k, _)| k == "cookie").flat_map(|(_, v)| v.split(';'));
        all.filter_map(|c| c.trim().split_once('=')).find(|(k, _)| *k == name).map(|(_, v)| v)
    }
}

#[derive(Debug, Default)]
pub struct Response {
    pub status: u16,
    pub fields: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn new(status: u16, kind: &str, body: impl Into<Vec<u8>>) -> Response {
        let headers = vec![
            ("content-type", kind.to_string()),
            ("x-content-type-options", "nosniff".into()),
            // (Not `no-referrer`: with it a browser sends the sign-in form from the origin `null`.)
            ("referrer-policy", "same-origin".into()),
            ("cache-control", "no-store".into()),
        ];
        Response { status, fields: headers, body: body.into() }
    }
    pub fn text(status: u16, text: &str) -> Response {
        Response::new(status, "text/plain; charset=utf-8", text)
    }
    pub fn json(status: u16, v: &Value) -> Response {
        Response::new(status, "application/json", v.to_string())
    }
    /// Problem details (RFC 9457).
    pub fn problem(status: u16, kind: &str, detail: &str) -> Response {
        let v = json!({"type": kind, "status": status, "detail": detail});
        Response::new(status, "application/problem+json", v.to_string())
    }
    pub fn page(status: u16, html: String) -> Response {
        Response::new(status, "text/html; charset=utf-8", html)
            .with("content-security-policy", CSP)
            .with("cross-origin-opener-policy", "same-origin")
            .with("x-frame-options", "DENY")
    }
    pub fn with(mut self, name: &'static str, value: impl Into<String>) -> Response {
        if name == "cache-control" {
            self.fields.retain(|(k, _)| *k != name);
        }
        self.fields.push((name, value.into()));
        self
    }
    /// Let into a frame of this site's own pages, and of no other's.
    fn in_our_frame(mut self) -> Response {
        for (name, value) in &mut self.fields {
            match *name {
                "content-security-policy" => *value = value.replace("frame-ancestors 'none'", "frame-ancestors 'self'"),
                "x-frame-options" => *value = "SAMEORIGIN".into(),
                _ => {}
            }
        }
        self
    }
    pub fn to(place: &str) -> Response {
        Response::text(303, "").with("location", place)
    }
}

/// How a cookie is set: for HTTPS, for no script, and for no other site's requests.
const KEEP: &str = "Path=/; Secure; HttpOnly; SameSite=Strict";

/// The answer to trouble with the mail server.
pub fn troubled(t: &Trouble) -> Response {
    match t {
        Trouble::Refused => Response::problem(401, "about:blank", "the mail server refused the password"),
        Trouble::Down => Response::problem(503, "about:blank", "the mail server doesn't answer").with("retry-after", "30"),
        Trouble::Said(why) => Response::problem(500, "about:blank", why),
    }
}

pub struct Gateway {
    imap: u16,
    smtp: u16,
    site: Site,
    pub(crate) sessions: Sessions,
    /// Another takes its place when an administrator changes the settings.
    assistant: RwLock<Option<Arc<ask::Assistant>>>,
    pub settings: Option<Settings>,
    pub signatures: Option<Signatures>,
    /// The keys people gave other programs to their mailbox, where that is offered.
    pub access: Option<Access>,
    /// The light version: no browser app and no API for it.
    pub light: bool,
    /// The light pages first, on a computer too; the browser app when it is asked for.
    pub light_first: bool,
}

impl Gateway {
    pub fn new(imap: u16, smtp: u16, site: Site) -> Gateway {
        Gateway {
            imap,
            smtp,
            site,
            sessions: Sessions::default(),
            assistant: RwLock::default(),
            settings: None,
            signatures: None,
            access: None,
            light: false,
            light_first: false,
        }
    }

    pub fn set_assistant(&self, a: Option<ask::Assistant>) {
        *self.assistant.write().unwrap_or_else(PoisonError::into_inner) = a.map(Arc::new);
    }

    /// (Taken out, not borrowed: a request that takes its time doesn't hold up a change.)
    fn assistant(&self) -> Option<Arc<ask::Assistant>> {
        self.assistant.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn sweep(&self) {
        self.sessions.sweep();
        if let Some(access) = &self.access {
            access.sweep();
        }
    }

    pub fn handle(&self, r: &Request) -> Response {
        match (r.method.as_str(), r.path.as_str()) {
            ("GET" | "HEAD", "/" | "/index.html") => self.home(r),
            ("GET", "/sign-in.css") => Response::new(200, "text/css; charset=utf-8", pages::STYLE).with("cache-control", "public, max-age=3600"),
            ("GET", "/assistant-panel.js") => {
                Response::new(200, "text/javascript; charset=utf-8", PANEL).with("cache-control", "public, max-age=300")
            }
            ("GET", "/assistant-panel.css") => {
                Response::new(200, "text/css; charset=utf-8", PANEL_STYLE).with("cache-control", "public, max-age=300")
            }
            ("GET", "/sign-in") => Response::to("/"),
            ("POST", "/sign-in") => self.sign_in(r),
            ("GET", "/sign-out") => self.sign_out(r),
            (_, "/mcp") => match &self.access {
                Some(access) => mcp_server::handle(access, r, self.imap, self.smtp, self.french(r), origin(r).as_deref()),
                None => Response::text(404, "nothing here"),
            },
            ("GET", "/health") => Response::text(200, "ok"),
            (_, path) if path == "/m" || path.starts_with("/m/") => {
                let answer = self.light_pages(r, path);
                // The assistant beside the app is one of these pages in a frame of this very site's.
                if framed(r) { answer.in_our_frame() } else { answer }
            }
            (_, path) if path.starts_with("/jmap/") && !self.light => match self.signed_in(r) {
                Some(s) => {
                    let answer = self.jmap(r, &s);
                    if answer.status == 401 {
                        self.sessions.end(&s);
                    }
                    answer
                }
                None => Response::problem(401, "about:blank", "not signed in"),
            },
            ("GET", path) => self.file(r, path.trim_start_matches('/')),
            _ => Response::text(404, "nothing here"),
        }
    }

    fn light_pages(&self, r: &Request, path: &str) -> Response {
        let Some(s) = r.cookie(COOKIE).and_then(|c| self.sessions.of_cookie(c)) else {
            // (The icon and the name are asked for without the cookie.)
            return phone::open_file(path).unwrap_or_else(|| {
                if framed(r) {
                    Response::text(401, "Session terminée : rechargez la page. / Signed out: reload the page.")
                } else {
                    Response::to("/")
                }
            });
        };
        // On a computer the browser app takes the place of the pages that list and write mail. (Those of
        // the assistant, of its answers' messages, of the settings and of the signature are its own too.)
        if r.method == "GET" && self.app_only(r) && (["/m", "/m/", "/m/folders", "/m/new"].contains(&path) || path.starts_with("/m/f/")) {
            // (In the frame beside the app, it is the assistant that one goes back to.)
            return match framed(r) {
                false => Response::to("/"),
                true if self.has_assistant(&s.email) => Response::to("/m/ask?about="),
                true => Response::text(404, "L'assistant est arrêté. / The assistant is off."),
            };
        }
        // What changes something comes from a form of this very site's.
        if r.method != "GET" && !(r.method == "POST" && own_form(r)) {
            return Response::text(403, "the form must come from this site");
        }
        let administers = self.settings.as_ref().filter(|all| all.is_administrator(&s.email));
        if path == "/m/assistant-settings" {
            let Some(settings) = administers else { return Response::to("/m/") };
            let (answer, then) = settings.handle(r, self.french(r));
            if let Then::Use(a) = then {
                self.set_assistant(a.map(|a| *a));
            }
            return answer;
        }
        if path == "/m/mcp"
            && let Some(access) = &self.access
        {
            return access.page(r, &s, self.french(r));
        }
        let assistant = self.assistant();
        let has = phone::Has {
            assistant: assistant.as_deref(),
            administers: administers.is_some(),
            voice: self.site.files.contains_key("voice.js"),
            access: self.access.is_some(),
            signatures: self.signatures.as_ref(),
            light: self.light || self.light_first && !handheld(r),
            whole: !self.light,
        };
        let answer = phone::handle(r, &s, self.smtp, self.french(r), &has);
        if answer.status == 401 {
            self.sessions.end(&s);
            return Response::to("/");
        }
        answer
    }

    /// The session of a request of the app's: by the page's token, never by a cookie, so that no
    /// other site's page can ask in the owner's name.
    fn signed_in(&self, r: &Request) -> Option<std::sync::Arc<Session>> {
        let (scheme, token) = r.field("authorization")?.split_once(' ')?;
        scheme.eq_ignore_ascii_case("bearer").then(|| self.sessions.of_token(token.trim()))?
    }

    fn file(&self, r: &Request, name: &str) -> Response {
        let Some(f) = self.site.files.get(name) else { return Response::text(404, "nothing here") };
        // (Each name holds its content's digest, but the fonts' and licences'.)
        let answer = |body: &[u8], how: &str| {
            // Each form of it is another content, and has another mark.
            let mark = format!("\"{}{how}\"", f.mark);
            let part = r.field("range").filter(|_| r.field("if-range").is_none_or(|m| m == mark)).and_then(|v| from(v, body.len()));
            let sent = match part {
                Some(at) => Response::new(206, f.kind, body.get(at..).unwrap_or_default())
                    .with("content-range", format!("bytes {at}-{}/{}", body.len().saturating_sub(1), body.len())),
                None if r.field("if-none-match") == Some(mark.as_str()) => Response::new(304, f.kind, ""),
                None => Response::new(200, f.kind, body),
            };
            sent.with("cache-control", "public, max-age=2592000").with("vary", "accept-encoding").with("accept-ranges", "bytes").with("etag", mark)
        };
        let takes = |how: &str| r.field("accept-encoding").is_some_and(|v| v.split(',').any(|c| c.trim().split(';').next() == Some(how)));
        match (&f.brotli, &f.gzip) {
            (Some(z), _) if takes("br") => answer(z, "-br").with("content-encoding", "br"),
            (_, Some(z)) if takes("gzip") => answer(z, "-gz").with("content-encoding", "gzip"),
            _ => answer(&f.whole, ""),
        }
    }

    fn french(&self, r: &Request) -> bool {
        self.site.french || r.field("accept-language").is_some_and(|l| l.trim_start().to_ascii_lowercase().starts_with("fr"))
    }

    fn has_assistant(&self, email: &str) -> bool {
        self.assistant().is_some() || self.settings.as_ref().is_some_and(|all| all.is_administrator(email))
    }

    /// Whether this screen gets the browser app and no list of the light pages': a computer, unless they come first.
    fn app_only(&self, r: &Request) -> bool {
        !self.light && !self.light_first && !handheld(r)
    }

    fn home(&self, r: &Request) -> Response {
        let signed = r.cookie(COOKIE).and_then(|c| self.sessions.of_cookie(c));
        // The browser app, once asked for, opens by itself in this browser until `/?light` is asked for.
        if r.query == "light" && !self.light {
            return Response::to("/m/").with("set-cookie", format!("{WHOLE}=; {KEEP}; Max-Age=0"));
        }
        let chosen = r.query == "full" || r.cookie(WHOLE).is_some();
        let small = self.light || !chosen && (self.light_first || handheld(r));
        let answer = match (signed, origin(r)) {
            (Some(_), _) if small => Response::to("/m/"),
            (Some(s), Some(origin)) => Response::page(
                200,
                pages::app(
                    &if self.app_only(r) { self.site.without_meanwhile() } else { self.site.index.clone() },
                    &s.email,
                    s.token.as_str(),
                    &origin,
                    self.signatures.as_ref().map(|all| all.of(&s.email)),
                    // (Until there is one, whoever sets it up gets to its settings.)
                    self.has_assistant(&s.email),
                ),
            ),
            _ => Response::page(200, pages::sign_in(self.french(r), "", None, self.light)),
        };
        if r.query == "full" && !small { answer.with("set-cookie", format!("{WHOLE}=1; {KEEP}; Max-Age=31536000")) } else { answer }
    }

    fn sign_in(&self, r: &Request) -> Response {
        // A form of this very site's: a browser says where one comes from.
        if !own_form(r) {
            return Response::text(403, "the form must come from this site");
        }
        let form = form(&r.body);
        let field = |name: &str| form.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()).unwrap_or_default();
        let email = field("email").trim().to_lowercase();
        let again = |status, no| Response::page(status, pages::sign_in(self.french(r), &email, Some(no), self.light));
        let sound = email.len() <= 254 && email.contains('@') && email.chars().all(|c| c.is_ascii_graphic() && !"\"\\<>".contains(c));
        let password = Secret::new(field("password"));
        if !sound || password.as_str().is_empty() || password.as_str().len() > 1_000 || password.as_str().contains(['\r', '\n', '\0']) {
            return again(401, No::Wrong);
        }
        // (nginx says who asks; it is the only one that reaches this port. Without it, all count as one.)
        let from = r.field("x-real-ip").unwrap_or("?").chars().take(64).collect::<String>();
        if !self.sessions.may_try(&from, &email) {
            return again(429, No::TooMany);
        }
        let mut desk = Desk::new(self.imap);
        match desk.open(&email, password.as_str()) {
            Ok(_) => {}
            Err(Trouble::Refused) => {
                self.sessions.failed(&from, &email);
                return again(401, No::Wrong);
            }
            Err(_) => return again(503, No::Unreachable),
        }
        if let Some(old) = r.cookie(COOKIE) {
            self.sessions.close(old);
        }
        let Some(cookie) = self.sessions.open(&email, password, desk) else { return again(503, No::Unreachable) };
        // Who signed in, and from where: what tells the server's owner of a stolen password.
        // (Written, not `println!`, which ends the request when nobody reads the output.)
        let _ = writeln!(std::io::stdout(), "mailcraft-webmail: signed in {email} from {from}");
        let whose = digest(email.as_bytes());
        let answer = Response::to("/")
            .with("set-cookie", format!("{COOKIE}={cookie}; {KEEP}"))
            .with("set-cookie", format!("{WHOSE}={whose}; {KEEP}; Max-Age=31536000"));
        // Another person's mail may be kept in this browser: it goes first.
        // (The light version keeps none, so what a full one kept before it goes too.)
        if !self.light && r.cookie(WHOSE) == Some(whose.as_str()) { answer } else { answer.with("clear-site-data", "\"storage\"") }
    }

    fn sign_out(&self, r: &Request) -> Response {
        // (A link on another site brings no cookie, `SameSite=Strict`, and signs nobody out.)
        let Some(cookie) = r.cookie(COOKIE) else { return Response::to("/") };
        self.sessions.close(cookie);
        Response::to("/").with("set-cookie", format!("{COOKIE}=; {KEEP}; Max-Age=0")).with("clear-site-data", "\"storage\"")
    }

    fn jmap(&self, r: &Request, s: &Session) -> Response {
        let mut desk = lock(&s.desk);
        match (r.method.as_str(), r.path.as_str()) {
            ("GET", "/jmap/session") => Response::json(200, &api::session(&s.email)),
            ("POST", "/jmap/api") => api::call(&mut desk, s, self.smtp, &r.body),
            ("POST", "/jmap/upload/a/") => match desk.keep(&r.body) {
                Some(id) => {
                    let kind = r.field("content-type").unwrap_or("application/octet-stream");
                    Response::json(201, &json!({"accountId": api::ACCOUNT, "blobId": id, "type": kind, "size": r.body.len()}))
                }
                None => Response::problem(413, "urn:ietf:params:jmap:error:limit", "too large"),
            },
            ("GET", path) => {
                let blob = path.strip_prefix("/jmap/download/a/").and_then(|p| p.split_once('/')).map(|(blob, _)| blob);
                match blob.map(|b| mail::blob(&mut desk, s, b)) {
                    Some(Ok(Some(bytes))) => {
                        Response::new(200, "application/octet-stream", bytes).with("content-disposition", "attachment; filename=\"message.eml\"")
                    }
                    Some(Err(e)) => troubled(&e),
                    _ => Response::problem(404, "about:blank", "no such blob"),
                }
            }
            _ => Response::problem(404, "about:blank", "nothing here"),
        }
    }
}

/// This site's own origin, as the browser sees it. TLS ends before the gateway, and a cookie it
/// sets is for HTTPS alone; a browser takes loopback for as good, for trying it.
fn origin(r: &Request) -> Option<String> {
    let host = r.field("host").filter(|h| !h.is_empty() && h.len() <= 260 && h.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c)))?;
    let name = host.rsplit_once(':').map_or(host, |(n, _)| n);
    let scheme = if matches!(name, "localhost" | "127.0.0.1") { "http" } else { "https" };
    Some(format!("{scheme}://{host}"))
}

fn handheld(r: &Request) -> bool {
    r.field("user-agent").is_some_and(|a| ["Mobile", "Android", "iPhone"].iter().any(|p| a.contains(p)))
}

/// Where a `Range` goes on from, when it asks for all that is left: what a browser does with a
/// download cut off. (Any other range gets the whole, as is allowed.)
fn from(range: &str, size: usize) -> Option<usize> {
    let (at, end) = range.trim().strip_prefix("bytes=")?.split_once('-')?;
    let at = at.parse::<usize>().ok().filter(|at| *at > 0 && *at < size)?;
    (end.is_empty() || end.parse::<usize>().is_ok_and(|e| e + 1 >= size)).then_some(at)
}

/// Whether a page is asked for by a frame of this very site's: a browser says so itself, and no page can.
fn framed(r: &Request) -> bool {
    r.field("sec-fetch-dest") == Some("iframe") && r.field("sec-fetch-site") == Some("same-origin")
}

/// Whether a request was made by a page of this site: a browser says where a form comes from.
fn own_form(r: &Request) -> bool {
    r.field("origin").is_some_and(|o| origin(r).as_deref() == Some(o))
}

/// The most fields of a form: a page of messages, each with its tick, and what goes with them.
const MOST_FIELDS: usize = 200;

/// `application/x-www-form-urlencoded`.
pub fn form(body: &[u8]) -> Vec<(String, String)> {
    let plain = |t: &[u8]| -> String {
        let mut out = Vec::with_capacity(t.len());
        let mut i = 0;
        while let Some(b) = t.get(i) {
            let coded = t.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
            match (b, coded) {
                (b'%', Some(byte)) => {
                    out.push(byte);
                    i += 3;
                    continue;
                }
                (b'+', _) => out.push(b' '),
                _ => out.push(*b),
            }
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    };
    body.split(|b| *b == b'&')
        .take(MOST_FIELDS)
        .map(|pair| {
            let mut parts = pair.splitn(2, |b| *b == b'=');
            (plain(parts.next().unwrap_or_default()), plain(parts.next().unwrap_or_default()))
        })
        .collect()
}

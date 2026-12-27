// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The mailbox on a phone, under `/m/`: pages without a script, light on a slow connection, which
//! Android and iPhone put on the home screen as an app. They do what the API does, with the same
//! functions, for who has the cookie; what changes something is a form of this site's own
//! ([`crate::gateway`] looks at that before it comes here).

use mailcraft_mime::{Address, Attachment, Body, Message, WriteOptions};
use mailcraft_time::DateTime;
use serde_json::{Map, Value, json};

use crate::api::{ACCOUNT, Done, Fault, Work};
use crate::ask::Assistant;
use crate::gateway::{Request, Response, form};
use crate::hints::At;
use crate::imap::{Trouble, folder_id};
use crate::pages::escape;
use crate::phone_pages::{STYLE, body, cmd, encode, icon, page, picture, plain};
use crate::sessions::{Session, lock};
use crate::signatures::{Signature, Signatures, html_of};
use crate::{mail, send};

/// The most messages one touch changes.
const MOST_PICKED: usize = 100;
/// The messages of one page of a list, and the most files one message is sent with.
const A_PAGE: usize = 25;
const MOST_FILES: usize = 20;
/// The most of what a reply quotes (characters).
const MOST_QUOTED: usize = 50_000;

const CSP: &str = "default-src 'none'; style-src 'self'; img-src 'self'; manifest-src 'self'; frame-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

/// What is given to anybody: the look, the name and the icons.
pub fn open_file(path: &str) -> Option<Response> {
    let kept = |kind: &str, body: &[u8]| Some(Response::new(200, kind, body).with("cache-control", "public, max-age=86400"));
    match path {
        "/m/style.css" => kept("text/css; charset=utf-8", STYLE.as_bytes()),
        "/m/icon-128.png" => kept("image/png", include_bytes!("../../../assets/app-icon/hicolor/128x128/apps/io.github.billsecond.mailcraft.png")),
        "/m/icon-256.png" => kept("image/png", include_bytes!("../../../assets/app-icon/hicolor/256x256/apps/io.github.billsecond.mailcraft.png")),
        "/m/icon-512.png" => kept("image/png", include_bytes!("../../../assets/app-icon/hicolor/512x512/apps/io.github.billsecond.mailcraft.png")),
        "/m/app.webmanifest" => {
            let icon = |n: u16| json!({"src": format!("/m/icon-{n}.png"), "sizes": format!("{n}x{n}"), "type": "image/png"});
            let about = json!({"id": "/m/", "name": "MailCraft", "short_name": "MailCraft", "start_url": "/m/", "scope": "/", "display": "standalone",
                "background_color": "#ffffff", "theme_color": "#f2f4f7", "icons": [icon(128), icon(256), icon(512)]});
            kept("application/manifest+json", about.to_string().as_bytes())
        }
        _ => None,
    }
}

/// Why a page couldn't be made.
pub enum No {
    NotFound,
    Server(Trouble),
}

impl From<Fault> for No {
    fn from(f: Fault) -> No {
        match f {
            Fault::Server(t) => No::Server(t),
            Fault::Method(_, why) => No::Server(Trouble::Said(why)),
        }
    }
}

impl From<Trouble> for No {
    fn from(t: Trouble) -> No {
        No::Server(t)
    }
}

pub type Made = Result<Response, No>;

/// What a page beside mail knows of the assistant ([`crate::ask_pages::near`]).
#[derive(Clone, Debug, Default)]
pub struct Near {
    /// This person agreed that mail goes to the provider.
    pub agreed: bool,
    /// They want each message they open looked at.
    pub auto: bool,
    /// The conversation is open beside the page, where there is room.
    pub panel: bool,
    /// This page is itself in that place.
    pub framed: bool,
    /// Why the last hint asked for didn't come.
    pub trouble: String,
}

pub struct Phone<'a> {
    pub w: Work<'a>,
    pub french: bool,
    /// Whether there is an assistant to ask.
    pub helped: bool,
    pub signatures: Option<&'a Signatures>,
    /// The light version, which a computer gets as well.
    pub light: bool,
    pub near: Near,
}

/// What this server offers beside the mail.
pub struct Has<'a> {
    pub assistant: Option<&'a Assistant>,
    pub voice: bool,
    pub signatures: Option<&'a Signatures>,
    /// The light version, which a computer gets as well.
    pub light: bool,
}

pub fn handle(r: &Request, s: &Session, smtp: u16, french: bool, has: &Has) -> Response {
    if let Some(open) = open_file(&r.path) {
        return open;
    }
    if let Some(rest) = r.path.strip_prefix("/m/signature") {
        return match has.signatures {
            Some(all) => crate::signature_page::handle(all, &s.email, r, rest, french),
            None => Response::to("/m/"),
        };
    }
    if let Some(rest) = r.path.strip_prefix("/m/ask") {
        return match has.assistant {
            Some(a) => crate::ask_pages::handle(a, r, rest, s, smtp, french, has),
            None => Response::to("/m/"),
        };
    }
    let near = has.assistant.map(|a| crate::ask_pages::near(a, r, s)).unwrap_or_default();
    if let Some(a) = has.assistant.filter(|_| r.method == "POST" && r.path == "/m/send")
        && let Some(page) = crate::hints::help(a, r, s, smtp, french, has, &near)
    {
        return page;
    }
    let mut desk = lock(&s.desk);
    let mut p =
        Phone { w: Work::new(&mut desk, s, smtp), french, helped: has.assistant.is_some(), signatures: has.signatures, light: has.light, near };
    let sorry = |status, fr: &'static str, en: &'static str| {
        let text = if french { fr } else { en };
        let main = format!(
            "<p class=\"said no\" role=\"alert\">{text}</p><p class=\"pad\"><a href=\"/m/\">{}</a></p>",
            if french { "Réessayer" } else { "Try again" }
        );
        shown(status, page(french, "MailCraft", "<h1>MailCraft</h1>", &main))
    };
    match p.answer(r) {
        Ok(a) => a,
        Err(No::NotFound) => sorry(404, "Ce message ou ce dossier n'est plus là.", "This message or folder is no longer there."),
        Err(No::Server(Trouble::Refused)) => Response::text(401, ""),
        Err(No::Server(Trouble::Down)) => sorry(503, "Le serveur de messagerie ne répond pas.", "The mail server doesn't answer."),
        Err(No::Server(Trouble::Said(_))) => sorry(500, "Le serveur de messagerie a refusé cette demande.", "The mail server refused this request."),
    }
}

pub fn shown(status: u16, html: String) -> Response {
    Response::new(status, "text/html; charset=utf-8", html).with("content-security-policy", CSP).with("x-frame-options", "DENY")
}

pub fn args(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(mut m) => {
            m.insert("accountId".into(), json!(ACCOUNT));
            m
        }
        _ => Map::new(),
    }
}

/// One folder, as the pages name it.
#[derive(Clone)]
pub struct Place {
    pub id: String,
    pub name: String,
    pub role: String,
    pub under: bool,
    pub unread: u64,
}

/// One line of a list.
pub struct Row {
    pub id: String,
    pub about: Message,
    pub preview: String,
    pub at: i64,
    pub seen: bool,
    pub flagged: bool,
    pub files: bool,
}

/// A header as [`mail::email_get`] gives it, read.
fn head(v: &Value) -> Message {
    let lines: String = v["headers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|h| format!("{}:{}\r\n", h["name"].as_str().unwrap_or_default(), h["value"].as_str().unwrap_or_default()))
        .filter(|l| !l.to_ascii_lowercase().starts_with("content-"))
        .collect();
    mailcraft_mime::parse(format!("{lines}\r\n").as_bytes())
}

pub fn name(a: &Address) -> &str {
    if a.name.is_empty() { &a.email } else { &a.name }
}

/// What a message shows, as text: what stands beside its HTML may say something else.
pub fn words(m: &Message) -> String {
    match &m.body.html {
        Some(html) => mailcraft_html::blocks_to_text(&mailcraft_html::parse(html)),
        None => m.body.text.clone(),
    }
}

/// The change of [`mail::email_set`] that `what` stands for; `to` is where the message goes.
pub fn patch(what: &str, to: Option<&str>) -> Option<Value> {
    Some(match (what, to) {
        ("flag", _) => json!({"keywords/$flagged": true}),
        ("unflag", _) => json!({"keywords/$flagged": null}),
        ("read", _) => json!({"keywords/$seen": true}),
        ("unread", _) => json!({"keywords/$seen": null}),
        ("archive" | "trash" | "move", Some(to)) => json!({"mailboxIds": {to: true}}),
        _ => return None,
    })
}

/// The line that says who wrote what is quoted under it, in a draft of ours.
pub fn quote_line(text: &str) -> Option<&str> {
    let says_who = |l: &str| l.trim_end().ends_with(':') && (l.contains(" a écrit") || l.contains(" wrote"));
    text.lines().zip(text.lines().skip(1)).find(|(l, next)| says_who(l) && next.starts_with('>')).map(|(l, _)| l)
}

/// The addresses somebody typed: `Rado <rado@example.org>, vola@example.org`.
pub fn addresses(typed: &str) -> Vec<Address> {
    let line: String = typed
        .chars()
        .map(|c| {
            if c == ';' {
                ','
            } else if c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    mailcraft_mime::parse(format!("To: {line}\r\n\r\n").as_bytes()).to
}

/// One part of a form with files (RFC 7578).
pub struct Part {
    pub name: String,
    pub file: Option<String>,
    pub data: Vec<u8>,
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    hay.get(from..)?.windows(needle.len().max(1)).position(|w| w == needle).map(|at| at + from)
}

/// The parts of a `multipart/form-data` body; `None` when it isn't one.
pub fn parts(kind: &str, body: &[u8]) -> Option<Vec<Part>> {
    let boundary = kind.split(';').skip(1).find_map(|p| p.trim().strip_prefix("boundary="))?.trim_matches('"');
    if !kind.trim_start().to_ascii_lowercase().starts_with("multipart/form-data") || boundary.is_empty() || boundary.len() > 200 {
        return None;
    }
    let line = format!("--{boundary}");
    let end = format!("\r\n--{boundary}");
    let mut at = find(body, line.as_bytes(), 0)? + line.len();
    let mut out = Vec::new();
    while out.len() < 40 && body.get(at..at + 2) == Some(b"\r\n") {
        let start = at + 2;
        let split = find(body, b"\r\n\r\n", at)?;
        let data = split + 4;
        let stop = find(body, end.as_bytes(), split + 2)?;
        let about = String::from_utf8_lossy(body.get(start..split).unwrap_or_default()).into_owned();
        let place = about.lines().find(|l| l.to_ascii_lowercase().starts_with("content-disposition:")).unwrap_or_default();
        let value = |key: &str| {
            let rest = place.split_once(&format!("; {key}=\""))?.1;
            // (A browser writes `"` in a name as `%22`.)
            Some(rest.split('"').next()?.replace("%22", "\""))
        };
        out.push(Part { name: value("name")?, file: value("filename"), data: body.get(data..stop).unwrap_or_default().to_vec() });
        at = stop + end.len();
    }
    Some(out)
}

/// The end of a file's path, with nothing in it that a header or a folder would mind.
fn file_name(t: &str) -> String {
    let last = t.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last.chars().filter(|c| !c.is_control()).take(150).collect();
    if clean.trim_matches(['.', ' ']).is_empty() { "file".into() } else { clean }
}

impl Phone<'_> {
    pub fn say(&self, fr: &'static str, en: &'static str) -> &'static str {
        if self.french { fr } else { en }
    }

    fn answer(&mut self, r: &Request) -> Made {
        let query = form(r.query.as_bytes());
        let asked = |key: &str| query.iter().find(|(k, _)| k == key).map(|(_, v)| v.trim()).unwrap_or_default().to_string();
        let path: Vec<&str> = r.path.trim_start_matches('/').split('/').skip(1).filter(|p| !p.is_empty()).collect();
        match (r.method.as_str(), path.as_slice()) {
            ("GET", []) => self.list(&folder_id("INBOX"), &asked),
            ("GET", ["f", id]) => self.list(id, &asked),
            ("POST", ["f", id, "do"]) => self.act_on_many(id, &form(&r.body)),
            ("GET", ["folders"]) => self.folders_page(),
            ("GET", ["new"]) => {
                let to = Message { to: addresses(&asked("to")), ..Message::default() };
                Ok(self.writing("", "", &to, &[], None))
            }
            ("GET", ["e", id]) => self.message(id),
            ("GET", ["e", id, "file", n]) => self.file(id, n),
            ("GET", ["e", id, "edit"]) => self.go_on(id),
            ("GET", ["e", id, how @ ("reply" | "all" | "forward")]) => self.answering(id, how),
            ("POST", ["e", id, "do"]) => self.act(id, &form(&r.body)),
            ("POST", ["send"]) => self.send(r),
            _ => Err(No::NotFound),
        }
    }

    pub fn places(&mut self) -> Result<Vec<Place>, No> {
        let all = mail::mailbox_get(&mut self.w, &args(json!({"ids": null})))?;
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let mut out: Vec<Place> = all["list"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|f| {
                let role = text(&f["role"]);
                let known = match role.as_str() {
                    "inbox" => Some(self.say("Boîte de réception", "Inbox")),
                    "sent" => Some(self.say("Envoyés", "Sent")),
                    "drafts" => Some(self.say("Brouillons", "Drafts")),
                    "trash" => Some(self.say("Corbeille", "Deleted")),
                    "junk" => Some(self.say("Indésirables", "Junk")),
                    "archive" => Some(self.say("Archives", "Archive")),
                    _ => None,
                };
                let name = known.map_or_else(|| text(&f["name"]), str::to_string);
                Place { id: text(&f["id"]), name, role, under: f["parentId"].is_string(), unread: f["unreadEmails"].as_u64().unwrap_or(0) }
            })
            .collect();
        let rank = |p: &Place| ["inbox", "drafts", "sent", "archive", "junk", "trash"].iter().position(|r| *r == p.role).unwrap_or(9);
        out.sort_by_key(rank);
        Ok(out)
    }

    /// The id of the mailbox with this role.
    pub fn role(&mut self, role: &str) -> Result<Option<String>, No> {
        if self.w.desk.folders.is_empty() {
            self.places()?;
        }
        Ok(self.w.desk.folders.iter().find(|f| f.role == Some(role)).map(|f| f.id.clone()))
    }

    pub fn when(&self, at: i64, whole: bool) -> String {
        let local = |t: i64| DateTime::from_timestamp(t, mailcraft_time::local_offset_minutes(t));
        let (t, now) = (local(at), local(mailcraft_time::now()));
        let time = format!("{:02}:{:02}", t.hour, t.minute);
        let day = if self.french { format!("{:02}/{:02}/{}", t.date.day, t.date.month, t.date.year) } else { t.date.iso() };
        match (whole, t.date == now.date) {
            (true, _) => format!("{day} {time}"),
            (false, true) => time,
            (false, false) if t.date.year == now.date.year && self.french => format!("{:02}/{:02}", t.date.day, t.date.month),
            _ => day,
        }
    }

    fn list(&mut self, id: &str, asked: &dyn Fn(&str) -> String) -> Made {
        let places = self.places()?;
        let Some(here) = places.iter().find(|p| p.id == id).cloned() else { return Err(No::NotFound) };
        let words: String = asked("q").chars().filter(|c| !c.is_control()).take(100).collect();
        let n: usize = asked("p").parse().unwrap_or(0).min(1_000_000);
        let mut filter = json!({"inMailbox": id});
        if !words.is_empty() {
            filter["text"] = json!(words);
        }
        let unread = asked("u") == "1";
        if unread {
            filter["notKeyword"] = json!("$seen");
        }
        let pick = asked("pick");
        let sort = json!([{"property": "receivedAt", "isAscending": false}]);
        let found = mail::email_query(
            &mut self.w,
            &args(json!({"filter": filter, "sort": sort, "position": n * A_PAGE, "limit": A_PAGE, "calculateTotal": true})),
        )?;
        let total = found["total"].as_u64().and_then(|t| usize::try_from(t).ok()).unwrap_or(0);
        let rows = self.rows(&found["ids"])?;
        let outgoing = matches!(here.role.as_str(), "sent" | "drafts");

        let mut main = self.side(&places, id);
        let (ok, many) = (asked("ok"), asked("n").parse::<u32>().ok());
        if let Some(n) = many {
            main.push_str(&format!("<p class=\"said\" role=\"status\">{}</p>", self.done_to(&ok, n)));
        }
        let said = match ok.as_str() {
            _ if many.is_some() => "",
            "draft" => self.say("Brouillon enregistré.", "Draft saved."),
            "sent" => self.say("Message envoyé.", "Message sent."),
            "archive" => self.say("Message archivé.", "Message archived."),
            "trash" => self.say("Message mis à la corbeille.", "Message deleted."),
            "gone" => self.say("Message supprimé définitivement.", "Message deleted for good."),
            "move" => self.say("Message déplacé.", "Message moved."),
            _ => "",
        };
        if !said.is_empty() {
            main.push_str(&format!("<p class=\"said\" role=\"status\">{said}</p>"));
        }
        let to = |page: usize, unread: bool, more: &str| {
            let q = if words.is_empty() { String::new() } else { format!("&q={}", encode(&words)) };
            escape(&format!("/m/f/{id}?p={page}{q}{}{}{more}", if unread { "&u=1" } else { "" }, if self.near.panel { "&ai=1" } else { "" }))
        };
        let picking = !pick.is_empty() && !rows.is_empty();
        if picking {
            main.push_str(&format!(
                "<form method=\"post\" action=\"/m/f/{id}/do\"><input type=\"hidden\" name=\"p\" value=\"{n}\"><input type=\"hidden\" name=\"q\" value=\"{}\"><input type=\"hidden\" name=\"u\" value=\"{}\">",
                escape(&words),
                u8::from(unread)
            ));
            main.push_str(&self.what_to_do(&here, &places));
        } else {
            main.push_str(&format!("<nav class=\"ribbon\"><a href=\"/m/new\">{}</a>", cmd("new", self.say("Nouveau message", "New message"))));
            if self.helped {
                main.push_str(&self.assistant_links("/m/ask?about=", &to(n, unread, ""), &to(n, unread, "&ai=1")));
            }
            if !rows.is_empty() {
                main.push_str(&format!("<a href=\"{}\">{}</a>", to(n, unread, "&pick=1"), cmd("select", self.say("Sélectionner", "Select"))));
            }
            main.push_str("</nav>");
        }
        if !words.is_empty() || asked("find") == "1" {
            main.push_str(&format!(
                "<form class=\"find\" action=\"/m/f/{id}\"><input type=\"search\" name=\"q\" value=\"{}\" aria-label=\"{find}\" placeholder=\"{find}\"{}><button class=\"go\">{}</button></form>",
                escape(&words),
                if words.is_empty() { " autofocus" } else { "" },
                self.say("Chercher", "Search"),
                find = self.say("Chercher dans ce dossier", "Search this folder"),
            ));
        }
        // A question about the mail, where the mail is.
        if self.helped && !picking && !self.near.panel && here.role == "inbox" && words.is_empty() && n == 0 {
            let ask = self.say("Demandez à l'assistant : « qui attend une réponse ? »", "Ask the assistant: \"who is waiting for an answer?\"");
            let quick = |q: &str| format!("<button name=\"said\" value=\"{q}\" formnovalidate>{q}</button>");
            main.push_str(&format!(
                "<form class=\"askin\" method=\"post\" action=\"/m/ask\">{}<input name=\"said\" required maxlength=\"1000\" autocomplete=\"off\" aria-label=\"{}\" placeholder=\"{}\"><button class=\"go\">{}</button></form><form class=\"askin more\" method=\"post\" action=\"/m/ask\">{}{}{}</form>",
                icon("assistant"),
                escape(ask),
                escape(ask),
                self.say("Demander", "Ask"),
                quick(self.say("Résume mes mails non lus", "Sum up my unread mail")),
                quick(self.say("Qu&#39;est-ce qui est urgent ?", "What is urgent?")),
                quick(self.say("Qui attend une réponse de moi ?", "Who is waiting for my answer?")),
            ));
        }
        main.push_str("<section class=\"sheet\">");
        let tab = |to: String, on: bool, text: &str| format!("<a href=\"{to}\"{}>{text}</a>", if on { " aria-current=\"true\"" } else { "" });
        if picking {
            main.push_str(&format!(
                "<nav class=\"tabs\">{}{}</nav>",
                tab(to(n, unread, "&pick=all"), false, self.say("Tout cocher", "Select all")),
                tab(to(n, unread, ""), false, self.say("Annuler", "Cancel"))
            ));
        } else if !outgoing {
            main.push_str(&format!(
                "<nav class=\"tabs\">{}{}</nav>",
                tab(to(0, false, ""), !unread, self.say("Tout", "All")),
                tab(to(0, true, ""), unread, self.say("Non lu", "Unread"))
            ));
        }
        main.push_str("<ul>");
        for row in &rows {
            let who = if outgoing { row.about.to.iter().map(name).collect::<Vec<_>>().join(", ") } else { name(&row.about.from).to_string() };
            let (class, tag) = if row.seen { ("", "span") } else { (" class=\"new\"", "b") };
            let subject = if row.about.subject.trim().is_empty() { self.say("(sans objet)", "(no subject)") } else { &row.about.subject };
            let (open, close) = if picking {
                let on = if pick == "all" { " checked" } else { "" };
                (format!("<label class=\"pick\"><input type=\"checkbox\" name=\"id\" value=\"{}\"{on}><div>", row.id), "</div></label>")
            } else {
                (format!("<a href=\"/m/e/{}{}\">", row.id, self.keep()), "</a>")
            };
            main.push_str(&format!(
                "<li{class}>{open}<div class=\"top\"><{tag}>{}</{tag}>{}{}</div><div class=\"line\"><div class=\"s\">{}</div><time>{}</time></div><div class=\"p\">{}</div>{close}</li>",
                escape(&who),
                if row.flagged { icon("flag").replace("\"i\"", "\"i s\"") } else { String::new() },
                if row.files { icon("attach").replace("\"i\"", "\"i s\"") } else { String::new() },
                escape(subject),
                self.when(row.at, false),
                escape(&row.preview.chars().take(120).collect::<String>()),
            ));
        }
        main.push_str("</ul>");
        if picking {
            main.push_str("</section></form>");
            let title = self.say("Sélectionner", "Select");
            let bar =
                format!("<a href=\"{}\" aria-label=\"{}\">{}</a><h1>{title}</h1>", to(n, unread, ""), self.say("Annuler", "Cancel"), icon("close"));
            return Ok(shown(200, page(self.french, title, &bar, &main)));
        }
        if rows.is_empty() {
            main.push_str(&format!(
                "<p class=\"none\">{}</p>",
                if unread && words.is_empty() {
                    self.say("Tout est lu.", "Everything is read.")
                } else if words.is_empty() {
                    self.say("Aucun message ici.", "No messages here.")
                } else {
                    self.say("Rien trouvé.", "Nothing found.")
                }
            ));
        }
        let back =
            if n > 0 { format!("<a href=\"{}\">{}</a>", to(n - 1, unread, ""), self.say("Plus récents", "Newer")) } else { "<span></span>".into() };
        let on = if (n + 1) * A_PAGE < total {
            format!("<a href=\"{}\">{}</a>", to(n + 1, unread, ""), self.say("Plus anciens", "Older"))
        } else {
            String::new()
        };
        main.push_str(&format!("</section><nav class=\"pages\">{back}{on}</nav>"));
        main.push_str(&self.panel(""));
        let count = if here.unread > 0 { format!(" ({})", here.unread) } else { String::new() };
        let bar = format!(
            "<a class=\"menu\" href=\"/m/folders\" aria-label=\"{}\">{}</a><h1>{}{count}</h1><a href=\"/m/f/{id}?find=1\" aria-label=\"{}\">{}</a><a href=\"/m/f/{id}\" aria-label=\"{}\">{}</a>",
            self.say("Dossiers", "Folders"),
            icon("menu"),
            escape(&here.name),
            self.say("Chercher", "Search"),
            icon("search"),
            self.say("Actualiser", "Refresh"),
            icon("sync"),
        );
        Ok(shown(200, page(self.french, &format!("{}{count}", here.name), &bar, &main)))
    }

    /// What keeps the panel of the assistant open on the next page.
    fn keep(&self) -> &'static str {
        if self.near.panel { "?ai=1" } else { "" }
    }

    /// The assistant in the ribbon: a page of its own where there is little room, and beside the
    /// mail, opened and closed, where there is more.
    fn assistant_links(&self, page: &str, without: &str, with: &str) -> String {
        let words = cmd("assistant", "Assistant");
        let (to, on) = if self.near.panel { (without, " aria-current=\"true\"") } else { (with, "") };
        format!("<a class=\"small\" href=\"{page}\">{words}</a><a class=\"large\" href=\"{to}\"{on}>{words}</a>")
    }

    /// The conversation beside the page, about message `id` when there is one.
    fn panel(&self, id: &str) -> String {
        if !self.near.panel || !self.helped {
            return String::new();
        }
        format!("<iframe class=\"panel\" title=\"Assistant\" loading=\"lazy\" allow=\"microphone\" src=\"/m/ask?about={id}\"></iframe>")
    }

    /// What was done to `n` messages at once.
    fn done_to(&self, what: &str, n: u32) -> String {
        let one = n == 1;
        let text = match what {
            _ if n == 0 => {
                return self.say("Rien n'a changé : ces messages ne sont plus là.", "Nothing has changed: these messages are gone.").into();
            }
            "archive" if one => self.say("message archivé", "message archived"),
            "archive" => self.say("messages archivés", "messages archived"),
            "trash" if one => self.say("message mis à la corbeille", "message deleted"),
            "trash" => self.say("messages mis à la corbeille", "messages deleted"),
            "gone" if one => self.say("message supprimé définitivement", "message deleted for good"),
            "gone" => self.say("messages supprimés définitivement", "messages deleted for good"),
            "move" if one => self.say("message déplacé", "message moved"),
            "move" => self.say("messages déplacés", "messages moved"),
            _ if one => self.say("message modifié", "message changed"),
            _ => self.say("messages modifiés", "messages changed"),
        };
        format!("{n} {text}.")
    }

    /// The ribbon over a list with ticks, in its form.
    fn what_to_do(&self, here: &Place, places: &[Place]) -> String {
        let button = |what: &str, text: &str| format!("<button name=\"what\" value=\"{what}\">{}</button>", cmd(what, text));
        let mut out = String::from("<div class=\"ribbon fix\">");
        if here.role != "archive" && places.iter().any(|p| p.role == "archive") {
            out.push_str(&button("archive", self.say("Archiver", "Archive")));
        }
        out.push_str(&button("trash", self.say("Supprimer", "Delete")));
        out.push_str("<hr>");
        out.push_str(&button("read", self.say("Lu", "Read")));
        out.push_str(&button("unread", self.say("Non lu", "Unread")));
        out.push_str(&button("flag", self.say("Suivre", "Flag")));
        out.push_str("<hr>");
        out.push_str(&self.move_to(&here.id, places, false));
        out.push_str("</div>");
        out
    }

    /// Where to move to, and the button that does.
    fn move_to(&self, from: &str, places: &[Place], needed: bool) -> String {
        let to = self.say("Déplacer vers", "Move to");
        let mut out = format!(
            "<div class=\"move\"><select name=\"to\" aria-label=\"{to}\"{}><option value=\"\">{to}…</option>",
            if needed { " required" } else { "" }
        );
        for f in places.iter().filter(|f| f.id != from && f.role != "drafts") {
            out.push_str(&format!("<option value=\"{}\">{}</option>", f.id, escape(&f.name)));
        }
        out.push_str(&format!("</select><button name=\"what\" value=\"move\">{}</button></div>", cmd("move", self.say("Déplacer", "Move"))));
        out
    }

    /// Do one thing to the messages ticked in the folder `id`.
    fn act_on_many(&mut self, id: &str, form: &[(String, String)]) -> Made {
        let field = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or_default();
        let places = self.places()?;
        if !places.iter().any(|p| p.id == id) {
            return Err(No::NotFound);
        }
        // (Those of this very folder, and nothing else a form may name.)
        let mut ids: Vec<&str> = form.iter().filter(|(n, _)| n == "id").map(|(_, v)| v.as_str()).collect();
        ids.retain(|m| crate::imap::place(m).is_some_and(|(folder, _, _)| folder == id));
        ids.truncate(MOST_PICKED);
        let n = field("p").parse::<usize>().unwrap_or(0).min(1_000_000);
        let words: String = field("q").chars().filter(|c| !c.is_control()).take(100).collect();
        let list = format!(
            "/m/f/{id}?p={n}{}{}",
            if words.is_empty() { String::new() } else { format!("&q={}", encode(&words)) },
            if field("u") == "1" { "&u=1" } else { "" }
        );
        let what = field("what");
        let of = |role: &str| places.iter().find(|p| p.role == role).map(|p| p.id.clone());
        let to = match what {
            "archive" | "trash" => of(what),
            "move" => places.iter().find(|p| p.id == field("to")).map(|p| p.id.clone()),
            _ => None,
        };
        // Nothing ticked, or no folder chosen: the list again, to choose.
        if ids.is_empty() || (what == "move" && to.is_none()) {
            return Ok(Response::to(&format!("{list}&pick=1")));
        }
        // From Deleted, or where there is none, it is for good: that is asked first.
        let for_good = of("trash").is_none_or(|t| t == id);
        if what == "trash" && for_good {
            return Ok(self.sure(id, &ids, &list, form));
        }
        let count = if what == "gone" && for_good {
            let r = mail::email_set(&mut self.w, &args(json!({"destroy": ids})))?;
            r["destroyed"].as_array().map_or(0, Vec::len)
        } else {
            let patch = patch(what, to.as_deref()).ok_or(No::NotFound)?;
            let update: Map<String, Value> = ids.iter().map(|m| (m.to_string(), patch.clone())).collect();
            let r = mail::email_set(&mut self.w, &args(json!({"update": update})))?;
            let done = r["updated"].as_object().map_or(0, Map::len);
            // (Refused by the server, and not gone: that is said as what it is.)
            if done == 0 && r["notUpdated"].as_object().is_some_and(|n| n.values().any(|e| e["type"] != "notFound")) {
                return Err(No::Server(Trouble::Said(String::new())));
            }
            done
        };
        Ok(Response::to(&format!("{list}&ok={what}&n={count}")))
    }

    /// Ask before messages go for good.
    fn sure(&self, id: &str, ids: &[&str], list: &str, form: &[(String, String)]) -> Response {
        let n = ids.len();
        let title = self.say("Supprimer définitivement", "Delete for good");
        let question = match (self.french, n) {
            (true, 1) => "Supprimer ce message définitivement ? Il ne pourra pas être récupéré.".to_string(),
            (true, _) => format!("Supprimer ces {n} messages définitivement ? Ils ne pourront pas être récupérés."),
            (false, 1) => "Delete this message for good? It can't be brought back.".to_string(),
            (false, _) => format!("Delete these {n} messages for good? They can't be brought back."),
        };
        let hidden = |name: &str, value: &str| format!("<input type=\"hidden\" name=\"{name}\" value=\"{}\">", escape(value));
        let kept = form.iter().filter(|(k, _)| matches!(k.as_str(), "p" | "q" | "u")).map(|(k, v)| hidden(k, v));
        let fields: String = kept.chain(ids.iter().map(|m| hidden("id", m))).collect();
        let main = format!(
            "<section class=\"sheet\"><p class=\"pad\">{question}</p><form class=\"act\" method=\"post\" action=\"/m/f/{id}/do\">{fields}<button class=\"no\" name=\"what\" value=\"gone\">{title}</button><a href=\"{}\">{}</a></form></section>",
            escape(list),
            self.say("Annuler", "Cancel")
        );
        let bar = format!("<a href=\"{}\" aria-label=\"{}\">{}</a><h1>{title}</h1>", escape(list), self.say("Retour", "Back"), icon("back"));
        shown(200, page(self.french, title, &bar, &main))
    }

    pub fn rows(&mut self, ids: &Value) -> Result<Vec<Row>, No> {
        let wanted = ["id", "keywords", "receivedAt", "hasAttachment", "preview", "headers"];
        let got = mail::email_get(&mut self.w, &args(json!({"ids": ids, "properties": wanted})))?;
        let at = |t: &str| {
            let (day, time) = t.trim_end_matches('Z').split_once('T')?;
            let (hour, minute, second) = mailcraft_time::parse_time(time)?;
            Some(DateTime::new(mailcraft_time::Date::parse_iso(day)?, hour, minute, second)?.to_timestamp(0))
        };
        let rows = got["list"].as_array().into_iter().flatten().map(|v| Row {
            id: v["id"].as_str().unwrap_or_default().to_string(),
            about: head(v),
            preview: v["preview"].as_str().unwrap_or_default().to_string(),
            at: v["receivedAt"].as_str().and_then(at).unwrap_or(0),
            seen: v["keywords"]["$seen"] == true,
            flagged: v["keywords"]["$flagged"] == true,
            files: v["hasAttachment"] == true,
        });
        Ok(rows.collect())
    }

    /// The folders beside what is read, where there is room: a computer's screen, in the light
    /// version. (A phone has them on a page of their own.)
    fn side(&self, places: &[Place], here: &str) -> String {
        if !self.light {
            return String::new();
        }
        let label = self.say("Dossiers", "Folders");
        let mut out = format!("<nav class=\"side\" aria-label=\"{label}\">");
        for f in places {
            let on = if f.id == here { " aria-current=\"true\"" } else { "" };
            let count = if f.unread > 0 { format!("<b class=\"n\">{}</b>", f.unread) } else { String::new() };
            let under = if f.under { " class=\"under\"" } else { "" };
            out.push_str(&format!("<a{under} href=\"/m/f/{}{}\"{on}><span>{}</span>{count}</a>", f.id, self.keep(), escape(&f.name)));
        }
        if self.signatures.is_some() {
            out.push_str("<hr><a href=\"/m/signature\"><span>Signature</span></a>");
        }
        out.push_str(&format!("<hr><a href=\"/sign-out\"><span>{}</span></a></nav>", self.say("Se déconnecter", "Sign out")));
        out
    }

    fn folders_page(&mut self) -> Made {
        let mut main = String::from("<section class=\"sheet\"><ul>");
        for f in self.places()? {
            let count = if f.unread > 0 { format!("<b class=\"n\">{}</b>", f.unread) } else { String::new() };
            let indent = if f.under { "&emsp;" } else { "" };
            main.push_str(&format!(
                "<li><a href=\"/m/f/{}\"><div class=\"top\"><span>{indent}{}</span>{count}</div></a></li>",
                f.id,
                escape(&f.name)
            ));
        }
        main.push_str(&format!(
            "</ul></section><p class=\"pad\">{}</p>{}{}<p class=\"pad\"><a href=\"/sign-out\">{}</a></p>",
            escape(&self.w.session.email),
            if self.signatures.is_some() { "<p class=\"pad\"><a href=\"/m/signature\">Signature</a></p>" } else { "" },
            if self.light {
                String::new()
            } else {
                format!("<p class=\"pad\"><a href=\"/?full\">{}</a></p>", self.say("Version ordinateur", "Desktop version"))
            },
            self.say("Se déconnecter", "Sign out"),
        ));
        let title = self.say("Dossiers", "Folders");
        Ok(shown(
            200,
            page(
                self.french,
                title,
                &format!("<a href=\"/m/\" aria-label=\"{}\">{}</a><h1>{title}</h1>", self.say("Retour", "Back"), icon("back")),
                &main,
            ),
        ))
    }

    /// The whole of a message; its name only when it is one.
    pub fn whole(&mut self, id: &str) -> Result<(Message, String), No> {
        let folder = crate::imap::place(id).ok_or(No::NotFound)?.0;
        let bytes = mail::blob(self.w.desk, self.w.session, id)?.ok_or(No::NotFound)?;
        Ok((mailcraft_mime::parse(&bytes), folder))
    }

    pub fn set(&mut self, id: &str, patch: Value) -> Done {
        mail::email_set(&mut self.w, &args(json!({"update": {id: patch}})))
    }

    fn message(&mut self, id: &str) -> Made {
        let (m, folder) = self.whole(id)?;
        let row = self.rows(&json!([id]))?.pop().ok_or(No::NotFound)?;
        if !row.seen {
            // (A folder that can only be read is read all the same.)
            let _ = self.set(id, json!({"keywords/$seen": true}));
        }
        let places = self.places()?;
        let subject = if m.subject.trim().is_empty() { self.say("(sans objet)", "(no subject)").to_string() } else { m.subject.clone() };
        let full = |a: &Address| if a.name.is_empty() { a.email.clone() } else { format!("{} <{}>", a.name, a.email) };
        let everyone = |l: &[Address]| escape(&l.iter().take(100).map(full).collect::<Vec<_>>().join(", "));
        let mut main = self.side(&places, &folder);
        let role = places.iter().find(|p| p.id == folder).map(|p| p.role.clone()).unwrap_or_default();
        let several = m.to.len() + m.cc.len() > 1;
        let link = |path: &str, icon: &str, text: &str| format!("<a href=\"/m/e/{id}/{path}\">{}</a>", cmd(icon, text));
        main.push_str("<div class=\"ribbon\">");
        if role == "drafts" {
            main.push_str(&link("edit", "edit", self.say("Continuer", "Go on writing")));
        } else {
            main.push_str(&link("reply", "reply", self.say("Répondre", "Reply")));
            if several {
                main.push_str(&link("all", "replyAll", self.say("À tous", "Reply all")));
            }
        }
        main.push_str(&link("forward", "forward", self.say("Transférer", "Forward")));
        if self.helped {
            main.push_str(&self.assistant_links(&format!("/m/ask?about={id}"), &format!("/m/e/{id}"), &format!("/m/e/{id}?ai=1")));
        }
        main.push_str(&format!("<hr><form method=\"post\" action=\"/m/e/{id}/do\">"));
        let button = |what: &str, text: &str| format!("<button name=\"what\" value=\"{what}\">{}</button>", cmd(what, text));
        if role != "archive" && places.iter().any(|p| p.role == "archive") {
            main.push_str(&button("archive", self.say("Archiver", "Archive")));
        }
        main.push_str(&button(
            "trash",
            if role == "trash" { self.say("Supprimer définitivement", "Delete for good") } else { self.say("Supprimer", "Delete") },
        ));
        main.push_str(&if row.flagged { button("unflag", self.say("Ne plus suivre", "Unflag")) } else { button("flag", self.say("Suivre", "Flag")) });
        main.push_str(&button("unread", self.say("Non lu", "Unread")));
        // (A form of its own: a folder must be chosen for this one alone.)
        main.push_str(&format!(
            "</form><hr><form method=\"post\" action=\"/m/e/{id}/do\">{}</form></div><section class=\"sheet\">",
            self.move_to(&folder, &places, true)
        ));
        main.push_str(&format!(
            "<div class=\"who\"><h2>{}</h2><strong>{}</strong><div>{} {}</div>",
            escape(&subject),
            escape(&full(&m.from)),
            self.say("À :", "To:"),
            everyone(&m.to)
        ));
        if !m.cc.is_empty() {
            main.push_str(&format!("<div>Cc : {}</div>", everyone(&m.cc)));
        }
        if !m.bcc.is_empty() {
            main.push_str(&format!("<div>{} {}</div>", self.say("Cci :", "Bcc:"), everyone(&m.bcc)));
        }
        main.push_str(&format!("<div>{}</div></div>", self.when(row.at, true)));

        let files: Vec<(usize, &Attachment)> = m.attachments.iter().enumerate().filter(|(_, a)| !(a.inline && picture(a).is_some())).collect();
        if !files.is_empty() {
            main.push_str("<div class=\"files\">");
            for (n, a) in files {
                main.push_str(&format!(
                    "<a href=\"/m/e/{id}/file/{n}\">{}{} <span class=\"n\">{} Ko</span></a>",
                    icon("attach"),
                    escape(&file_name(&a.name)),
                    a.data.len().div_ceil(1024)
                ));
            }
            main.push_str("</div>");
        }
        // (Not of what the owner wrote, nor of what is thought to be junk.)
        let hinted = self.helped && !matches!(role.as_str(), "drafts" | "sent" | "junk");
        let hint = lock(&self.w.session.hints).of(id).cloned();
        let beside = |at: At| if hinted { crate::hints::beside(id, at, hint.as_ref(), &self.near, self.french) } else { String::new() };
        main.push_str(&beside(At::Top));
        let blocks = match &m.body.html {
            Some(html) => mailcraft_html::parse(html),
            None => plain(&m.body.text),
        };
        main.push_str(&format!(
            "<article class=\"text\">{}</article>{}</section>{}",
            body(id, &blocks, &m.attachments),
            beside(At::End),
            self.panel(id)
        ));
        let bar = format!(
            "<a href=\"/m/f/{folder}{}\" aria-label=\"{}\">{}</a><h1>{}</h1>",
            self.keep(),
            self.say("Retour", "Back"),
            icon("back"),
            escape(&subject)
        );
        Ok(shown(200, page(self.french, &subject, &bar, &main)))
    }

    fn file(&mut self, id: &str, n: &str) -> Made {
        let (m, _) = self.whole(id)?;
        let a = n.parse::<usize>().ok().and_then(|n| m.attachments.get(n)).ok_or(No::NotFound)?;
        let r = match picture(a).filter(|_| a.inline) {
            Some(kind) => Response::new(200, kind, a.data.as_slice()),
            // Anything else is kept as a file, never opened as a page of this site.
            None => {
                let named = format!("attachment; filename*=UTF-8''{}", encode(&file_name(&a.name)));
                Response::new(200, "application/octet-stream", a.data.as_slice()).with("content-disposition", named)
            }
        };
        Ok(r.with("content-security-policy", "default-src 'none'; sandbox"))
    }

    fn act(&mut self, id: &str, form: &[(String, String)]) -> Made {
        let field = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or_default();
        let folder = crate::imap::place(id).ok_or(No::NotFound)?.0;
        let what = field("what");
        let to = match what {
            "archive" => self.role("archive")?,
            "trash" => self.role("trash")?,
            "move" => Some(field("to").to_string()),
            _ => None,
        };
        let done = match (what, to) {
            ("flag", _) => self.set(id, json!({"keywords/$flagged": true}))?,
            ("unflag", _) => self.set(id, json!({"keywords/$flagged": null}))?,
            ("unread", _) => self.set(id, json!({"keywords/$seen": null}))?,
            // From Deleted, or where there is none: gone for good.
            ("trash", to) if to.is_none() || to.as_deref() == Some(folder.as_str()) => {
                let r = mail::email_set(&mut self.w, &args(json!({"destroy": [id]})))?;
                return if r["notDestroyed"].is_null() { Ok(Response::to(&format!("/m/f/{folder}?ok=gone"))) } else { Err(No::NotFound) };
            }
            ("archive" | "trash" | "move", Some(to)) => self.set(id, json!({"mailboxIds": {to: true}}))?,
            _ => return Err(No::NotFound),
        };
        if let Some(no) = done["notUpdated"].as_object().and_then(|n| n.values().next()) {
            return Err(if no["type"] == "notFound" { No::NotFound } else { No::Server(Trouble::Said(String::new())) });
        }
        Ok(Response::to(&match what {
            "flag" | "unflag" => format!("/m/e/{id}"),
            "unread" => format!("/m/f/{folder}"),
            what => format!("/m/f/{folder}?ok={what}"),
        }))
    }

    fn answering(&mut self, id: &str, how: &str) -> Made {
        let (m, files) = self.answer_to(id, how)?;
        Ok(self.writing(id, how, &m, &files, None))
    }

    /// How an answer to `id` begins (`how`: `reply`, `all`, `forward`), and the files it takes along.
    pub fn answer_to(&mut self, id: &str, how: &str) -> Result<(Message, Vec<String>), No> {
        let (m, _) = self.whole(id)?;
        let me = self.w.session.email.clone();
        let mine = |a: &Address| a.email.eq_ignore_ascii_case(&me);
        let mut out = Message::default();
        let bare = m.subject.trim();
        let begins = |p: &[&str]| p.iter().any(|p| bare.get(..p.len()).is_some_and(|s| s.eq_ignore_ascii_case(p)));
        if how == "forward" {
            out.subject = if begins(&["fwd:", "fw:", "tr:"]) { bare.to_string() } else { format!("{} {bare}", self.say("TR :", "Fwd:")) };
        } else {
            out.subject = if begins(&["re:", "re :"]) { bare.to_string() } else { format!("Re: {bare}") };
            // An answer to one's own message goes on to whom it was for.
            let back = if m.reply_to.is_empty() { vec![m.from.clone()] } else { m.reply_to.clone() };
            out.to = if mine(&m.from) { m.to.clone() } else { back };
            if how == "all" {
                let there: Vec<String> = out.to.iter().map(|a| a.email.to_lowercase()).collect();
                out.cc = m.to.iter().chain(&m.cc).filter(|a| !mine(a) && !there.contains(&a.email.to_lowercase())).cloned().collect();
            }
        }
        let when = self.when(m.date, true);
        let who = name(&m.from).to_string();
        let text: String = words(&m).chars().take(MOST_QUOTED).collect();
        let quoted: String = text.lines().map(|l| format!("> {l}\n")).collect();
        let first = if self.french { format!("Le {when}, {who} a écrit :") } else { format!("On {when}, {who} wrote:") };
        out.body.text = format!("\n\n{first}\n{quoted}");
        let files: Vec<String> = if how == "forward" { m.attachments.iter().map(|a| file_name(&a.name)).collect() } else { Vec::new() };
        Ok((out, files))
    }

    /// The page a message is written on; `no`: why it hasn't gone.
    pub fn writing(&self, about: &str, how: &str, m: &Message, files: &[String], no: Option<&str>) -> Response {
        let page = self.sheet(about, how, m, files, no.map(|no| (true, no)), true, None);
        Response { status: if no.is_some() { 422 } else { 200 }, ..page }
    }

    /// The same, with something said above it (`true`: that it went wrong), and with the signature
    /// ticked or not.
    #[allow(clippy::too_many_arguments)]
    pub fn sheet(
        &self,
        about: &str,
        how: &str,
        m: &Message,
        files: &[String],
        said: Option<(bool, &str)>,
        sign: bool,
        before: Option<&str>,
    ) -> Response {
        let list = |l: &[Address]| {
            escape(
                &l.iter()
                    .map(|a| if a.name.is_empty() { a.email.clone() } else { format!("\"{}\" <{}>", a.name.replace(['"', '\\'], ""), a.email) })
                    .collect::<Vec<_>>()
                    .join(", "),
            )
        };
        let mut main = match said {
            Some((true, no)) => format!("<p class=\"said no\" role=\"alert\">{}</p>", escape(no)),
            Some((false, note)) => format!("<p class=\"said\" role=\"status\">{}</p>", escape(note)),
            None => String::new(),
        };
        // (Where the words go is where the writing begins: with an answer, the text.)
        let (first, text) = if m.to.is_empty() { (" autofocus", "") } else { ("", " autofocus") };
        main.push_str(&format!(
            "<form method=\"post\" action=\"/m/send\" enctype=\"multipart/form-data\"><div class=\"ribbon fix\"><button class=\"go\">{}</button><button name=\"save\" value=\"1\" formnovalidate>{}</button></div><section class=\"sheet pad\"><input type=\"hidden\" name=\"about\" value=\"{}\"><input type=\"hidden\" name=\"how\" value=\"{}\">\
             <label>{}<input name=\"to\" value=\"{}\" autocapitalize=\"none\" autocomplete=\"email\" inputmode=\"email\" required{first}></label>\
             <label>Cc<input name=\"cc\" value=\"{}\" autocapitalize=\"none\" inputmode=\"email\"></label>\
             <label>{}<input name=\"bcc\" value=\"{}\" autocapitalize=\"none\" inputmode=\"email\"></label>\
             <label>{}<input name=\"subject\" value=\"{}\" maxlength=\"500\"></label>\
             <label>{}<textarea name=\"text\"{text}>\n{}</textarea></label>",
            cmd("send", self.say("Envoyer", "Send")),
            cmd("edit", self.say("Garder en brouillon", "Save as draft")),
            escape(about),
            escape(how),
            self.say("À", "To"),
            list(&m.to),
            list(&m.cc),
            self.say("Cci (copie cachée)", "Bcc"),
            list(&m.bcc),
            self.say("Objet", "Subject"),
            escape(&m.subject),
            self.say("Message", "Message"),
            escape(&m.body.text),
        ));
        if self.helped {
            main.push_str(&crate::hints::helper(&self.near, before, self.french));
        }
        if !files.is_empty() {
            main.push_str(&format!("<div class=\"files\"><a>{}{}</a></div>", icon("attach"), escape(&files.join(", "))));
        }
        if let Some(s) = self.signature() {
            // (Its first line says which it is.)
            let line = s.text().lines().find(|l| !l.trim().is_empty()).unwrap_or_default().chars().take(80).collect::<String>();
            main.push_str(&format!(
                "<label class=\"tick\"><input type=\"checkbox\" name=\"sign\" value=\"1\"{}><span>{} : {}</span></label>",
                if sign { " checked" } else { "" },
                self.say("Avec ma signature", "With my signature"),
                escape(line.trim())
            ));
        }
        main.push_str(&format!(
            "<label>{}<input type=\"file\" name=\"file\" multiple></label></section></form>",
            self.say("Pièces jointes", "Attachments"),
        ));
        let title = match how {
            "" => self.say("Nouveau message", "New message"),
            "forward" => self.say("Transférer", "Forward"),
            "edit" => self.say("Brouillon", "Draft"),
            _ => self.say("Répondre", "Reply"),
        };
        let back = if about.is_empty() { "/m/".to_string() } else { format!("/m/e/{}", escape(about)) };
        let bar = format!("<a href=\"{back}\" aria-label=\"{}\">{}</a><h1>{title}</h1>", self.say("Annuler", "Cancel"), icon("close"));
        shown(200, page(self.french, title, &bar, &main))
    }

    /// Whether `folder` is where drafts are.
    fn is_drafts(&mut self, folder: &str) -> Result<bool, No> {
        Ok(self.role("drafts")?.as_deref() == Some(folder))
    }

    /// Go on writing the draft `id`, whichever program began it.
    fn go_on(&mut self, id: &str) -> Made {
        let (mut m, folder) = self.whole(id)?;
        if !self.is_drafts(&folder)? {
            return Err(No::NotFound);
        }
        let files: Vec<String> = m.attachments.iter().map(|a| file_name(&a.name)).collect();
        let styled = m.body.html.is_some();
        m.body.text = words(&m);
        // (Written elsewhere with its look, it most likely has its signature too.)
        let note =
            self.say("Ce brouillon a une mise en forme. Ici, seul son texte est gardé.", "This draft has formatting. Only its text is kept here.");
        Ok(self.sheet(id, "edit", &m, &files, styled.then_some((false, note)), !styled, None))
    }

    fn signature(&self) -> Option<Signature> {
        self.signatures?.of(&self.w.session.email)
    }

    /// Put `s` in `m`, under what was written and above what is quoted, and write the message as
    /// HTML too: a signature is seldom words alone.
    fn sign(&mut self, m: &mut Message, s: &Signature, about: &str, how: &str, mark: u64) {
        let quote = if about.is_empty() || how == "edit" { None } else { self.answer_to(about, how).ok() };
        let begun = if how == "edit" { quote_line(&m.body.text).map(str::to_string) } else { None };
        let quote = quote.map(|(q, _)| q.body.text.trim_start().lines().next().unwrap_or_default().to_string()).filter(|l| !l.is_empty()).or(begun);
        let text = std::mem::take(&mut m.body.text);
        let at = quote.and_then(|line| {
            text.match_indices(&line).map(|(at, _)| at).find(|at| text.get(..*at).is_some_and(|b| b.is_empty() || b.ends_with('\n')))
        });
        let (mine, quoted) = at.and_then(|at| text.split_at_checked(at)).unwrap_or((&text, ""));
        let domain = m.from.email.rsplit('@').next().unwrap_or_default().to_string();
        let (html, pictures) = s.parts(&domain, mark);
        let (mine, words) = (mine.trim_end(), s.text());
        let gap = if quoted.is_empty() { "" } else { "\n\n" };
        m.body.html = Some(format!("{}<br>{html}{}{}", html_of(mine), if quoted.is_empty() { "" } else { "<br>" }, html_of(quoted)));
        m.body.text = format!("{mine}\n\n{words}{gap}{quoted}");
        m.attachments.extend(pictures);
    }

    fn send(&mut self, r: &Request) -> Made {
        let parts = parts(r.field("content-type").unwrap_or_default(), &r.body).ok_or(No::NotFound)?;
        let field = |k: &str| {
            parts.iter().find(|p| p.name == k && p.file.is_none()).map(|p| String::from_utf8_lossy(&p.data).into_owned()).unwrap_or_default()
        };
        let (about, how) = (field("about"), field("how"));
        let me = self.w.session.email.clone();
        let (save, sign) = (field("save") == "1", field("sign") == "1");
        let line = |t: String| t.chars().filter(|c| !c.is_control()).take(500).collect::<String>();
        let mut m = Message {
            from: Address::new("", &me),
            to: addresses(&field("to")),
            cc: addresses(&field("cc")),
            bcc: addresses(&field("bcc")),
            subject: line(field("subject")),
            body: Body { text: field("text").replace("\r\n", "\n"), html: None },
            date: mailcraft_time::now(),
            ..Message::default()
        };
        let mut chance = [0u8; 8];
        let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut chance);
        m.message_id = mailcraft_mime::new_message_id(me.rsplit('@').next().unwrap_or_default(), m.date, u64::from_le_bytes(chance));
        for p in parts.iter().filter(|p| p.name == "file" && !p.data.is_empty()).take(MOST_FILES) {
            m.attachments.push(Attachment {
                name: file_name(p.file.as_deref().unwrap_or_default()),
                mime: "application/octet-stream".into(),
                data: std::sync::Arc::new(p.data.clone()),
                ..Attachment::default()
            });
        }
        let mut carried = Vec::new();
        if crate::imap::place(&about).is_some() {
            let old = match self.whole(&about) {
                Ok((old, folder)) if how != "edit" || self.is_drafts(&folder)? => old,
                // The draft was sent or deleted elsewhere: what is on the page is all there is of it.
                Err(No::NotFound) | Ok(_) if how == "edit" => {
                    let why = self.say(
                        "Le brouillon d'origine n'est plus là. Vérifiez qu'il n'est pas déjà parti, et ajoutez de nouveau les pièces jointes.",
                        "The draft is no longer there. Check that it hasn't been sent already, and add the attachments again.",
                    );
                    return Ok(Response { status: 422, ..self.sheet("", "", &m, &[], Some((true, why)), sign, None) });
                }
                Ok(_) => return Err(No::NotFound),
                Err(e) => return Err(e),
            };
            if how == "edit" {
                carried = old.attachments.iter().map(|a| file_name(&a.name)).collect();
                m.attachments.extend(old.attachments.iter().cloned().map(|a| Attachment { inline: false, ..a }));
                (m.in_reply_to, m.references) = (old.in_reply_to, old.references);
            } else if how == "forward" {
                carried = old.attachments.iter().map(|a| file_name(&a.name)).collect();
                m.attachments.extend(old.attachments.iter().cloned().map(|a| Attachment { inline: false, ..a }));
            } else {
                m.references = old.references.iter().rev().take(20).rev().cloned().collect();
                if !old.message_id.is_empty() {
                    m.references.push(old.message_id.clone());
                    m.in_reply_to = old.message_id;
                }
            }
        }
        if save {
            return self.save(&about, &how, &m, &carried, sign);
        }
        let good = |a: &Address| a.email.split_once('@').is_some_and(|(n, d)| !n.is_empty() && !d.is_empty());
        if m.to.is_empty() || !m.to.iter().chain(&m.cc).chain(&m.bcc).all(good) {
            return Ok(self.writing(&about, &how, &m, &carried, Some(self.say("Vérifiez les adresses.", "Check the addresses."))));
        }
        // (What goes back on the page, when it hasn't gone, is what was written.)
        let written = m.clone();
        if let Some(s) = self.signature().filter(|_| sign) {
            self.sign(&mut m, &s, &about, &how, u64::from_le_bytes(chance));
        }
        let bytes = mailcraft_mime::write(&m, &WriteOptions { include_bcc: true, offset_minutes: mailcraft_time::local_offset_minutes(m.date) });
        let m = written;
        let Some(blob) = self.w.desk.keep(&bytes) else {
            return Ok(self.writing(
                &about,
                &how,
                &m,
                &carried,
                Some(self.say("Les pièces jointes sont trop lourdes.", "The attachments are too large.")),
            ));
        };
        // It is in Drafts until the mail server has taken it, so that nothing written is lost.
        let sent = self.role("sent")?;
        let Some(first) = self.role("drafts")?.or_else(|| sent.clone()) else { return Err(No::Server(Trouble::Said(String::new()))) };
        let put = json!({"emails": {"m": {"blobId": blob, "mailboxIds": {first.as_str(): true}, "keywords": {"$seen": true, "$draft": true}}}});
        let filed = mail::email_import(&mut self.w, &args(put))?;
        let Some(id) = filed["created"]["m"]["id"].as_str().map(str::to_string) else { return Err(No::Server(Trouble::Said(String::new()))) };
        let mut after = json!({"keywords/$draft": null});
        if let Some(sent) = &sent {
            after["mailboxIds"] = json!({sent.as_str(): true});
        }
        let ask = json!({"create": {"s": {"emailId": id, "identityId": "i"}}, "onSuccessUpdateEmail": {"#s": after}});
        let done = send::submission_set(&mut self.w, &args(ask));
        self.w.more.clear();
        let gone = matches!(&done, Ok(d) if d["created"]["s"].is_object());
        if !gone {
            let why = done.as_ref().ok().and_then(|d| d["notCreated"]["s"]["description"].as_str()).unwrap_or_default();
            // (Perhaps gone: it is not asked for again by itself.)
            let perhaps = matches!(&done, Err(Fault::Method("serverPartialFail", _)));
            let text = if perhaps {
                self.say(
                    "Le serveur n'a pas confirmé l'envoi. Le message est dans Brouillons : vérifiez avant de le renvoyer.",
                    "The server didn't confirm. The message is in Drafts: check before sending it again.",
                )
            } else {
                // What is on the page is sent again whole: the copy in Drafts goes.
                let _ = mail::email_set(&mut self.w, &args(json!({"destroy": [id]})));
                self.say("Le message n'est pas parti.", "The message was not sent.")
            };
            let again = if m.attachments.len() > carried.len() {
                self.say("Ajoutez de nouveau les pièces jointes.", "Add the attachments again.")
            } else {
                ""
            };
            return Ok(self.writing(&about, &how, &m, &carried, Some(format!("{text} {why} {again}").trim())));
        }
        if how == "edit" {
            // It has gone: the draft it was goes too.
            let _ = mail::email_set(&mut self.w, &args(json!({"destroy": [about]})));
        } else if !about.is_empty() && how != "forward" {
            let _ = self.set(&about, json!({"keywords/$answered": true}));
        }
        Ok(Response::to("/m/?ok=sent"))
    }

    /// Keep `m` in Drafts, on the server, in place of the draft it was: any program goes on with it.
    fn save(&mut self, about: &str, how: &str, m: &Message, carried: &[String], sign: bool) -> Made {
        let no = |p: &Self, why: &'static str| Ok(Response { status: 422, ..p.sheet(about, how, m, carried, Some((true, why)), sign, None) });
        let Some(drafts) = self.role("drafts")? else {
            return no(self, self.say("Il n'y a pas de dossier Brouillons.", "There is no Drafts folder."));
        };
        let bytes = mailcraft_mime::write(m, &WriteOptions { include_bcc: true, offset_minutes: mailcraft_time::local_offset_minutes(m.date) });
        let Some(blob) = self.w.desk.keep(&bytes) else {
            return no(self, self.say("Les pièces jointes sont trop lourdes.", "The attachments are too large."));
        };
        let put = json!({"emails": {"m": {"blobId": blob, "mailboxIds": {drafts.as_str(): true}, "keywords": {"$seen": true, "$draft": true}}}});
        let filed = mail::email_import(&mut self.w, &args(put))?;
        if !filed["created"]["m"]["id"].is_string() {
            return no(self, self.say("Le serveur n'a pas gardé le brouillon.", "The server didn't keep the draft."));
        }
        // (The new one is there: only now does the old one go.)
        if how == "edit" {
            let _ = mail::email_set(&mut self.w, &args(json!({"destroy": [about]})));
        }
        Ok(Response::to(&format!("/m/f/{drafts}?ok=draft")))
    }
}

#[cfg(test)]
#[path = "phone_tests.rs"]
mod phone_tests;

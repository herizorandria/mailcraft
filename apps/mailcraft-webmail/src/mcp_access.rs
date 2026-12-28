// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Who lets which program into their mailbox, by MCP (`crate::mcp_server`), and the page for it,
//! `/m/mcp`.
//!
//! A key is 256 random bits, shown once. On disk there is its digest, and the mailbox's password
//! sealed with the key itself: neither the file nor a copy of it opens anything without the key.
//! Taking a key away erases that file, and so does a password the mail server no longer takes.

use std::collections::HashMap;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mailcraft_model::secret::Secret;
use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom as _, SystemRandom};
use serde_json::{Value, json};

use crate::gateway::{Request, Response, form};
use crate::imap::Desk;
use crate::pages::escape;
use crate::phone::shown;
use crate::phone_pages::{icon, page};
use crate::sessions::{Session, digest, hex, lock, random};

const MARK: &str = "mcp_";
/// The most keys of one mailbox, and how long a mailbox stays open after its last use.
const MOST_EACH: usize = 10;
const IDLE: Duration = Duration::from_secs(15 * 60);

/// A key, as its owner sees it afterwards.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The digest of the key: its name here.
    pub id: String,
    pub email: String,
    pub label: String,
    /// It may file messages and write drafts, too.
    pub changes: bool,
    pub made: i64,
}

/// A mailbox a key opened.
pub struct Open {
    pub entry: Entry,
    pub session: Arc<Session>,
}

pub struct Access {
    folder: PathBuf,
    open: Mutex<HashMap<String, (Instant, Arc<Session>)>>,
}

fn sealing(key: &str) -> Option<LessSafeKey> {
    let bytes = ring::digest::digest(&ring::digest::SHA256, format!("mailcraft mcp seal\n{key}").as_bytes());
    UnboundKey::new(&CHACHA20_POLY1305, bytes.as_ref()).ok().map(LessSafeKey::new)
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let digits: Option<Vec<u8>> = text.chars().map(|c| c.to_digit(16).and_then(|d| u8::try_from(d).ok())).collect();
    digits.filter(|d| d.len() % 2 == 0).map(|d| d.as_chunks::<2>().0.iter().map(|[a, b]| a << 4 | b).collect())
}

fn is_id(id: &str) -> bool {
    id.len() == 64 && id.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
}

fn entry(id: &str, v: &Value) -> Option<Entry> {
    Some(Entry {
        id: id.into(),
        email: v["email"].as_str()?.into(),
        label: v["label"].as_str().unwrap_or_default().into(),
        changes: v["changes"] == true,
        made: v["made"].as_i64().unwrap_or_default(),
    })
}

impl Access {
    pub fn new(folder: &Path) -> Result<Access, String> {
        std::fs::create_dir_all(folder).map_err(|e| format!("can't make {}: {e}", folder.display()))?;
        Ok(Access { folder: folder.into(), open: Mutex::default() })
    }

    fn file(&self, id: &str) -> PathBuf {
        self.folder.join(format!("{id}.json"))
    }

    fn read(&self, id: &str) -> Option<Value> {
        is_id(id).then(|| std::fs::read(self.file(id)).ok()).flatten().and_then(|b| serde_json::from_slice(&b).ok())
    }

    /// The keys of `email`, the newest first.
    pub fn of(&self, email: &str) -> Vec<Entry> {
        let files = std::fs::read_dir(&self.folder).into_iter().flatten().filter_map(Result::ok);
        let ids = files.filter_map(|f| f.file_name().to_str()?.strip_suffix(".json").map(str::to_string));
        let mut all: Vec<Entry> = ids.filter_map(|id| entry(&id, &self.read(&id)?)).filter(|e| e.email == email).collect();
        all.sort_by(|a, b| b.made.cmp(&a.made).then_with(|| a.id.cmp(&b.id)));
        all
    }

    /// A new key to the mailbox of `s`; none when there are enough, or the disk won't have it.
    pub fn make(&self, s: &Session, label: &str, changes: bool) -> Option<String> {
        if self.of(&s.email).len() >= MOST_EACH {
            return None;
        }
        let key = format!("{MARK}{}", random()?);
        let id = digest(key.as_bytes());
        let mut nonce = [0u8; NONCE_LEN];
        SystemRandom::new().fill(&mut nonce).ok()?;
        let mut sealed = s.password.as_str().as_bytes().to_vec();
        sealing(&key)?.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(s.email.as_bytes()), &mut sealed).ok()?;
        let label: String = label.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(60).collect();
        let kept = json!({"email": s.email, "label": label, "changes": changes, "made": mailcraft_time::now(), "nonce": hex(&nonce), "sealed": hex(&sealed)});
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(self.file(&id)).ok()?;
        if file.write_all(kept.to_string().as_bytes()).and_then(|()| file.sync_all()).is_err() {
            let _ = std::fs::remove_file(self.file(&id));
            return None;
        }
        Some(key)
    }

    /// Take key `id` of `email` away: at once, for who is using it too.
    pub fn take_away(&self, email: &str, id: &str) {
        if self.read(id).and_then(|v| entry(id, &v)).is_some_and(|e| e.email == email) {
            let _ = std::fs::remove_file(self.file(id));
            lock(&self.open).remove(id);
        }
    }

    /// The mailbox `key` opens.
    pub fn open(&self, key: &str, imap: u16) -> Option<Open> {
        if !key.starts_with(MARK) || key.len() > 100 {
            return None;
        }
        // (Read each time: a key taken away opens nothing any more.)
        let id = digest(key.as_bytes());
        let kept = self.read(&id)?;
        let entry = entry(&id, &kept)?;
        let mut open = lock(&self.open);
        if let Some((used, session)) = open.get_mut(&id) {
            *used = Instant::now();
            return Some(Open { entry, session: session.clone() });
        }
        let nonce: [u8; NONCE_LEN] = unhex(kept["nonce"].as_str()?)?.try_into().ok()?;
        let mut sealed = unhex(kept["sealed"].as_str()?)?;
        let password = sealing(key)?.open_in_place(Nonce::assume_unique_for_key(nonce), Aad::from(entry.email.as_bytes()), &mut sealed).ok()?;
        let password = Secret::new(std::str::from_utf8(password).ok()?);
        let session = Arc::new(Session::new(&entry.email, password, Secret::new(""), Desk::new(imap)));
        open.insert(id, (Instant::now(), session.clone()));
        Some(Open { entry, session })
    }

    pub fn sweep(&self) {
        lock(&self.open).retain(|_, (used, _)| used.elapsed() < IDLE);
    }

    /// The page: the keys there are, and a new one.
    pub fn page(&self, r: &Request, s: &Session, french: bool) -> Response {
        let say = |fr: &'static str, en: &'static str| if french { fr } else { en };
        let host = r.field("host").unwrap_or_default();
        let mut main = String::new();
        if r.method == "POST" {
            let fields = form(&r.body);
            let field = |k: &str| fields.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or_default();
            if field("what") == "remove" {
                self.take_away(&s.email, field("id"));
                return Response::to("/m/mcp");
            }
            match self.make(s, field("label"), field("changes") == "1") {
                Some(key) => main.push_str(&format!(
                    "<section class=\"sheet\"><div class=\"pad\"><p class=\"said\" role=\"status\">{}</p><label>{}<input readonly value=\"{key}\"></label>\
                     <label>{}<input readonly value=\"https://{}/mcp\"></label><p class=\"n\">{}</p></div></section>",
                    say("Copiez cette clé maintenant : elle ne s'affichera plus.", "Copy this key now: it isn't shown again."),
                    say("Clé", "Key"),
                    say("Adresse du serveur MCP", "Address of the MCP server"),
                    escape(host),
                    say(
                        "Dans l'autre programme : transport HTTP, en-tête Authorization avec « Bearer », un espace, puis la clé.",
                        "In the other program: HTTP transport, header Authorization with \"Bearer\", a space, then the key.",
                    )
                )),
                None => main.push_str(&format!(
                    "<p class=\"said no\" role=\"alert\">{}</p>",
                    say("La clé n'a pas été créée. Retirez-en une d'abord si vous en avez dix.", "The key wasn't made. Take one away first if you have ten.")
                )),
            }
        }
        main.push_str(&format!("<section class=\"sheet\"><div class=\"pad\"><p>{}</p>", say(
            "Une clé laisse un autre programme (Claude Code, n8n…) chercher et lire tous vos mails, tant que vous ne la retirez pas. Aucune clé ne permet d'envoyer un mail ni de supprimer définitivement.",
            "A key lets another program (Claude Code, n8n…) search and read all your mail, until you take it away. No key can send mail or delete for good.",
        )));
        for e in self.of(&s.email) {
            let day = mailcraft_time::DateTime::from_timestamp(e.made, 0).date;
            let day = if french { format!("{:02}/{:02}/{}", day.day, day.month, day.year) } else { day.iso() };
            main.push_str(&format!(
                "<div class=\"card\"><b>{}</b><p>{} · {day}</p><form method=\"post\" action=\"/m/mcp\"><input type=\"hidden\" name=\"id\" value=\"{}\">\
                 <button name=\"what\" value=\"remove\">{}</button></form></div>",
                escape(if e.label.is_empty() { say("Sans nom", "No name") } else { &e.label }),
                if e.changes { say("Lire, ranger, écrire des brouillons", "Read, file, write drafts") } else { say("Lecture seule", "Read only") },
                e.id,
                say("Retirer", "Take away")
            ));
        }
        main.push_str(&format!(
            "<form method=\"post\" action=\"/m/mcp\"><label>{}<input name=\"label\" required maxlength=\"60\" placeholder=\"n8n\"></label>\
             <label class=\"tick\"><input type=\"checkbox\" name=\"changes\" value=\"1\"><span>{}</span></label>\
             <div class=\"askrow\"><button class=\"go\" name=\"what\" value=\"make\">{}</button></div></form></div></section>",
            say("Pour quel programme ?", "For which program?"),
            say("Peut aussi ranger les mails et écrire des brouillons", "May also file messages and write drafts"),
            say("Créer une clé", "Make a key")
        ));
        let title = say("Accès MCP à ma boîte", "MCP access to my mailbox");
        let bar = format!("<a href=\"/m/\" aria-label=\"{}\">{}</a><h1>{title}</h1>", say("Retour", "Back"), icon("back"));
        shown(200, page(french, title, &bar, &main))
    }
}

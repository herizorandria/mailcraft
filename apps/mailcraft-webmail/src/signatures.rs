// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The signatures of who writes from this webmail, in two folders:
//!
//! - `--company-signatures`, which whoever runs the server fills and this program only reads: an HTML file
//!   named after an address (`vola@example.org.html`) or a whole domain (`example.org.html`),
//!   whose `{{name}}`, `{{title}}`… are the columns of `people.csv` for the address that writes.
//!   Such a signature is everybody's own no more: the person can't change it.
//! - `--signatures`, what a person set on the phone's page `/m/signature`, in a file named by a digest of
//!   their address.
//!
//! A signature is looked at anew for each message, so a file replaced is in the next one. Its HTML
//! goes through the cleaner every signature of MailCraft's does: nothing that runs is sent.

use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use mailcraft_mime::Attachment;
pub use mailcraft_model::signature::MAX_HTML;

use crate::pages::escape;
use crate::sessions::digest;

const MOST_PEOPLE: usize = 4 << 20;
const MOST_COLUMNS: usize = 60;

/// What one address signs with, as it was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    pub html: String,
    /// Whoever runs the server set it, for this person or the whole domain.
    pub company: bool,
}

impl Signature {
    /// As it is sent: the HTML cleaned, and the pictures written into it as parts of the message.
    pub fn parts(&self, domain: &str, mark: u64) -> (String, Vec<Attachment>) {
        let (html, pictures) = mailcraft_mime_model::rich::html_signature_parts(&self.html, &|n| format!("sig-{n}.{mark:016x}@{domain}"));
        let part = |p: mailcraft_model::Attachment| Attachment {
            name: p.name,
            mime: p.mime,
            content_id: p.content_id,
            inline: true,
            data: p.data,
            ..Attachment::default()
        };
        (html, pictures.into_iter().map(part).collect())
    }

    /// Its words, for a message without HTML.
    pub fn text(&self) -> String {
        let all = mailcraft_html::to_text(&self.html);
        // (What a logo is called says nothing beside words; alone, it is all there is.)
        let words: Vec<&str> = all.trim().lines().filter(|l| !(l.trim().starts_with('[') && l.trim().ends_with(']'))).collect();
        let words = words.join("\n").trim().to_string();
        if words.is_empty() { all.trim().to_string() } else { words }
    }
}

pub struct Signatures {
    company: Option<PathBuf>,
    own: PathBuf,
}

/// Why a signature wasn't kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    TooLong,
    /// Nothing of it can be shown.
    Empty,
    Disk,
}

impl Signatures {
    pub fn new(own: &Path, company: Option<&Path>) -> Result<Signatures, String> {
        if !own.is_absolute() || company.is_some_and(|c| !c.is_absolute()) {
            return Err("the folders of the signatures need a whole path".into());
        }
        Ok(Signatures { company: company.map(Path::to_path_buf), own: own.to_path_buf() })
    }

    /// What `email` signs with: the company's for this address, else for its domain, else their own.
    pub fn of(&self, email: &str) -> Option<Signature> {
        let email = email.trim().to_lowercase();
        let (_, domain) = email.rsplit_once('@')?;
        for (company, name) in self.company.iter().flat_map(|c| [(c, email.as_str()), (c, domain)]) {
            if let Some(html) = plain_name(name).then(|| read(&company.join(format!("{name}.html")), MAX_HTML)).flatten() {
                let people = if html.contains("{{") { read(&company.join("people.csv"), MOST_PEOPLE).unwrap_or_default() } else { String::new() };
                return Some(Signature { html: filled(&html, &person(&people, &email)), company: true }).filter(|s| !s.html.trim().is_empty());
            }
        }
        let html = read(&self.own(&email), MAX_HTML)?;
        Some(Signature { html, company: false })
    }

    fn own(&self, email: &str) -> PathBuf {
        self.own.join(format!("{}.html", digest(email.trim().to_lowercase().as_bytes())))
    }

    /// Keep what a person wrote or brought as their own: HTML, or plain lines.
    pub fn set(&self, email: &str, written: &str) -> Result<(), No> {
        let html = if is_html(written) { written.trim().to_string() } else { of_lines(written) };
        if html.len() > MAX_HTML {
            return Err(No::TooLong);
        }
        let s = Signature { html, company: false };
        // (A logo alone has no words, but it is a signature.)
        let (shown, _) = s.parts("invalid", 0);
        if s.text().is_empty() && !shown.contains("<img") {
            return Err(No::Empty);
        }
        let to = self.own(email);
        self.write(&to, s.html.as_bytes()).map_err(|_| No::Disk)
    }

    /// Whole or not at all: beside it first, then in its place.
    fn write(&self, to: &Path, bytes: &[u8]) -> std::io::Result<()> {
        use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.own)?;
        let mut chance = [0u8; 8];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut chance).map_err(|_| std::io::Error::other("no random"))?;
        let beside = to.with_extension(format!("{:016x}.new", u64::from_le_bytes(chance)));
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&beside)
            .and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()))
            .and_then(|()| std::fs::rename(&beside, to));
        if written.is_err() {
            let _ = std::fs::remove_file(&beside);
        }
        written
    }

    pub fn remove(&self, email: &str) -> Result<(), No> {
        match std::fs::remove_file(self.own(email)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(No::Disk),
            _ => Ok(()),
        }
    }
}

/// A name that is a file's and nothing else: no folder, nothing hidden.
fn plain_name(name: &str) -> bool {
    name.len() <= 200 && !name.starts_with('.') && name.chars().all(|c| c.is_alphanumeric() || "@._+-".contains(c))
}

/// A regular file of at most `most` bytes, as text. Another program may have written it: what
/// isn't UTF-8 is Windows-1252, as Outlook writes its signatures.
fn read(path: &Path, most: usize) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(most as u64 + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= most).then(|| text_of(&bytes))
}

pub fn text_of(bytes: &[u8]) -> String {
    match bytes {
        [0xff, 0xfe, ..] => mailcraft_charset::decode(bytes, "utf-16le"),
        _ => mailcraft_charset::guess(bytes),
    }
    .trim_start_matches('\u{feff}')
    .to_string()
}

/// Whether somebody wrote HTML, and not words with a `<` in them.
fn is_html(written: &str) -> bool {
    let low = written.to_ascii_lowercase();
    ["<html", "<body", "<table", "<div", "<p>", "<p ", "<span", "<br", "<img", "<a ", "<b>", "<strong", "<font"].iter().any(|t| low.contains(t))
}

/// Lines as a signature: the first, which is the name, in bold.
fn of_lines(written: &str) -> String {
    let lines: Vec<&str> = written.trim().lines().take(40).collect();
    let line = |(n, l): (usize, &&str)| {
        let words = l.split(' ').map(linked).collect::<Vec<_>>().join(" ");
        if n == 0 && lines.len() > 1 { format!("<strong>{words}</strong>") } else { words }
    };
    let all = lines.iter().enumerate().map(line).collect::<Vec<_>>().join("<br>");
    if all.is_empty() { String::new() } else { format!("<p>{all}</p>") }
}

/// A word, as a link when it is an address.
fn linked(word: &str) -> String {
    let web = word.starts_with("https://") || word.starts_with("http://");
    let to = if web {
        word.to_string()
    } else if word.starts_with("www.") {
        format!("https://{word}")
    } else if word.split_once('@').is_some_and(|(n, d)| !n.is_empty() && d.contains('.')) {
        format!("mailto:{word}")
    } else {
        return escape(word);
    };
    if mailcraft_html::is_safe_url(&to) { format!("<a href=\"{}\">{}</a>", escape(&to), escape(word)) } else { escape(word) }
}

/// The columns of `people.csv` for `email`, by their names in lower case. The first line names
/// them; one is `email`. Commas or, as a French Excel writes them, semicolons.
fn person(csv: &str, email: &str) -> HashMap<String, String> {
    let mut out = HashMap::from([("email".to_string(), email.to_string())]);
    let mut lines = csv.lines();
    let Some(first) = lines.next() else { return out };
    let by = if first.matches(';').count() > first.matches(',').count() { ';' } else { ',' };
    let names: Vec<String> = cells(first, by).into_iter().map(|n| n.to_lowercase()).collect();
    let Some(at) = names.iter().position(|n| n == "email" || n == "e-mail") else { return out };
    let row = lines.map(|l| cells(l, by)).find(|row| row.get(at).is_some_and(|e| e.eq_ignore_ascii_case(email)));
    for (name, value) in names.into_iter().zip(row.unwrap_or_default()) {
        if name != "email" {
            out.insert(name, value);
        }
    }
    out
}

/// The cells of one line; one in quotes may hold the separator, and `""` for a quote.
fn cells(line: &str, by: char) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        let Some(cell) = out.last_mut() else { break };
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' => quoted = !quoted,
            c if c == by && !quoted => {
                if out.len() >= MOST_COLUMNS {
                    break;
                }
                out.push(String::new());
            }
            c => cell.push(c),
        }
    }
    out.iter().map(|c| c.trim().to_string()).collect()
}

/// `html` with each `{{column}}` as text of this person's; one they have nothing for is left out.
fn filled(html: &str, who: &HashMap<String, String>) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some((before, after)) = rest.split_once("{{") {
        out.push_str(before);
        let Some((name, on)) = after.split_once("}}").filter(|(n, _)| n.len() <= 60) else {
            out.push_str("{{");
            rest = after;
            continue;
        };
        out.push_str(&escape(who.get(&name.trim().to_lowercase()).map(String::as_str).unwrap_or_default()));
        rest = on;
    }
    out.push_str(rest);
    out
}

/// A message's text as HTML of ours: its lines, with what it quotes set apart.
pub fn html_of(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for line in text.lines() {
        let mut rest = line;
        let mut deep = 0usize;
        while let Some(after) = rest.strip_prefix('>') {
            rest = after.strip_prefix(' ').unwrap_or(after);
            deep += 1;
        }
        let deep = deep.min(10);
        while depth < deep {
            out.push_str("<blockquote style=\"margin:0 0 0 8px;padding-left:8px;border-left:2px solid #ccc\">");
            depth += 1;
        }
        while depth > deep {
            out.push_str("</blockquote>");
            depth -= 1;
        }
        let words = rest.split(' ').map(linked_web).collect::<Vec<_>>().join(" ");
        out.push_str(&format!("<div>{}</div>", if words.trim().is_empty() { "<br>".to_string() } else { words }));
    }
    out.push_str(&"</blockquote>".repeat(depth));
    out
}

/// (Only a web address said whole is a link: nothing else is made one for the owner.)
fn linked_web(word: &str) -> String {
    if word.starts_with("https://") || word.starts_with("http://") { linked(word) } else { escape(word) }
}

#[cfg(test)]
#[path = "signatures_tests.rs"]
mod signatures_tests;

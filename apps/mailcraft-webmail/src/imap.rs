// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The connection of one session to the IMAP server, kept between requests, and the names JMAP
//! gives what IMAP has: a mailbox by a digest of its name, a message by its mailbox, the
//! mailbox's UIDVALIDITY and its UID. So a name never means another message.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

use mailcraft_proto::ProtoError;
use mailcraft_proto::imap::{Imap, Mailbox, Selected};
use ring::rand::{SecureRandom, SystemRandom};

use crate::gateway::MAX_UPLOAD;
use crate::sessions::{digest, hex};

const CONNECT: Duration = Duration::from_secs(10);
const ANSWER: Duration = Duration::from_secs(60);
/// The most kept of what was uploaded and not yet sent: the oldest goes first.
const MAX_KEPT: usize = 3;

/// Why the mail server gave nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The password.
    Refused,
    /// It can't be reached, or the connection broke.
    Down,
    /// It said no: why, in its words, short.
    Said(String),
}

impl From<ProtoError> for Trouble {
    fn from(e: ProtoError) -> Trouble {
        match e {
            ProtoError::Io(_) | ProtoError::Protocol(_) => Trouble::Down,
            // (Too many connections, or no password taken now: it isn't the password.)
            ProtoError::SignInBusy(_) => Trouble::Down,
            ProtoError::Auth(_) | ProtoError::NotSignedIn(_) => Trouble::Refused,
            ProtoError::Rejected(_) => Trouble::Said(e.to_string().chars().filter(|c| !c.is_control()).take(200).collect()),
        }
    }
}

pub type Line = Imap<TcpStream>;

/// A connection to a port of this machine.
pub fn dial(port: u16) -> Result<TcpStream, Trouble> {
    let to = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let stream = TcpStream::connect_timeout(&to, CONNECT).map_err(|_| Trouble::Down)?;
    let set = stream.set_read_timeout(Some(ANSWER)).and_then(|()| stream.set_write_timeout(Some(ANSWER)));
    set.map_err(|_| Trouble::Down)?;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

/// A mailbox with the name JMAP knows it by.
#[derive(Clone, Debug)]
pub struct Folder {
    pub id: String,
    pub parent: Option<String>,
    /// The last part of its name.
    pub name: String,
    pub raw: String,
    pub role: Option<&'static str>,
}

/// What is known of the messages of a mailbox: size and arrival by UID. Neither ever changes.
#[derive(Default)]
pub struct Known {
    pub validity: u32,
    pub messages: BTreeMap<u32, (u64, i64)>,
}

pub struct Desk {
    port: u16,
    line: Option<Line>,
    /// The mailbox that is open, and whether to be read only.
    open: Option<(String, bool, Selected)>,
    pub folders: Vec<Folder>,
    pub known: HashMap<String, Known>,
    uploads: VecDeque<(String, Vec<u8>)>,
}

pub fn folder_id(raw: &str) -> String {
    format!("m{}", digest(raw.as_bytes()).get(..20).unwrap_or_default())
}

/// The name of a message: `e`, its mailbox's digest, UIDVALIDITY and UID.
pub fn email_id(folder: &str, validity: u32, uid: u32) -> String {
    format!("e{}-{validity}-{uid}", folder.get(1..).unwrap_or_default())
}

/// The mailbox, UIDVALIDITY and UID of such a name.
pub fn place(id: &str) -> Option<(String, u32, u32)> {
    let mut parts = id.strip_prefix('e')?.split('-');
    let (folder, validity, uid) = (parts.next()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    (parts.next().is_none() && folder.len() == 20 && uid > 0).then(|| (format!("m{folder}"), validity, uid))
}

fn role(m: &Mailbox, name: &str) -> Option<&'static str> {
    let flags = [("\\Sent", "sent"), ("\\Drafts", "drafts"), ("\\Trash", "trash"), ("\\Junk", "junk"), ("\\Archive", "archive")];
    if let Some((_, role)) = flags.iter().find(|(f, _)| m.has_flag(f)) {
        return Some(role);
    }
    // A server that marks none (older setups) has them by these names.
    Some(match name.to_lowercase().as_str() {
        "sent" | "sent messages" | "sent items" => "sent",
        "drafts" => "drafts",
        "trash" | "deleted messages" | "deleted items" => "trash",
        "junk" | "spam" | "junk e-mail" => "junk",
        "archive" | "archives" => "archive",
        _ => return None,
    })
}

/// The mailboxes as JMAP has them: each under its parent, and no role twice.
pub fn folders(list: &[Mailbox]) -> Vec<Folder> {
    let inbox = |raw: &str| raw.eq_ignore_ascii_case("INBOX");
    let there: Vec<&Mailbox> = list.iter().filter(|m| !m.has_flag("\\NonExistent")).collect();
    let mut taken: Vec<&'static str> = Vec::new();
    let mut out = Vec::new();
    // Those marked by the server have their role before those that only have the name of one.
    for marked in [true, false] {
        for m in &there {
            let is_marked =
                m.flags.iter().any(|f| ["\\sent", "\\drafts", "\\trash", "\\junk", "\\archive"].contains(&f.to_ascii_lowercase().as_str()));
            if is_marked != marked || m.has_flag("\\Noselect") {
                continue;
            }
            let split = m.delimiter.and_then(|d| m.name.rsplit_once(d).map(|(up, name)| (up, name, d)));
            // The parent, when it is a mailbox itself. (Under `INBOX.` they are the Inbox's fellows, not its
            // children: that is how a server with that namespace writes every mailbox.)
            let (parent, name) = match split {
                Some((up, name, d)) if !inbox(up) => {
                    let raw_up = m.raw.rsplit_once(d).map(|(up, _)| up).unwrap_or_default();
                    match there.iter().find(|p| p.raw == raw_up && !p.has_flag("\\Noselect")) {
                        Some(p) => (Some(folder_id(&p.raw)), name.to_string()),
                        None => (None, format!("{}{d}{name}", up.strip_prefix(&format!("INBOX{d}")).unwrap_or(up)).replace(d, " / ")),
                    }
                }
                Some((_, name, _)) => (None, name.to_string()),
                None => (None, m.name.clone()),
            };
            let role = if inbox(&m.raw) { Some("inbox") } else { role(m, &name).filter(|r| parent.is_none() && !taken.contains(r)) };
            taken.extend(role);
            let name = if role == Some("inbox") { "Inbox".to_string() } else { name };
            out.push(Folder { id: folder_id(&m.raw), parent, name, raw: m.raw.clone(), role });
        }
    }
    out
}

impl Desk {
    pub fn new(port: u16) -> Desk {
        Desk { port, line: None, open: None, folders: Vec::new(), known: HashMap::new(), uploads: VecDeque::new() }
    }

    /// The connection, signed in: the one there is, or a new one.
    pub fn open(&mut self, email: &str, password: &str) -> Result<&mut Line, Trouble> {
        if self.line.is_none() {
            self.open = None;
            let mut line = Imap::connect(dial(self.port)?)?;
            match line.login(email, password) {
                Ok(()) => {}
                Err(_) if line.password_was_refused() => return Err(Trouble::Refused),
                Err(ProtoError::Auth(_)) => return Err(Trouble::Down),
                Err(e) => return Err(e.into()),
            }
            self.line = Some(line);
        }
        self.line.as_mut().ok_or(Trouble::Down)
    }

    /// Let go of the connection: after trouble with it, whatever it has still to say.
    pub fn hang_up(&mut self) {
        (self.line, self.open) = (None, None);
    }

    /// Run `work` on the connection. One the server closed while nothing was asked is opened anew,
    /// once: `work` must bear to be done twice, or be asked with `again` false.
    pub fn with<T>(
        &mut self,
        email: &str,
        password: &str,
        again: bool,
        work: &mut dyn FnMut(&mut Line) -> Result<T, ProtoError>,
    ) -> Result<T, Trouble> {
        let mut left = if again && self.line.is_some() { 1 } else { 0 };
        loop {
            let reopen = self.open.as_ref().map(|(raw, only, _)| (raw.clone(), *only));
            let had = self.line.is_some();
            let line = self.open(email, password)?;
            let mut done = Ok(());
            if let (false, Some((raw, only))) = (had, &reopen) {
                done = line.select(raw, *only).map(|_| ());
            }
            match done.and_then(|()| work(line)) {
                Ok(v) => return Ok(v),
                Err(e @ (ProtoError::Io(_) | ProtoError::Protocol(_))) => {
                    self.hang_up();
                    if left == 0 {
                        return Err(e.into());
                    }
                    left -= 1;
                    self.open = reopen.map(|(raw, only)| (raw, only, Selected::default()));
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Open the mailbox called `raw`, unless it is open. `fresh`: open it again, to hear what is new.
    pub fn select(&mut self, email: &str, password: &str, raw: &str, read_only: bool, fresh: bool) -> Result<Selected, Trouble> {
        if let Some((open, only, selected)) = &self.open
            && open == raw
            && *only == read_only
            && !fresh
            && self.line.is_some()
        {
            return Ok(selected.clone());
        }
        self.open = None;
        let selected = self.with(email, password, true, &mut |l| l.select(raw, read_only))?;
        self.open = Some((raw.to_string(), read_only, selected.clone()));
        Ok(selected)
    }

    /// Keep what was uploaded until it is sent: the name it goes by.
    pub fn keep(&mut self, bytes: &[u8]) -> Option<String> {
        if bytes.len() > MAX_UPLOAD {
            return None;
        }
        let mut name = [0u8; 16];
        SystemRandom::new().fill(&mut name).ok()?;
        let id = format!("u{}", hex(&name));
        while self.uploads.len() >= MAX_KEPT {
            self.uploads.pop_front();
        }
        self.uploads.push_back((id.clone(), bytes.to_vec()));
        Some(id)
    }

    pub fn uploaded(&self, id: &str) -> Option<&Vec<u8>> {
        self.uploads.iter().find(|(k, _)| k == id).map(|(_, b)| b)
    }
}

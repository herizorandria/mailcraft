// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Who is signed in, in memory alone, and how often a sign-in may fail.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use mailcraft_model::secret::Secret;
use ring::rand::{SecureRandom, SystemRandom};

use crate::imap::Desk;

/// A session ends when nothing was asked for this long, and after this long whatever was asked.
const IDLE: Duration = Duration::from_secs(8 * 3600);
const LONGEST: Duration = Duration::from_secs(7 * 24 * 3600);
/// The most sessions, of everybody and of one address: past it the oldest of the address goes.
const MOST: usize = 5_000;
const MOST_EACH: usize = 20;
/// The failed sign-ins let through in [`WINDOW`]: from one internet address, and to one mailbox.
const FAILS_FROM: u32 = 20;
const FAILS_TO: u32 = 10;
const WINDOW: Duration = Duration::from_secs(15 * 60);
const MOST_COUNTED: usize = 50_000;

/// One person signed in, in one browser.
pub struct Session {
    pub email: String,
    pub password: Secret,
    /// What the page sends with each request, read by the app out of the page; the cookie, which
    /// only opens the page, is another one.
    pub token: Secret,
    /// The connection to the mail server, and what was uploaded. One request at a time.
    pub desk: Mutex<Desk>,
    /// What was said with the assistant: in memory, for as long as the session.
    pub talk: Mutex<crate::ask::Talk>,
    /// What the assistant said of the messages opened, and its turn to say it of another.
    pub hints: Mutex<crate::hints::Hints>,
    pub hinting: Mutex<()>,
    since: Instant,
    seen: Mutex<Instant>,
}

impl Session {
    fn over(&self) -> bool {
        self.since.elapsed() > LONGEST || lock(&self.seen).elapsed() > IDLE
    }
    fn touch(&self) {
        *lock(&self.seen) = Instant::now();
    }
}

#[derive(Default)]
struct Books {
    by_cookie: HashMap<String, Arc<Session>>,
    /// The digest of a page's token to its cookie.
    by_token: HashMap<String, String>,
    fails: HashMap<String, (Instant, u32)>,
}

#[derive(Default)]
pub struct Sessions(Mutex<Books>);

/// A lock that a panic elsewhere doesn't take away.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn digest(text: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, text).as_ref())
}

/// 256 random bits. `None` when the system has none to give: nobody is signed in then.
fn random() -> Option<String> {
    let mut bytes = [0u8; 32];
    SystemRandom::new().fill(&mut bytes).ok()?;
    Some(hex(&bytes))
}

/// What failed sign-ins are counted under: an IPv4 address, or the /64 of an IPv6 one, all of
/// which belongs to one connection, whose owner could have a new address for each try.
fn network(from: &str) -> String {
    match from.parse::<IpAddr>().map(|ip| ip.to_canonical()) {
        Ok(IpAddr::V6(ip)) => format!("{}/64", Ipv6Addr::from(u128::from(ip) >> 64 << 64)),
        Ok(IpAddr::V4(ip)) => ip.to_string(),
        Err(_) => from.to_string(),
    }
}

impl Sessions {
    /// Sign `email` in: the cookie of the new session. (Kept under digests: the time a look-up
    /// takes tells nothing of a cookie or a token.)
    pub fn open(&self, email: &str, password: Secret, desk: Desk) -> Option<String> {
        let (cookie, token) = (random()?, random()?);
        let now = Instant::now();
        let session = Session {
            email: email.to_string(),
            password,
            token: Secret::new(token.as_str()),
            desk: Mutex::new(desk),
            talk: Mutex::default(),
            hints: Mutex::default(),
            hinting: Mutex::default(),
            since: now,
            seen: Mutex::new(now),
        };
        let mut b = lock(&self.0);
        let mut own: Vec<(Instant, String)> = b.by_cookie.iter().filter(|(_, s)| s.email == email).map(|(k, s)| (s.since, k.clone())).collect();
        own.sort();
        while own.len() >= MOST_EACH {
            let (_, oldest) = own.remove(0);
            b.drop_one(&oldest);
        }
        if b.by_cookie.len() >= MOST {
            return None;
        }
        let key = digest(cookie.as_bytes());
        b.by_token.insert(digest(token.as_bytes()), key.clone());
        b.by_cookie.insert(key, Arc::new(session));
        Some(cookie)
    }

    pub fn of_cookie(&self, cookie: &str) -> Option<Arc<Session>> {
        let mut b = lock(&self.0);
        b.live(&digest(cookie.as_bytes()))
    }

    pub fn of_token(&self, token: &str) -> Option<Arc<Session>> {
        let mut b = lock(&self.0);
        let key = b.by_token.get(&digest(token.as_bytes()))?.clone();
        b.live(&key)
    }

    pub fn close(&self, cookie: &str) {
        lock(&self.0).drop_one(&digest(cookie.as_bytes()));
    }

    /// The mail server no longer takes the password of `session`: it was changed.
    pub fn end(&self, session: &Arc<Session>) {
        let mut b = lock(&self.0);
        let over: Vec<String> = b.by_cookie.iter().filter(|(_, s)| Arc::ptr_eq(s, session)).map(|(k, _)| k.clone()).collect();
        for key in over {
            b.drop_one(&key);
        }
    }

    /// Forget what is over.
    pub fn sweep(&self) {
        let mut b = lock(&self.0);
        let over: Vec<String> = b.by_cookie.iter().filter(|(_, s)| s.over()).map(|(k, _)| k.clone()).collect();
        for key in over {
            b.drop_one(&key);
        }
        b.fails.retain(|_, (since, _)| since.elapsed() < WINDOW);
    }

    /// Whether a sign-in may be tried, from `from` to `email`.
    pub fn may_try(&self, from: &str, email: &str) -> bool {
        let b = lock(&self.0);
        let under = |key: &str, most: u32| b.fails.get(key).is_none_or(|(since, n)| since.elapsed() >= WINDOW || *n < most);
        under(&format!("from {}", network(from)), FAILS_FROM) && under(&format!("to {email}"), FAILS_TO) && b.fails.len() < MOST_COUNTED
    }

    pub fn failed(&self, from: &str, email: &str) {
        let mut b = lock(&self.0);
        for key in [format!("from {}", network(from)), format!("to {email}")] {
            let entry = b.fails.entry(key).or_insert((Instant::now(), 0));
            if entry.0.elapsed() >= WINDOW {
                *entry = (Instant::now(), 0);
            }
            entry.1 = entry.1.saturating_add(1);
        }
    }
}

impl Books {
    fn live(&mut self, key: &str) -> Option<Arc<Session>> {
        let s = self.by_cookie.get(key)?.clone();
        if s.over() {
            self.drop_one(key);
            return None;
        }
        s.touch();
        Some(s)
    }

    fn drop_one(&mut self, key: &str) {
        self.by_cookie.remove(key);
        self.by_token.retain(|_, k| k != key);
    }
}

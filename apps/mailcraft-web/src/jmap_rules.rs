// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the browser's JMAP host (`jmap.rs`) decides that needs no browser: which accounts are the
//! page's, whether a run the server turned the page's credential down for goes again, and what is
//! said of a redirect the browser doesn't follow. Kept apart from `jmap.rs` so that it is tested on
//! the host.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use mailcraft_jmap::connection::busy_seconds;
use mailcraft_jmap::pictures::Failure;
use mailcraft_jmap::{Error, TransportError, Unusable};
use mailcraft_model::sync::{JmapMailRequest, JmapMailResult};
use mailcraft_ui_egui::jmap_mail::NoPicture;

/// An account the page named.
pub(crate) struct PageAccount {
    pub(crate) email: String,
    pub(crate) session: String,
    pub(crate) bearer: bool,
    pub(crate) name: String,
}

/// Whether `accounts` name the account at `email` on the server whose session address is
/// `session`: the address in any case, the session address as the page gave it (another one is
/// another server, on the same host or not).
pub(crate) fn named(accounts: &[PageAccount], email: &str, session: &str) -> bool {
    accounts.iter().any(|p| p.email.eq_ignore_ascii_case(email.trim()) && p.session == session.trim())
}

/// What a server that serves MailCraft itself, to somebody it has signed in, says in the page:
/// `<meta name="mailcraft-host" content='{"email", "session", "token", "signOut", "assistant"}'>`. (Its policy
/// may then refuse every script but the app's own.)
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct HostTold {
    pub(crate) email: String,
    pub(crate) session: String,
    /// What the account's requests go with, as a bearer token.
    pub(crate) token: String,
    /// Where signing out is, beside the page.
    pub(crate) sign_out: Option<String>,
    /// Where the server's own assistant is, when it has one.
    pub(crate) assistant: Option<String>,
    /// What the server keeps as this person's signature, when it keeps any.
    pub(crate) signature: Option<Signed>,
}

/// A signature the server keeps, or that it has none now (`html` empty).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Signed {
    pub(crate) html: String,
    pub(crate) text: String,
    /// The company's: it is what every message starts with, whatever was chosen here.
    pub(crate) company: bool,
}

/// The name the server's signature has in File › Signatures.
pub(crate) const SIGNED: &str = "Webmail";

/// The commands that bring the signature `SIGNED` in step with the server's. `there`: whether the
/// mailbox has it already; `unset`: whether the account's defaults name no signature it has.
pub(crate) fn sign_steps(s: &Signed, account: u64, there: bool, unset: bool) -> Vec<(&'static str, serde_json::Value)> {
    use serde_json::json;
    if s.html.is_empty() {
        return if there { vec![("signature.remove", json!({"name": SIGNED}))] } else { Vec::new() };
    }
    let mut steps = vec![("signature.set", json!({"name": SIGNED, "text": s.text})), ("signature.html", json!({"name": SIGNED, "html": s.html}))];
    // (The first time it is chosen; after that a person who chose another here keeps it.)
    if s.company || !there || unset {
        steps.push(("signature.defaults", json!({"account": account, "new": SIGNED, "reply": SIGNED})));
    }
    steps
}

/// Read what the page says; `None` when it isn't all there. The way out is a plain name beside
/// the page, never an address elsewhere.
pub(crate) fn host_told(text: &str) -> Option<HostTold> {
    let told: serde_json::Value = serde_json::from_str(text).ok()?;
    let field = |name: &str| told.get(name).and_then(serde_json::Value::as_str).map(str::trim).filter(|text| !text.is_empty());
    let plain = |name: &&str| name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
    Some(HostTold {
        email: field("email")?.to_string(),
        session: field("session")?.to_string(),
        token: field("token")?.to_string(),
        assistant: field("assistant").filter(|p| *p == "m/ask").map(str::to_string),
        sign_out: field("signOut").filter(plain).map(str::to_string),
        signature: told.get("signature").filter(|s| s.is_object()).map(|s| {
            let text = |name: &str| s.get(name).and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
            Signed { html: text("html"), text: text("text"), company: s.get("company").and_then(serde_json::Value::as_bool).unwrap_or(false) }
        }),
    })
}

/// The assistant's page about the message `id`, or about none: only a name such as the server gives.
pub(crate) fn assistant_address(page: &str, id: &str) -> String {
    let plain = !id.is_empty() && id.len() <= 100 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    format!("{page}?about={}", if plain { id } else { "" })
}

/// What a run does with the secret at hand now.
#[derive(Debug)]
pub(crate) enum Next {
    /// It goes, with this secret.
    Go(String),
    /// It ends as the server answered the try before: with that try's last piece.
    End(Box<JmapMailResult>),
    /// It ends with no secret to go with.
    NoSecret,
}

/// What a run does once it has `fresh`, the secret at hand now (the one typed, or the page's),
/// after the server turned down `turned_down`, the one the try before went with, and that try's
/// last piece. Only a secret the server hasn't turned down goes.
pub(crate) fn next(fresh: Option<String>, turned_down: Option<(String, JmapMailResult)>) -> Next {
    match (fresh, turned_down) {
        // The page has nothing newer.
        (Some(secret), Some((before, last))) if secret == before => Next::End(Box::new(last)),
        (None, Some((_, last))) => Next::End(Box::new(last)),
        (None, None) => Next::NoSecret,
        (Some(secret), _) => Next::Go(secret),
    }
}

/// Whether a run that ended with `last` goes again: once, when the server turned down the page's
/// credential (`held`), so that the page can hand over a renewed one. One the owner typed is asked
/// for again by the window.
pub(crate) fn again(last: &JmapMailResult, held: bool, tried_again: bool) -> bool {
    last.auth_refused && held && !tried_again
}

/// The last piece of a run stopped before it read anything: while the page was asked for the
/// credential, or while signing in (the exchange called off).
pub(crate) fn stopped(request: &JmapMailRequest) -> JmapMailResult {
    JmapMailResult { account: request.account, email: request.email.clone(), session: request.session.clone(), stopped: true, ..Default::default() }
}

/// The longest a picture may take, in milliseconds, the page's answer and every exchange included: less than the
/// window waits, which has to hear what the server says of the account.
pub(crate) const PICTURE_MS: i32 = 50_000;

/// What a picture that the account's server didn't hand over is to the owner (#1524). Nothing the server
/// said goes on.
pub(crate) fn no_picture(failure: &Failure) -> NoPicture {
    let error = failure.error();
    match error {
        Error::CredentialsRefused if matches!(failure, Failure::Picture(_)) => NoPicture::Denied,
        Error::CredentialsRefused => NoPicture::Refused,
        Error::Busy { .. } => NoPicture::Busy(busy_seconds(error)),
        Error::Unusable(Unusable::BodyTooLarge) => NoPicture::TooLarge,
        Error::Transport(TransportError::RedirectRefused) => NoPicture::Failed,
        Error::Transport(_) => NoPicture::Unreachable,
        _ => NoPicture::Failed,
    }
}

/// What is said, in place of the client's line, of a connection that failed because the server
/// sent it on: a page sees no redirect's target, so it follows none, the one a server may answer
/// its `/.well-known/jmap` with (RFC 8620 §2.2) included. `None` for any other failure.
pub(crate) fn redirect_line(error: &Error, downloading: bool) -> Option<&'static str> {
    if !matches!(error, Error::Transport(TransportError::RedirectRefused)) {
        return None;
    }
    Some(if downloading {
        "Couldn't download the messages from the server: it sent the request on to another address, which MailCraft in a browser can't follow. \
         Give the address of the JMAP session itself, not the server's name or its /.well-known/jmap."
    } else {
        "Couldn't reach the server: it sent the request on to another address, which MailCraft in a browser can't follow. \
         Give the address of the JMAP session itself, not the server's name or its /.well-known/jmap."
    })
}

// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! `EmailSubmission/set`: a message handed to the SMTP server of this machine, signed in as the
//! person whose session it is, and from their own address alone.

use mailcraft_proto::ProtoError;
use mailcraft_proto::smtp::Smtp;
use serde_json::{Map, Value, json};

use crate::api::{ACCOUNT, Done, Fault, Work, now, object, or_null, set_error};
use crate::imap::dial;
use crate::mail;

/// The most people one message goes to.
const MAX_TO: usize = 500;
/// How the gateway names itself to the server: this machine.
const NAME: &str = "[127.0.0.1]";

/// Whether `t` may be an address on a line of the protocol.
fn is_address(t: &str) -> bool {
    t.len() <= 320
        && t.split_once('@').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
        && !t.chars().any(|c| c.is_whitespace() || c.is_control() || "<>".contains(c))
}

/// The message as it goes out: without its `Bcc` (RFC 8621 §7.5), which would tell everybody who
/// was written to unseen. The copy that is kept has it.
pub fn without_bcc(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    let mut hidden = false;
    while !rest.is_empty() {
        let end = rest.iter().position(|b| *b == b'\n').map_or(rest.len(), |at| at + 1);
        let (line, after) = rest.split_at(end);
        if matches!(line, b"\n" | b"\r\n") {
            break;
        }
        // (A folded line belongs to the field before it.)
        if !matches!(line.first(), Some(b' ' | b'\t')) {
            let name = line.split(|b| *b == b':').next().unwrap_or_default().trim_ascii_end();
            hidden = name.eq_ignore_ascii_case(b"bcc") || name.eq_ignore_ascii_case(b"resent-bcc");
        }
        if !hidden {
            out.extend_from_slice(line);
        }
        rest = after;
    }
    out.extend_from_slice(rest);
    out
}

pub fn submission_set(w: &mut Work, args: &Map<String, Value>) -> Done {
    let (mut created, mut not_created) = (Map::new(), Map::new());
    let mut patches = Map::new();
    let after = object(args, "onSuccessUpdateEmail")?;
    for (key, one) in object(args, "create")? {
        match submit(w, &one) {
            Ok(email) => {
                if let Some(patch) = after.get(&format!("#{key}")) {
                    patches.insert(email, patch.clone());
                }
                created.insert(key.clone(), json!({"id": format!("s{}", now().replace('-', "x")), "undoStatus": "final"}));
            }
            Err(No::Refused(e)) => drop(not_created.insert(key, e)),
            Err(No::Fault(f)) => return Err(f),
        }
    }
    let state = now();
    let out = json!({"accountId": ACCOUNT, "oldState": state, "newState": now(), "created": or_null(created), "notCreated": or_null(not_created)});
    if !patches.is_empty() {
        let args = Map::from_iter([("accountId".to_string(), json!(ACCOUNT)), ("update".to_string(), Value::Object(patches.clone()))]);
        // (The message has gone, whatever comes of its marks.)
        let done = mail::email_set(w, &args).unwrap_or_else(|_| {
            let not: Map<String, Value> = patches.into_iter().map(|(k, _)| (k, set_error("serverFail", "the mail server doesn't answer"))).collect();
            json!({"accountId": ACCOUNT, "oldState": state, "newState": state, "updated": null, "notUpdated": not})
        });
        w.more.push(("Email/set", done));
    }
    Ok(out)
}

enum No {
    /// This message, for the reason of a `SetError`.
    Refused(Value),
    Fault(Fault),
}

impl From<crate::imap::Trouble> for No {
    fn from(t: crate::imap::Trouble) -> No {
        No::Fault(t.into())
    }
}

/// Send one message: the name of the email that was sent.
fn submit(w: &mut Work, one: &Value) -> Result<String, No> {
    let no = |kind: &str, why: &str| No::Refused(set_error(kind, why));
    let named = one["emailId"].as_str().unwrap_or_default();
    let id = named.strip_prefix('#').and_then(|k| w.made.get(k)).map_or(named, String::as_str).to_string();
    let from = one["envelope"]["mailFrom"]["email"].as_str().unwrap_or(&w.session.email);
    if !from.eq_ignore_ascii_case(&w.session.email) {
        return Err(no("forbiddenMailFrom", "mail is sent from your own address"));
    }
    let bytes = mail::blob(w.desk, w.session, &id)?.ok_or_else(|| no("invalidProperties", "no such message"))?;
    let m = mailcraft_mime::parse(&bytes);
    if !m.from.email.trim().eq_ignore_ascii_case(&w.session.email) {
        return Err(no("forbiddenFrom", "mail is sent from your own address"));
    }
    let to: Vec<String> = match one["envelope"]["rcptTo"].as_array() {
        Some(l) => l.iter().map(|r| r["email"].as_str().unwrap_or_default().trim().to_string()).collect(),
        None => m.to.iter().chain(&m.cc).chain(&m.bcc).map(|a| a.email.clone()).collect(),
    };
    if to.is_empty() {
        return Err(no("noRecipients", "nobody to send it to"));
    }
    if to.len() > MAX_TO {
        return Err(No::Refused(json!({"type": "tooManyRecipients", "maxRecipients": MAX_TO})));
    }
    if let Some(bad) = to.iter().find(|a| !is_address(a)) {
        return Err(No::Refused(json!({"type": "invalidRecipients", "invalidRecipients": [bad]})));
    }
    let to: Vec<&str> = to.iter().map(String::as_str).collect();
    // Nothing has gone while any of this fails: the message waits, or is held with the reason.
    let trouble = |e: ProtoError| match e {
        ProtoError::Rejected(_) | ProtoError::Auth(_) | ProtoError::NotSignedIn(_) => no("forbiddenToSend", &said(&e)),
        _ => No::Fault(Fault::Method("serverUnavailable", "the mail server doesn't take mail now".into())),
    };
    let mut smtp = Smtp::connect(dial(w.smtp)?).map_err(trouble)?;
    smtp.hello(NAME).map_err(trouble)?;
    smtp.auth(&w.session.email, w.session.password.as_str()).map_err(trouble)?;
    match smtp.send(&w.session.email, &to, &without_bcc(&bytes)) {
        Ok(()) => {}
        // It was handed over and no answer came: it may be on its way, and is never sent again.
        Err(_) if smtp.may_have_gone() => return Err(No::Fault(Fault::Method("serverPartialFail", "the message may have been sent".into()))),
        Err(e) => return Err(trouble(e)),
    }
    let _ = smtp.quit();
    Ok(id)
}

fn said(e: &ProtoError) -> String {
    e.to_string().chars().filter(|c| !c.is_control()).take(300).collect()
}

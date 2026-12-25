// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The JMAP side (RFC 8620, RFC 8621): the session, a request of method calls, back-references,
//! and which method does what. The part of the standard MailCraft's browser app uses.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use crate::gateway::{MAX_UPLOAD, Response, troubled};
use crate::imap::{Desk, Trouble};
use crate::sessions::Session;
use crate::{mail, send};

pub const ACCOUNT: &str = "a";
const CORE: &str = "urn:ietf:params:jmap:core";
const MAIL: &str = "urn:ietf:params:jmap:mail";
const SUBMISSION: &str = "urn:ietf:params:jmap:submission";

pub const MAX_CALLS: usize = 16;
/// The most messages one call asks for, or changes.
pub const MAX_OBJECTS: usize = 500;
/// The furthest a back-reference goes into an answer.
const MAX_DEPTH: usize = 8;

/// Why one method call was not done: its error type (RFC 8620 §3.6.2), and in words.
#[derive(Debug)]
pub enum Fault {
    Method(&'static str, String),
    /// Trouble with the mail server that is not this call's alone.
    Server(Trouble),
}

impl From<Trouble> for Fault {
    fn from(t: Trouble) -> Fault {
        match t {
            Trouble::Said(why) => Fault::Method("serverFail", why),
            other => Fault::Server(other),
        }
    }
}

pub type Done = Result<Value, Fault>;

pub fn invalid(why: &str) -> Fault {
    Fault::Method("invalidArguments", why.to_string())
}

/// One request's work: the desk, whose it is, and what it made so far.
pub struct Work<'a> {
    pub desk: &'a mut Desk,
    pub session: &'a Session,
    pub smtp: u16,
    /// Creation ids of this request, and what they became.
    pub made: HashMap<String, String>,
    /// Answers a call gives besides its own.
    pub more: Vec<(&'static str, Value)>,
}

pub fn session(email: &str) -> Value {
    json!({
        "capabilities": {
            CORE: {
                "maxSizeUpload": MAX_UPLOAD, "maxConcurrentUpload": 2, "maxSizeRequest": 4 << 20, "maxConcurrentRequests": 4,
                "maxCallsInRequest": MAX_CALLS, "maxObjectsInGet": MAX_OBJECTS, "maxObjectsInSet": MAX_OBJECTS, "collationAlgorithms": []
            },
            MAIL: {}, SUBMISSION: {}
        },
        "accounts": {ACCOUNT: {
            "name": email, "isPersonal": true, "isReadOnly": false,
            "accountCapabilities": {
                MAIL: {
                    "maxMailboxesPerEmail": 1, "maxMailboxDepth": null, "maxSizeMailboxName": 200, "maxSizeAttachmentsPerEmail": MAX_UPLOAD,
                    "emailQuerySortOptions": ["receivedAt"], "mayCreateTopLevelMailbox": false
                },
                SUBMISSION: {"maxDelayedSend": 0, "submissionExtensions": {}}
            }
        }},
        "primaryAccounts": {MAIL: ACCOUNT, SUBMISSION: ACCOUNT},
        "username": email,
        "apiUrl": "/jmap/api",
        "downloadUrl": "/jmap/download/{accountId}/{blobId}/{name}?type={type}",
        "uploadUrl": "/jmap/upload/{accountId}/",
        "eventSourceUrl": "",
        "state": "1"
    })
}

impl<'a> Work<'a> {
    pub fn new(desk: &'a mut Desk, session: &'a Session, smtp: u16) -> Work<'a> {
        Work { desk, session, smtp, made: HashMap::new(), more: Vec::new() }
    }
}

pub fn call(desk: &mut Desk, session: &Session, smtp: u16, body: &[u8]) -> Response {
    let problem = |kind: &str, why: &str| Response::problem(400, &format!("urn:ietf:params:jmap:error:{kind}"), why);
    let Ok(request) = serde_json::from_slice::<Value>(body) else { return problem("notJSON", "the body isn't JSON") };
    let (Some(using), Some(calls)) = (request["using"].as_array(), request["methodCalls"].as_array()) else {
        return problem("notRequest", "`using` and `methodCalls` are lists");
    };
    if calls.len() > MAX_CALLS {
        return problem("limit", "maxCallsInRequest");
    }
    if using.iter().any(|u| !matches!(u.as_str(), Some(CORE | MAIL | SUBMISSION))) {
        return problem("unknownCapability", "a capability this server hasn't");
    }
    let mut work = Work { desk, session, smtp, made: HashMap::new(), more: Vec::new() };
    let mut answers: Vec<Value> = Vec::new();
    for one in calls {
        let (Some(name), Some(args), Some(id)) = (one[0].as_str(), one[1].as_object(), one[2].as_str()) else {
            return problem("notRequest", "a call is a name, its arguments and an id");
        };
        let done = arguments(args, &answers).and_then(|args| method(&mut work, name, &args));
        match done {
            Ok(v) => answers.push(json!([name, v, id])),
            Err(Fault::Method(kind, why)) => answers.push(json!(["error", {"type": kind, "description": why}, id])),
            // (Trouble in the middle of a request that changed something: what was done is said.)
            Err(Fault::Server(t)) if answers.is_empty() => return troubled(&t),
            Err(Fault::Server(_)) => {
                answers.push(json!(["error", {"type": "serverUnavailable", "description": "the mail server doesn't answer"}, id]))
            }
        }
        answers.extend(work.more.drain(..).map(|(name, v)| json!([name, v, id])));
    }
    Response::json(200, &json!({"methodResponses": answers, "createdIds": work.made, "sessionState": "1"}))
}

fn method(w: &mut Work, name: &str, args: &Map<String, Value>) -> Done {
    if name == "Core/echo" {
        return Ok(Value::Object(args.clone()));
    }
    if args.get("accountId").and_then(Value::as_str) != Some(ACCOUNT) {
        return Err(Fault::Method("accountNotFound", "no such account".into()));
    }
    match name {
        "Mailbox/get" => mail::mailbox_get(w, args),
        "Mailbox/set" => mailbox_set(args),
        "Email/query" => mail::email_query(w, args),
        "Email/get" => mail::email_get(w, args),
        "Email/set" => mail::email_set(w, args),
        "Email/import" => mail::email_import(w, args),
        "Identity/get" => Ok(json!({"accountId": ACCOUNT, "state": "1", "notFound": [], "list": [{
            "id": "i", "name": "", "email": w.session.email, "replyTo": null, "bcc": null, "textSignature": "", "htmlSignature": "", "mayDelete": false
        }]})),
        "EmailSubmission/set" => send::submission_set(w, args),
        _ => Err(Fault::Method("unknownMethod", "no such method here".into())),
    }
}

/// The mailboxes aren't changed from here: every change is refused, each by its name.
fn mailbox_set(args: &Map<String, Value>) -> Done {
    let no = |what: &str| -> Value {
        let names: Vec<String> = match args.get(what) {
            Some(Value::Object(m)) => m.keys().take(MAX_OBJECTS).cloned().collect(),
            Some(Value::Array(l)) => l.iter().filter_map(Value::as_str).take(MAX_OBJECTS).map(str::to_string).collect(),
            _ => Vec::new(),
        };
        names.into_iter().map(|n| (n, json!({"type": "forbidden", "description": "mailboxes can't be changed here"}))).collect::<Map<_, _>>().into()
    };
    let state = now();
    Ok(json!({"accountId": ACCOUNT, "oldState": state, "newState": state,
        "notCreated": no("create"), "notUpdated": no("update"), "notDestroyed": no("destroy")}))
}

/// A state that is never said to be the same as another: no client goes by what it had.
pub fn now() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    format!("{}-{}", mailcraft_time::now(), COUNT.fetch_add(1, Ordering::Relaxed))
}

/// The arguments with each `#name` put in from an earlier answer (RFC 8620 §3.7).
fn arguments(args: &Map<String, Value>, done: &[Value]) -> Result<Map<String, Value>, Fault> {
    let bad = || Fault::Method("invalidResultReference", "it names no part of an earlier answer".into());
    let mut out = Map::new();
    for (key, value) in args {
        let Some(name) = key.strip_prefix('#') else {
            out.insert(key.clone(), value.clone());
            continue;
        };
        if args.contains_key(name) {
            return Err(invalid("an argument is given by value and by reference"));
        }
        let text = |k: &str| value[k].as_str().ok_or_else(bad);
        let (of, method, path) = (text("resultOf")?, text("name")?, text("path")?);
        let earlier = done.iter().find(|a| a[2] == of && a[0] == method).ok_or_else(bad)?;
        let steps: Vec<String> = path.strip_prefix('/').ok_or_else(bad)?.split('/').map(|s| s.replace("~1", "/").replace("~0", "~")).collect();
        if steps.len() > MAX_DEPTH {
            return Err(bad());
        }
        out.insert(name.to_string(), walk(&earlier[1], &steps).ok_or_else(bad)?);
    }
    Ok(out)
}

fn walk(v: &Value, steps: &[String]) -> Option<Value> {
    let Some((step, rest)) = steps.split_first() else { return Some(v.clone()) };
    match v {
        Value::Array(items) if step == "*" => {
            let mut all = Vec::new();
            for item in items {
                match walk(item, rest)? {
                    Value::Array(inner) => all.extend(inner),
                    other => all.push(other),
                }
            }
            Some(Value::Array(all))
        }
        Value::Array(items) => walk(items.get(step.parse::<usize>().ok()?)?, rest),
        Value::Object(m) => walk(m.get(step)?, rest),
        _ => None,
    }
}

/// A list of ids, no longer than a call takes; `None` when it isn't given.
pub fn ids(args: &Map<String, Value>, name: &str) -> Result<Option<Vec<String>>, Fault> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(l)) if l.len() > MAX_OBJECTS => Err(Fault::Method("requestTooLarge", "too many at once".into())),
        Some(Value::Array(l)) => {
            l.iter().map(|v| v.as_str().map(str::to_string)).collect::<Option<Vec<_>>>().map(Some).ok_or_else(|| invalid("ids are text"))
        }
        Some(_) => Err(invalid("ids are a list")),
    }
}

/// An object argument, no larger than a call takes; empty when it isn't given.
pub fn object(args: &Map<String, Value>, name: &str) -> Result<Map<String, Value>, Fault> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(Map::new()),
        Some(Value::Object(m)) if m.len() > MAX_OBJECTS => Err(Fault::Method("requestTooLarge", "too many at once".into())),
        Some(Value::Object(m)) => Ok(m.clone()),
        Some(_) => Err(invalid("not an object")),
    }
}

pub fn set_error(kind: &str, why: &str) -> Value {
    json!({"type": kind, "description": why})
}

/// A map of an answer, or null when there is nothing in it.
pub fn or_null(m: Map<String, Value>) -> Value {
    if m.is_empty() { Value::Null } else { Value::Object(m) }
}

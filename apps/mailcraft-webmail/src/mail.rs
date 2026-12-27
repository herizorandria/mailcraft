// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Mailboxes and messages: what JMAP asks of them, done over IMAP.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use mailcraft_proto::imap::{Selected, uid_sets};
use mailcraft_time::{Date, DateTime};
use serde_json::{Map, Value, json};

use crate::api::{ACCOUNT, Done, Fault, Work, ids, invalid, now, object, or_null, set_error};
use crate::imap::{Desk, Folder, Known, Trouble, email_id, folders, place};
use crate::sessions::Session;

/// How much of a message is read for a list: its header, and enough of its text for a preview.
const START: u32 = 64 * 1024;
const PREVIEW: usize = 256;
/// The most header fields of a message that are passed on, and the most of one.
const MAX_FIELDS: usize = 400;

fn refresh(desk: &mut Desk, s: &Session) -> Result<(), Trouble> {
    let list = desk.with(&s.email, s.password.as_str(), true, &mut |l| l.list())?;
    desk.folders = folders(&list);
    Ok(())
}

fn folder(desk: &mut Desk, s: &Session, id: &str) -> Result<Option<Folder>, Trouble> {
    if !desk.folders.iter().any(|f| f.id == id) {
        refresh(desk, s)?;
    }
    Ok(desk.folders.iter().find(|f| f.id == id).cloned())
}

pub fn mailbox_get(w: &mut Work, args: &Map<String, Value>) -> Done {
    let s = w.session;
    refresh(w.desk, s)?;
    let asked = ids(args, "ids")?;
    let list: Vec<Folder> = w.desk.folders.iter().filter(|f| asked.as_ref().is_none_or(|a| a.contains(&f.id))).cloned().collect();
    let raws: Vec<&str> = list.iter().map(|f| f.raw.as_str()).collect();
    let counts = w.desk.with(&s.email, s.password.as_str(), true, &mut |l| l.status_many(&raws))?;
    let rows: Vec<Value> = list
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let n = counts.get(i).copied().flatten().unwrap_or_default();
            let may = json!({"mayReadItems": true, "mayAddItems": true, "mayRemoveItems": true, "maySetSeen": true, "maySetKeywords": true,
                "mayCreateChild": false, "mayRename": false, "mayDelete": false, "maySubmit": true});
            json!({"id": f.id, "name": f.name, "parentId": f.parent, "role": f.role, "sortOrder": i, "totalEmails": n.messages,
                "unreadEmails": n.unseen, "totalThreads": n.messages, "unreadThreads": n.unseen, "myRights": may, "isSubscribed": true})
        })
        .collect();
    let missing: Vec<&String> = asked.iter().flatten().filter(|id| !list.iter().any(|f| f.id == **id)).collect();
    Ok(json!({"accountId": ACCOUNT, "state": now(), "list": rows, "notFound": missing}))
}

/// The instant of an INTERNALDATE: `17-Jul-1996 02:44:25 -0700`.
pub fn internal_date(text: &str) -> Option<i64> {
    let mut parts = text.split_whitespace();
    let (date, time, zone) = (parts.next()?, parts.next()?, parts.next()?);
    let mut date = date.split('-');
    let (day, month, year) = (date.next()?.parse().ok()?, mailcraft_time::parse_month(date.next()?)?, date.next()?.parse().ok()?);
    let mut time = time.split(':');
    let (hour, minute, second): (u8, u8, u8) = (time.next()?.parse().ok()?, time.next()?.parse().ok()?, time.next()?.parse().ok()?);
    let sign = if zone.starts_with('-') { -1 } else { 1 };
    let (hours, minutes): (i32, i32) = (zone.get(1..3)?.parse().ok()?, zone.get(3..5)?.parse().ok()?);
    if hours > 23 || minutes > 59 {
        return None;
    }
    Some(DateTime::new(Date::new(year, month, day)?, hour, minute, second.min(59))?.to_timestamp(sign * (hours * 60 + minutes)))
}

/// A `UTCDate`, to the second.
pub fn utc_date(ts: i64) -> String {
    let t = DateTime::from_timestamp(ts, 0);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", t.date.year, t.date.month, t.date.day, t.hour, t.minute, t.second)
}

/// Bring what is known of the mailbox's messages up to date with what it holds now.
fn learn(desk: &mut Desk, s: &Session, f: &Folder) -> Result<Selected, Trouble> {
    let now = desk.select(&s.email, s.password.as_str(), &f.raw, true, true)?;
    let mut known = desk.known.remove(&f.id).filter(|k| k.validity == now.uid_validity).unwrap_or_default();
    known.validity = now.uid_validity;
    let exists = usize::try_from(now.exists).unwrap_or(usize::MAX);
    let last = known.messages.keys().next_back().copied().unwrap_or(0);
    let mut read = |known: &mut Known, from: u32| -> Result<(), Trouble> {
        let all = desk.with(&s.email, s.password.as_str(), true, &mut |l| l.uid_fetch_sizes_dates(&format!("{from}:*")))?;
        known.messages.extend(all.into_iter().map(|(uid, size, date)| (uid, (size, date.as_deref().and_then(internal_date).unwrap_or(0)))));
        Ok(())
    };
    if exists > 0 && (known.messages.len() != exists || now.uid_next > last.saturating_add(1)) {
        read(&mut known, last.saturating_add(1))?;
    }
    // More or fewer than there are: some went, so all is read again. The same number says nothing
    // went, as what came is read.
    if known.messages.len() != exists {
        known.messages.clear();
        if exists > 0 {
            read(&mut known, 1)?;
        }
    }
    desk.known.insert(f.id.clone(), known);
    Ok(now)
}

pub fn email_query(w: &mut Work, args: &Map<String, Value>) -> Done {
    let filter = args.get("filter").and_then(Value::as_object);
    let known = |f: &Map<String, Value>| f.iter().all(|(k, v)| k == "inMailbox" || k == "text" || (k == "notKeyword" && v == "$seen"));
    let inside = filter.filter(|f| known(f)).and_then(|f| f.get("inMailbox")).and_then(Value::as_str);
    let words = filter.and_then(|f| f.get("text")).and_then(Value::as_str);
    let Some(inside) = inside else { return Err(Fault::Method("unsupportedFilter", "one mailbox is listed".into())) };
    let mut oldest_first = true;
    match args.get("sort") {
        None | Some(Value::Null) => oldest_first = false,
        Some(Value::Array(by)) => {
            let first = by.first().filter(|c| by.len() == 1 && c["property"] == "receivedAt");
            let Some(first) = first else { return Err(Fault::Method("unsupportedSort", "messages are sorted by receivedAt".into())) };
            if first["isAscending"] == false {
                oldest_first = false;
            }
        }
        Some(_) => return Err(invalid("sort is a list")),
    }
    let position = args.get("position").and_then(Value::as_i64).unwrap_or(0);
    let limit = args.get("limit").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(500).min(500);
    let Some(f) = folder(w.desk, w.session, inside)? else { return Err(invalid("no such mailbox")) };
    let now_open = learn(w.desk, w.session, &f)?;
    let mut all: Vec<(i64, u32)> =
        w.desk.known.get(&f.id).map(|k| k.messages.iter().map(|(uid, (_, date))| (*date, *uid)).collect()).unwrap_or_default();
    if let Some(words) = words {
        let found = w.desk.with(&w.session.email, w.session.password.as_str(), true, &mut |l| l.uid_search_text(words))?;
        all.retain(|(_, uid)| found.binary_search(uid).is_ok());
    }
    if filter.is_some_and(|f| f.contains_key("notKeyword")) {
        let unseen = w.desk.with(&w.session.email, w.session.password.as_str(), true, &mut |l| l.uid_search_unseen())?;
        all.retain(|(_, uid)| unseen.binary_search(uid).is_ok());
    }
    all.sort_unstable();
    if !oldest_first {
        all.reverse();
    }
    let from = if position < 0 {
        all.len().saturating_sub(usize::try_from(position.unsigned_abs()).unwrap_or(usize::MAX))
    } else {
        usize::try_from(position).unwrap_or(usize::MAX).min(all.len())
    };
    let ids: Vec<String> = all.iter().skip(from).take(limit).map(|(_, uid)| email_id(&f.id, now_open.uid_validity, *uid)).collect();
    let mut out = json!({"accountId": ACCOUNT, "queryState": now(), "canCalculateChanges": false, "position": from, "ids": ids, "limit": limit});
    if args.get("calculateTotal") == Some(&Value::Bool(true)) {
        out["total"] = json!(all.len());
    }
    Ok(out)
}

fn keyword(flag: &str) -> Option<String> {
    Some(match flag.to_ascii_lowercase().as_str() {
        "\\seen" => "$seen".into(),
        "\\flagged" => "$flagged".into(),
        "\\answered" => "$answered".into(),
        "\\draft" => "$draft".into(),
        other if other.starts_with('\\') => return None,
        other => other.to_string(),
    })
}

/// The IMAP flag of a keyword, when it may be one.
fn flag(keyword: &str) -> Option<String> {
    let k = keyword.to_ascii_lowercase();
    Some(match k.as_str() {
        "$seen" => "\\Seen".into(),
        "$flagged" => "\\Flagged".into(),
        "$answered" => "\\Answered".into(),
        "$draft" => "\\Draft".into(),
        "$forwarded" => "$Forwarded".into(),
        _ if !k.is_empty() && k.len() <= 100 && k.bytes().all(|b| (0x21..=0x7e).contains(&b) && !b"(){]%*\"\\".contains(&b)) => k,
        _ => return None,
    })
}

fn keywords<S: AsRef<str>>(flags: &[S]) -> Value {
    flags.iter().filter_map(|f| keyword(f.as_ref())).map(|k| (k, Value::Bool(true))).collect::<Map<_, _>>().into()
}

/// The header's fields as they came, folds and all (RFC 8621 §4.1.2.1).
pub fn fields(start: &[u8]) -> Vec<(String, String)> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    for line in start.split_inclusive(|b| *b == b'\n') {
        let bare = line.strip_suffix(b"\n").unwrap_or(line);
        let bare = bare.strip_suffix(b"\r").unwrap_or(bare);
        if bare.is_empty() {
            break;
        }
        if matches!(bare.first(), Some(b' ' | b'\t')) {
            if let Some((_, value)) = out.last_mut() {
                value.extend_from_slice(b"\r\n");
                value.extend_from_slice(bare);
            }
        } else if let Some(at) = bare.iter().position(|b| *b == b':')
            && out.len() < MAX_FIELDS
        {
            let (name, value) = bare.split_at(at);
            out.push((String::from_utf8_lossy(name).trim_end().to_string(), value.get(1..).unwrap_or_default().to_vec()));
        }
    }
    out.into_iter().map(|(name, value)| (name, String::from_utf8_lossy(&value).replace('\0', ""))).collect()
}

/// The conversation of a message: that of the first message it goes back to.
fn thread(m: &mailcraft_mime::Message, id: &str) -> String {
    let first = m.references.first().map(String::as_str).filter(|r| !r.is_empty()).or(Some(m.in_reply_to.as_str()).filter(|r| !r.is_empty()));
    let root = first.or(Some(m.message_id.as_str()).filter(|r| !r.is_empty())).unwrap_or(id);
    format!("t{}", crate::sessions::digest(root.as_bytes()).get(..24).unwrap_or_default())
}

/// The names of messages by mailbox, each mailbox with its UIDVALIDITY; what is none is left out.
fn sorted(asked: &[String]) -> BTreeMap<(String, u32), Vec<u32>> {
    let mut out: BTreeMap<(String, u32), Vec<u32>> = BTreeMap::new();
    for (folder, validity, uid) in asked.iter().filter_map(|id| place(id)) {
        out.entry((folder, validity)).or_default().push(uid);
    }
    for uids in out.values_mut() {
        uids.sort_unstable();
        uids.dedup();
    }
    out
}

/// The flags of those of `uids` that are there, in the mailbox that is open.
fn flags_of(desk: &mut Desk, s: &Session, uids: &[u32]) -> Result<HashMap<u32, Vec<String>>, Trouble> {
    let mut out = HashMap::new();
    for (set, _) in uid_sets(uids) {
        let some = desk.with(&s.email, s.password.as_str(), true, &mut |l| l.uid_fetch_flags(&set))?;
        out.extend(some.into_iter().map(|f| (f.uid, f.flags)));
    }
    Ok(out)
}

pub fn email_get(w: &mut Work, args: &Map<String, Value>) -> Done {
    const HAS: [&str; 10] = ["id", "blobId", "threadId", "mailboxIds", "keywords", "size", "receivedAt", "hasAttachment", "preview", "headers"];
    let Some(asked) = ids(args, "ids")? else { return Err(Fault::Method("requestTooLarge", "name the messages".into())) };
    let wanted: Vec<String> = match args.get("properties") {
        None | Some(Value::Null) => HAS.iter().map(|p| p.to_string()).collect(),
        Some(Value::Array(l)) => l.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        Some(_) => return Err(invalid("properties is a list")),
    };
    if let Some(other) = wanted.iter().find(|p| !HAS.contains(&p.as_str())) {
        return Err(invalid(&format!("no property {}", other.chars().take(40).collect::<String>())));
    }
    let any = |names: &[&str]| wanted.iter().any(|p| names.contains(&p.as_str()));
    let (deep, known) = (any(&["threadId", "hasAttachment", "preview", "headers"]), any(&["size", "receivedAt"]));
    let s = w.session;
    let mut found: HashMap<String, Value> = HashMap::new();
    for ((folder_id, validity), uids) in sorted(&asked) {
        let Some(f) = folder(w.desk, s, &folder_id)? else { continue };
        if w.desk.select(&s.email, s.password.as_str(), &f.raw, true, false)?.uid_validity != validity {
            continue;
        }
        let mut about: HashMap<u32, (u64, i64)> = HashMap::new();
        if known {
            let have = w.desk.known.get(&f.id).filter(|k| k.validity == validity);
            about.extend(uids.iter().filter_map(|u| Some((*u, *have?.messages.get(u)?))));
            let rest: Vec<u32> = uids.iter().filter(|u| !about.contains_key(u)).copied().collect();
            for (set, _) in uid_sets(&rest) {
                let some = w.desk.with(&s.email, s.password.as_str(), true, &mut |l| l.uid_fetch_sizes_dates(&set))?;
                about.extend(some.into_iter().map(|(u, size, date)| (u, (size, date.as_deref().and_then(internal_date).unwrap_or(0)))));
            }
        }
        let flags = flags_of(w.desk, s, &uids)?;
        for uid in uids {
            let Some(flags) = flags.get(&uid) else { continue };
            let id = email_id(&f.id, validity, uid);
            let (size, date) = about.get(&uid).copied().unwrap_or_default();
            let mut all = json!({"id": id, "blobId": id, "mailboxIds": {f.id.as_str(): true}, "keywords": keywords(flags),
                "size": size, "receivedAt": utc_date(date)});
            if deep {
                let start = w.desk.with(&s.email, s.password.as_str(), true, &mut |l| l.uid_fetch_start(uid, START))?;
                let Some(start) = start.and_then(|f| f.body) else { continue };
                let m = mailcraft_mime::parse(&start);
                let head = fields(&start);
                // (A file past what was read isn't seen: a message cut there that is made of several says so.)
                let cut = start.len() >= START as usize;
                let mixed = || head.iter().any(|(k, v)| k.eq_ignore_ascii_case("content-type") && v.to_ascii_lowercase().contains("multipart/mixed"));
                all["hasAttachment"] = json!(m.attachments.iter().any(|a| !a.inline) || (cut && mixed()));
                let text: String = m.body.text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(PREVIEW).collect();
                all["preview"] = json!(text);
                all["threadId"] = json!(thread(&m, &id));
                all["headers"] = head.into_iter().map(|(name, value)| json!({"name": name, "value": value})).collect();
            }
            if let Some(o) = all.as_object_mut() {
                o.retain(|k, _| k == "id" || wanted.contains(k));
            }
            found.insert(id, all);
        }
    }
    let missing: BTreeSet<&String> = asked.iter().filter(|id| !found.contains_key(*id)).collect();
    let missing = json!(missing);
    let list: Vec<Value> = asked.iter().filter_map(|id| found.remove(id)).collect();
    Ok(json!({"accountId": ACCOUNT, "state": now(), "list": list, "notFound": missing}))
}

/// The octets of a message, or of what was uploaded.
pub fn blob(desk: &mut Desk, s: &Session, id: &str) -> Result<Option<Vec<u8>>, Trouble> {
    if let Some(bytes) = desk.uploaded(id) {
        return Ok(Some(bytes.clone()));
    }
    let Some((folder_id, validity, uid)) = place(id) else { return Ok(None) };
    let Some(f) = folder(desk, s, &folder_id)? else { return Ok(None) };
    if desk.select(&s.email, s.password.as_str(), &f.raw, true, false)?.uid_validity != validity {
        return Ok(None);
    }
    Ok(desk.with(&s.email, s.password.as_str(), true, &mut |l| l.uid_fetch_message(uid))?.and_then(|f| f.body))
}

/// What an update asks of a message.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Change {
    add: BTreeSet<String>,
    remove: BTreeSet<String>,
    /// All of the flags, in place of the ones it has.
    whole: Option<BTreeSet<String>>,
    /// The mailbox it moves to.
    to: Option<String>,
}

fn change(patch: &Value, from: &str) -> Result<Change, Value> {
    let wrong = |path: &str| json!({"type": "invalidProperties", "description": "a property that can't be changed so", "properties": [path]});
    let Some(patch) = patch.as_object() else { return Err(set_error("invalidPatch", "not an object")) };
    let mut c = Change::default();
    let mut boxes: BTreeSet<String> = BTreeSet::from([from.to_string()]);
    let on = |v: &Value| v.as_object().map(|m| m.iter().filter(|(_, v)| **v == Value::Bool(true)).map(|(k, _)| k.clone()).collect::<Vec<_>>());
    for (path, value) in patch {
        let name = |t: &str| t.replace("~1", "/").replace("~0", "~");
        match path.split_once('/') {
            None if path == "keywords" => {
                let all: Option<BTreeSet<String>> = on(value).ok_or_else(|| wrong(path))?.iter().map(|k| flag(k)).collect();
                c.whole = Some(all.ok_or_else(|| wrong(path))?);
            }
            None if path == "mailboxIds" => boxes = on(value).ok_or_else(|| wrong(path))?.into_iter().collect(),
            Some(("keywords", k)) => {
                let f = flag(&name(k)).ok_or_else(|| wrong(path))?;
                match value {
                    Value::Bool(true) => c.add.insert(f),
                    Value::Null => c.remove.insert(f),
                    _ => return Err(set_error("invalidPatch", "a keyword is set to true, or to null")),
                };
            }
            Some(("mailboxIds", id)) => match value {
                Value::Bool(true) => {
                    boxes.insert(name(id));
                }
                Value::Null => {
                    boxes.remove(&name(id));
                }
                _ => return Err(set_error("invalidPatch", "a mailbox is set to true, or to null")),
            },
            _ => return Err(wrong(path)),
        }
    }
    let mut boxes = boxes.into_iter();
    match (boxes.next(), boxes.next()) {
        (Some(one), None) => c.to = Some(one).filter(|b| b != from),
        (None, _) => return Err(wrong("mailboxIds")),
        _ => return Err(set_error("tooManyMailboxes", "a message is in one mailbox here")),
    }
    Ok(c)
}

pub fn email_set(w: &mut Work, args: &Map<String, Value>) -> Done {
    let (update, destroy) = (object(args, "update")?, ids(args, "destroy")?.unwrap_or_default());
    let (mut updated, mut not_updated, mut destroyed, mut not_destroyed) = (Map::new(), Map::new(), Vec::new(), Map::new());
    let missing = || set_error("notFound", "no such message");
    // The same change to messages of one mailbox is one command.
    let mut work: BTreeMap<(String, u32, Change), Vec<u32>> = BTreeMap::new();
    for (key, patch) in &update {
        let id = key.strip_prefix('#').and_then(|k| w.made.get(k)).unwrap_or(key);
        match place(id).map(|(f, v, uid)| (change(patch, &f), f, v, uid)) {
            None => drop(not_updated.insert(key.clone(), missing())),
            Some((Err(e), ..)) => drop(not_updated.insert(key.clone(), e)),
            Some((Ok(c), f, v, uid)) => work.entry((f, v, c)).or_default().push(uid),
        }
    }
    for ((folder_id, validity, c), mut uids) in work {
        uids.sort_unstable();
        let result = apply(w, &folder_id, validity, &c, &uids);
        let result = match result {
            Ok(r) => r,
            Err(Trouble::Said(why)) => {
                not_updated.extend(uids.iter().map(|u| (email_id(&folder_id, validity, *u), set_error("forbidden", &why))));
                continue;
            }
            Err(other) => return Err(other.into()),
        };
        for uid in uids {
            let id = email_id(&folder_id, validity, uid);
            match result.get(&uid) {
                None => drop(not_updated.insert(id, missing())),
                Some(None) => drop(updated.insert(id, Value::Null)),
                Some(Some(new)) => drop(updated.insert(id, json!({"id": new, "blobId": new}))),
            }
        }
    }
    for ((folder_id, validity), uids) in sorted(&destroy) {
        let there = remove(w, &folder_id, validity, &uids)?;
        destroyed.extend(uids.into_iter().filter(|u| there.contains(u)).map(|u| email_id(&folder_id, validity, u)));
    }
    for id in destroy.into_iter().filter(|id| !destroyed.contains(id)) {
        not_destroyed.insert(id, missing());
    }
    let created: Map<String, Value> = object(args, "create")?.into_iter().map(|(k, _)| (k, set_error("forbidden", "use Email/import"))).collect();
    let state = now();
    Ok(json!({"accountId": ACCOUNT, "oldState": state, "newState": now(), "created": null, "notCreated": or_null(created),
        "updated": or_null(updated), "notUpdated": or_null(not_updated), "destroyed": destroyed, "notDestroyed": or_null(not_destroyed)}))
}

/// Do `c` to those of `uids` that are there: each with its new name, when it moved.
fn apply(w: &mut Work, folder_id: &str, validity: u32, c: &Change, uids: &[u32]) -> Result<HashMap<u32, Option<String>>, Trouble> {
    let (s, desk) = (w.session, &mut *w.desk);
    let (email, password) = (s.email.as_str(), s.password.as_str());
    let Some(f) = folder(desk, s, folder_id)? else { return Ok(HashMap::new()) };
    let to = match &c.to {
        Some(id) => Some(folder(desk, s, id)?.ok_or_else(|| Trouble::Said("no such mailbox".into()))?),
        None => None,
    };
    if desk.select(email, password, &f.raw, false, false)?.uid_validity != validity {
        return Ok(HashMap::new());
    }
    let there = flags_of(desk, s, uids)?;
    let mut out: HashMap<u32, Option<String>> = there.keys().map(|u| (*u, None)).collect();
    let mut store = |uids: &[u32], add: bool, flags: Vec<&str>| -> Result<(), Trouble> {
        if flags.is_empty() || uids.is_empty() {
            return Ok(());
        }
        for (set, _) in uid_sets(uids) {
            desk.with(email, password, true, &mut |l| l.uid_store_set(&set, add, &flags))?;
        }
        Ok(())
    };
    let mut present: Vec<u32> = there.keys().copied().collect();
    present.sort_unstable();
    if let Some(whole) = &c.whole {
        for (uid, has) in &there {
            let gone: Vec<&str> =
                has.iter().map(String::as_str).filter(|h| keyword(h).is_some() && !whole.iter().any(|w| w.eq_ignore_ascii_case(h))).collect();
            store(&[*uid], false, gone)?;
        }
        store(&present, true, whole.iter().map(String::as_str).collect())?;
    }
    store(&present, true, c.add.iter().map(String::as_str).collect())?;
    store(&present, false, c.remove.iter().map(String::as_str).collect())?;
    if let Some(to) = to {
        for (set, part) in uid_sets(&present) {
            // (Not done twice: a move that got no answer may have been done.)
            let moved = desk.with(email, password, false, &mut |l| l.uid_move(&set, &to.raw))?;
            for (old, new) in moved.iter().flat_map(|m| &m.uids) {
                if part.contains(old) {
                    out.insert(*old, moved.as_ref().map(|m| email_id(&to.id, m.uid_validity, *new)));
                }
            }
        }
    }
    Ok(out)
}

/// Remove messages for good: those of `uids` that were there.
fn remove(w: &mut Work, folder_id: &str, validity: u32, uids: &[u32]) -> Result<Vec<u32>, Trouble> {
    let (s, desk) = (w.session, &mut *w.desk);
    let (email, password) = (s.email.as_str(), s.password.as_str());
    let Some(f) = folder(desk, s, folder_id)? else { return Ok(Vec::new()) };
    if desk.select(email, password, &f.raw, false, false)?.uid_validity != validity {
        return Ok(Vec::new());
    }
    let mut there: Vec<u32> = flags_of(desk, s, uids)?.into_keys().collect();
    there.sort_unstable();
    for (set, _) in uid_sets(&there) {
        desk.with(email, password, true, &mut |l| {
            l.uid_store_set(&set, true, &["\\Deleted"])?;
            l.uid_expunge(&set)
        })?;
    }
    Ok(there)
}

pub fn email_import(w: &mut Work, args: &Map<String, Value>) -> Done {
    let (mut created, mut not_created) = (Map::new(), Map::new());
    for (key, one) in object(args, "emails")? {
        match import(w, &one) {
            Ok(Ok((id, size))) => {
                w.made.insert(key.clone(), id.clone());
                created.insert(key, json!({"id": id, "blobId": id, "threadId": format!("t{}", id.trim_start_matches('e')), "size": size}));
            }
            Ok(Err(e)) => drop(not_created.insert(key, e)),
            Err(Trouble::Said(why)) => drop(not_created.insert(key, set_error("forbidden", &why))),
            Err(other) => return Err(other.into()),
        }
    }
    let state = now();
    Ok(json!({"accountId": ACCOUNT, "oldState": state, "newState": now(), "created": or_null(created), "notCreated": or_null(not_created)}))
}

fn import(w: &mut Work, one: &Value) -> Result<Result<(String, usize), Value>, Trouble> {
    let s = w.session;
    let wrong = |what: &str| json!({"type": "invalidProperties", "properties": [what]});
    let boxes: Vec<String> = one["mailboxIds"].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
    let [to] = boxes.as_slice() else { return Ok(Err(set_error("tooManyMailboxes", "a message is in one mailbox here"))) };
    let Some(to) = folder(w.desk, s, to)? else { return Ok(Err(wrong("mailboxIds"))) };
    let Some(bytes) = blob(w.desk, s, one["blobId"].as_str().unwrap_or_default())? else { return Ok(Err(wrong("blobId"))) };
    let flags: Option<Vec<String>> = one["keywords"].as_object().into_iter().flatten().map(|(k, _)| flag(k)).collect();
    let Some(flags) = flags else { return Ok(Err(wrong("keywords"))) };
    let flags: Vec<&str> = flags.iter().map(String::as_str).collect();
    // (Asked once: one that got no answer may have been done.)
    let at = w.desk.with(&s.email, s.password.as_str(), false, &mut |l| l.append_at(&to.raw, &flags, None, &bytes))?;
    Ok(match at {
        Some(at) => Ok((email_id(&to.id, at.uid_validity, at.uid), bytes.len())),
        None => Err(set_error("serverFail", "the mail server doesn't say where it put the message (UIDPLUS)")),
    })
}

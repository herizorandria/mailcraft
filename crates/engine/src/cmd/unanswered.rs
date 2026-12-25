// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! `mail.unanswered`: what the owner wrote that nobody has answered.

use std::collections::{HashMap, HashSet};

use mailcraft_model::{FolderKind, Message, normalize_subject};
use serde_json::{Value, json};

use super::{CmdResult, bad};
use crate::Session;

/// The most messages listed.
const MOST: usize = 50;
/// A message to more people than this is an announcement, not a question.
const MOST_PEOPLE: usize = 10;

fn days(v: &Value, key: &str, default: i64) -> Result<i64, super::CmdError> {
    match v.get(key).filter(|d| !d.is_null()) {
        None => Ok(default),
        Some(d) => d.as_i64().filter(|d| (0..=3650).contains(d)).ok_or_else(|| bad("`days` and `within` are whole numbers of days, 0 to 3650")),
    }
}

/// An address that takes no answers, by its name.
fn deaf(email: &str) -> bool {
    let name: String = email.split('@').next().unwrap_or_default().chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    ["noreply", "donotreply", "nepasrepondre", "mailerdaemon", "postmaster"].iter().any(|n| name.contains(n))
}

pub fn list(s: &mut Session, v: &Value) -> CmdResult {
    let (after, within) = (days(v, "days", 3)?, days(v, "within", 60)?);
    let now = s.now();
    let mb = &s.mailbox;
    let kinds: HashMap<_, _> = mb.folders.iter().map(|f| (f.id, f.kind)).collect();
    let mut answered: HashSet<&str> = HashSet::new();
    // When each person last wrote about each subject: some programs answer without saying to what.
    let mut wrote: HashMap<(String, String), i64> = HashMap::new();
    let mut mine: Vec<&Message> = Vec::new();
    for m in mb.messages.values().filter(|m| !m.draft) {
        let kind = kinds.get(&m.folder);
        if mb.is_owners(&m.from.email) {
            if !matches!(kind, Some(FolderKind::Drafts | FolderKind::Outbox | FolderKind::Deleted | FolderKind::Junk)) {
                mine.push(m);
            }
        } else {
            let at = wrote.entry((m.from.email.trim().to_lowercase(), normalize_subject(&m.subject))).or_insert(i64::MIN);
            *at = (*at).max(crate::list::when(m));
        }
        // The owner's own later message in the conversation stands for the earlier ones.
        answered.extend(std::iter::once(m.in_reply_to.as_str()).chain(m.references.iter().map(String::as_str)).filter(|id| !id.is_empty()));
    }
    let day = 86_400;
    let mut open: Vec<(&Message, Vec<String>)> = mine
        .into_iter()
        .filter(|m| {
            let age = now.saturating_sub(crate::list::when(m));
            age >= after.saturating_mul(day) && age <= within.saturating_mul(day)
        })
        .filter(|m| m.message_id.is_empty() || !answered.contains(m.message_id.as_str()))
        .filter(|m| m.to.len() + m.cc.len() + m.bcc.len() <= MOST_PEOPLE)
        .filter_map(|m| {
            let to: Vec<String> =
                m.to.iter().map(|a| a.email.trim().to_lowercase()).filter(|e| !e.is_empty() && !mb.is_owners(e) && !deaf(e)).collect();
            let subject = normalize_subject(&m.subject);
            let heard = to.iter().any(|e| wrote.get(&(e.clone(), subject.clone())).is_some_and(|at| *at >= crate::list::when(m)));
            (!to.is_empty() && !heard).then_some((m, to))
        })
        .collect();
    open.sort_by_key(|(m, _)| (crate::list::when(m), m.id));
    let messages: Vec<Value> = open
        .iter()
        .take(MOST)
        .map(|(m, to)| {
            json!({
                "id": m.id,
                "to": to,
                "subject": m.subject.chars().take(200).collect::<String>(),
                "date": mailcraft_time::format_iso_utc(crate::list::when(m)),
                "days": now.saturating_sub(crate::list::when(m)) / day,
            })
        })
        .collect();
    Ok(json!({"days": after, "total": open.len(), "messages": messages}))
}

#[cfg(test)]
#[path = "unanswered_tests.rs"]
mod unanswered_tests;

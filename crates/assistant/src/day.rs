// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The owner's day in one look, and how they write: two readings a model would otherwise need
//! many calls for.

use mailcraft_time::Date;
use serde_json::{Value, json};

use crate::Backend;
use crate::organize::run;

/// The most new messages of a day, events and tasks told.
const MOST_NEW: usize = 40;
const MOST_LISTED: usize = 30;
/// The most examples of the owner's writing, and of each its first characters.
const EXAMPLES: usize = 4;
const EXAMPLE: usize = 700;

pub fn definitions() -> [Value; 2] {
    [
        json!({"type": "function", "function": {
            "name": "my_day",
            "description": "The owner's day in one call: today's and tomorrow's events, tasks overdue or due today, the Inbox mail received since `since` (who, subject, first words, whether read or answered), and mail the owner sent that nobody answered. For a morning summary, what is urgent, or to sort new mail.",
            "parameters": {"type": "object", "properties": {"since": {"type": "string", "description": "YYYY-MM-DD; yesterday when left out"}}}
        }}),
        json!({"type": "function", "function": {
            "name": "my_writing",
            "description": "How the owner writes: the last messages they sent, to this person when there are any. Read it once before writing a message for them, and write as they do: greeting, tone, length, closing.",
            "parameters": {"type": "object", "properties": {"to": {"type": "string", "description": "The email address written to"}}}
        }}),
    ]
}

/// The first characters of a text, on one line.
fn first(v: &Value, most: usize) -> String {
    v.as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect()
}

/// These fields of each of `list`, the first `most`.
fn only(list: &Value, most: usize, fields: &[&str]) -> Vec<Value> {
    let one = |v: &Value| Value::Object(fields.iter().filter(|f| !v[**f].is_null()).map(|f| (f.to_string(), v[*f].clone())).collect());
    list.as_array().into_iter().flatten().take(most).map(one).collect()
}

/// `my_day`. A part that can't be read is left out, and said.
pub fn day(window: &mut dyn Backend, args: &Value, today: Date) -> Result<Value, String> {
    let since = args["since"].as_str().and_then(Date::parse_iso).unwrap_or_else(|| today.add_days(-1));
    let mut out = json!({"today": today.iso(), "since": since.iso()});
    let mut missing = Vec::new();
    let mut part = |out: &mut Value, name: &str, r: Result<Value, String>| match r {
        Ok(v) => out[name] = v,
        Err(e) => missing.push(format!("{name}: {e}")),
    };
    let events = run(window, "calendar.list", json!({"from": today.iso(), "to": today.add_days(1).iso()}));
    part(
        &mut out,
        "events",
        events.map(|r| json!(only(&r["events"], MOST_LISTED, &["id", "title", "start", "end", "allDay", "location", "cancelled"]))),
    );
    for filter in ["overdue", "today"] {
        let tasks = run(window, "tasks.list", json!({"filter": filter, "account": "all"}));
        let name = if filter == "today" { "tasksToday" } else { "tasksOverdue" };
        part(&mut out, name, tasks.map(|r| json!(only(&r["tasks"], MOST_LISTED, &["id", "title", "due", "importance"]))));
    }
    // (`after:` is the day after: the day before it takes in `since` itself.)
    let new = run(window, "mail.list", json!({"folder": "inbox", "query": format!("after:{}", since.add_days(-1).iso()), "limit": MOST_NEW}));
    part(&mut out, "newMail", new.map(|r| {
        let list = r["messages"].as_array().into_iter().flatten().map(|m| {
            json!({"id": m["id"], "from": m["from"], "subject": first(&m["subject"], 160), "received": m["received"], "read": m["read"],
                "answered": m["answered"], "flag": m["flag"], "importance": m["importance"], "categories": m["categories"], "begins": first(&m["snippet"], 220)})
        });
        json!({"total": r["total"], "messages": list.collect::<Vec<_>>()})
    }));
    let waiting = run(window, "mail.unanswered", json!({}));
    part(
        &mut out,
        "unanswered",
        waiting.map(|r| json!({"total": r["total"], "messages": only(&r["messages"], 10, &["id", "to", "subject", "days"])})),
    );
    if !missing.is_empty() {
        out["couldNotRead"] = json!(missing);
    }
    Ok(out)
}

/// Whether the original a message answers begins at the first of `lines`, as mail programs write
/// it: marked with `>`, under a rule, under a line that says who wrote (folded over up to three
/// lines), or under the original's own header.
fn begins_original(lines: &[&str]) -> bool {
    let line = |n: usize| lines.get(n).map(|l| l.trim().replace(['\u{a0}', '\u{202f}'], " ")).unwrap_or_default();
    let first = line(0);
    if first.starts_with('>') || first.starts_with("________") || (first.starts_with("-----") && first.ends_with("-----")) {
        return true;
    }
    let says_who = |t: &str| t.ends_with(':') && (t.contains(" wrote") || t.contains(" a écrit"));
    if says_who(&first) {
        return true;
    }
    if first.starts_with("Le ") || first.starts_with("On ") {
        let two = format!("{first} {}", line(1));
        if says_who(&two) || says_who(&format!("{two} {}", line(2))) {
            return true;
        }
    }
    let is = |t: &str, names: &[&str]| t.split_once(':').is_some_and(|(name, _)| names.contains(&name.trim().trim_matches('*').trim()));
    is(&first, &["De", "From"]) && (1..=3).any(|n| is(&line(n), &["Envoyé", "Date", "Sent", "À", "A", "To"]))
}

/// What the owner wrote of a message: down to the original it answers.
pub fn own_words(body: &str) -> String {
    let lines: Vec<&str> = body.lines().collect();
    let end = (0..lines.len()).find(|n| lines.get(*n..).is_some_and(begins_original)).unwrap_or(lines.len());
    lines.get(..end).unwrap_or_default().join("\n").trim().chars().take(EXAMPLE).collect()
}

/// A text a model wrote to be sent: without the fence or the quotes some put around it.
pub fn own_words_whole(text: &str) -> String {
    let t = text.trim();
    let t = t.strip_prefix("```").and_then(|t| t.split_once('\n')).and_then(|(_, t)| t.trim_end().strip_suffix("```")).unwrap_or(t).trim();
    let bare = t.strip_prefix('"').and_then(|t| t.strip_suffix('"')).filter(|t| !t.contains('"'));
    bare.unwrap_or(t).chars().filter(|c| *c == '\n' || !c.is_control()).take(20_000).collect()
}

/// `my_writing`.
pub fn writing(window: &mut dyn Backend, args: &Value) -> Result<Value, String> {
    // (An address and nothing else of the search language.)
    let to: String = args["to"].as_str().unwrap_or_default().chars().filter(|c| c.is_alphanumeric() || "@.-_+".contains(*c)).take(254).collect();
    let mut examples: Vec<Value> = Vec::new();
    let mut to_them = 0;
    let mut seen = Vec::new();
    let looks = if to.contains('@') { vec![format!("to:{to}"), String::new()] } else { vec![String::new()] };
    for query in looks {
        let listed = run(window, "mail.list", json!({"folder": "sent", "query": query, "limit": EXAMPLES * 3}))?;
        for m in listed["messages"].as_array().into_iter().flatten() {
            if examples.len() >= EXAMPLES || seen.contains(&m["id"]) {
                continue;
            }
            seen.push(m["id"].clone());
            let Ok(whole) = run(window, "mail.get", json!({"id": m["id"]})) else { continue };
            let text = own_words(whole["body"].as_str().unwrap_or_default());
            if text.chars().count() >= 20 {
                examples.push(json!({"to": m["to"], "subject": first(&m["subject"], 120), "body": text}));
                to_them += usize::from(!query.is_empty());
            }
        }
    }
    Ok(json!({"toThisPerson": to_them, "examples": examples}))
}

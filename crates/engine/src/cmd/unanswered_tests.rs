// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Sent mail without an answer (`mail.unanswered`).

use mailcraft_model::{Address, FolderKind, Id, Mailbox, Message};
use serde_json::json;

use crate::Session;

const NOW: i64 = 1_800_000_000;

struct Desk {
    s: Session,
    inbox: Id,
    sent: Id,
}

impl Desk {
    fn new() -> Desk {
        let mut s = Session::at(Mailbox::with_local_account("Ada", "ada@example.org"), NOW, 0);
        let account = s.mailbox.accounts[0].id;
        s.mailbox.accounts[0].email = "ada@example.org".into();
        let kind = |s: &Session, k| s.mailbox.folder_of_kind(account, k).unwrap();
        let (inbox, sent) = (kind(&s, FolderKind::Inbox), kind(&s, FolderKind::Sent));
        Desk { s, inbox, sent }
    }
    fn put(&mut self, out: bool, days_ago: i64, who: &str, subject: &str, id: &str, answers: &str) -> Id {
        let (me, other) = (Address::new("", "ada@example.org"), Address::new("", who));
        let (from, to) = if out { (me, other) } else { (other, me) };
        let folder = if out { self.sent } else { self.inbox };
        let account = self.s.mailbox.accounts[0].id;
        let m = Message {
            account,
            folder,
            from,
            to: vec![to],
            subject: subject.into(),
            message_id: id.into(),
            in_reply_to: answers.into(),
            date: NOW - days_ago * 86_400,
            ..Default::default()
        };
        self.s.mailbox.add_message(m).unwrap()
    }
    fn open(&mut self) -> Vec<u64> {
        let r = self.s.run("mail.unanswered", &json!({})).unwrap();
        r["messages"].as_array().unwrap().iter().map(|m| m["id"].as_u64().unwrap()).collect()
    }
}

#[test]
fn what_nobody_answered_is_listed_and_the_rest_isnt() {
    let mut d = Desk::new();
    let quote = d.put(true, 10, "bob@shop.example", "Quote", "a1", "");
    d.put(true, 1, "bob@shop.example", "Too early", "a2", "");
    d.put(true, 90, "bob@shop.example", "Long ago", "a3", "");
    d.put(true, 8, "eve@shop.example", "Answered", "a4", "");
    d.put(false, 7, "eve@shop.example", "RE: Answered", "b1", "a4");
    // Answered by a program that doesn't say to what.
    d.put(true, 8, "zed@shop.example", "Order 12", "a5", "");
    d.put(false, 6, "zed@shop.example", "Re: Order 12", "b2", "");
    d.put(true, 8, "no-reply@shop.example", "Out", "a6", "");
    d.put(true, 8, "ada@example.org", "Note to myself", "a7", "");
    // In a conversation, the owner's last word.
    d.put(true, 9, "kim@shop.example", "Plan", "a8", "");
    let last = d.put(true, 5, "kim@shop.example", "RE: Plan", "a9", "a8");
    assert_eq!(d.open(), [quote, last]);
    d.put(false, 0, "kim@shop.example", "RE: Plan", "b3", "a9");
    assert_eq!(d.open(), [quote]);
    // An earlier message about the same thing isn't an answer.
    d.put(false, 20, "bob@shop.example", "Quote", "b4", "");
    assert_eq!(d.open(), [quote]);
    for bad in [json!({"days": "x"}), json!({"days": -1}), json!({"within": 1e9})] {
        assert!(d.s.run("mail.unanswered", &bad).is_err(), "{bad}");
    }
}

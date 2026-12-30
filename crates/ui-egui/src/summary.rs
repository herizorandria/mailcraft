// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The card above a message that sums it up with its conversation, as Gmail's does, and what the
//! assistant can do with the message in one click.
//!
//! Its text goes to the provider the owner chose for the assistant, when they press Summarize,
//! or by itself once they turned that on in the assistant's settings. An Encrypted message is
//! never sent, nor one in Junk without a click. Summaries stay in memory and are never written.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError};

use egui::{Margin, RichText, Ui, vec2};
use mailcraft_assistant::Failure;
use mailcraft_assistant::summary::{Ask, Line, Piece};
use mailcraft_model::{FolderKind, Id, Message};
use serde_json::json;

use crate::theme::{Tokens, medium, regular};
use crate::{MailApp, assistant};

/// The fewest characters of a lone message worth a summary; a conversation always is.
const WORTH: usize = 700;
/// How long a message stays in view before it is summed up by itself, in seconds: going down the
/// list sends nothing.
const SETTLE: f64 = 1.5;
/// The most summaries kept.
const MOST_KEPT: usize = 200;

enum Entry {
    /// Asked for; the key is still being read, or another one is under way.
    Wanted,
    Coming(Receiver<Result<Vec<Line>, Failure>>),
    Here(Vec<Line>),
    Failed(String),
}

#[derive(Default)]
pub(crate) struct State {
    /// By the conversation: one more message in it, and it is another.
    entries: HashMap<Vec<Id>, Entry>,
    folded: bool,
    /// The message in view, and since when.
    since: Option<(Id, f64)>,
}

impl State {
    fn coming(&self) -> bool {
        self.entries.values().any(|e| matches!(e, Entry::Coming(_)))
    }
}

/// The conversation of `m`, oldest first; `m` alone when it is in none.
fn thread_of(app: &mut MailApp, m: &Message) -> Vec<Id> {
    let thread = app.session.conversation(m.id);
    if thread.is_empty() { vec![m.id] } else { thread.to_vec() }
}

/// What is sent for `thread`, read as the window shows it. (An Encrypted message in it, whose text
/// is for the window alone, is left out.)
fn ask_for(app: &mut MailApp, m: &Message, thread: &[Id]) -> Ask {
    let mut pieces = Vec::new();
    for id in thread {
        if app.session.encryption_of(*id).is_some() {
            continue;
        }
        let Ok(v) = app.session.run("mail.get", &json!({"id": id})) else { continue };
        let Some(other) = app.session.mailbox.message(*id) else { continue };
        pieces.push(Piece {
            from: other.from.display().to_string(),
            date: app.session.local(other.date).iso(),
            text: v["body"].as_str().unwrap_or_default().to_string(),
            in_view: *id == m.id,
        });
    }
    Ask {
        language: app.session.interface_language.code().to_string(),
        owner: app.session.mailbox.account(m.account).map(|a| a.email.clone()).unwrap_or_default(),
        subject: m.subject.clone(),
        pieces,
    }
}

/// Send what is wanted once the key is there, and take what came.
fn step(app: &mut MailApp, m: &Message, thread: &[Id]) {
    match app.summaries.entries.get(thread) {
        Some(Entry::Coming(rx)) => {
            let next = match rx.try_recv() {
                Ok(Ok(lines)) => Entry::Here(lines),
                Ok(Err(why)) => Entry::Failed(assistant::failure(&why)),
                Err(TryRecvError::Disconnected) => Entry::Failed(tl!("The assistant stopped unexpectedly.").into()),
                Err(TryRecvError::Empty) => return,
            };
            app.summaries.entries.insert(thread.to_vec(), next);
        }
        Some(Entry::Wanted) if !app.summaries.coming() => match assistant::endpoint(app) {
            Ok(Some(to)) => {
                let ask = ask_for(app, m, thread);
                let Some(host) = &app.services.assistant else { return };
                let rx = (host.summarize)(to, ask);
                app.summaries.entries.insert(thread.to_vec(), Entry::Coming(rx));
            }
            Ok(None) => {}
            Err(why) => {
                app.summaries.entries.insert(thread.to_vec(), Entry::Failed(why));
            }
        },
        _ => {}
    }
    // (One that was left while it was coming is taken when its message is opened again.)
}

/// The card, in the header of the message `m`; `actions`: with what the assistant can do with it.
pub(crate) fn card(app: &mut MailApp, ui: &mut Ui, m: &Message, actions: bool) {
    if app.services.assistant.is_none() || m.draft || app.session.encryption_of(m.id).is_some() {
        return;
    }
    let thread = thread_of(app, m);
    if thread.len() < 2 && m.shown().text.chars().take(WORTH).count() < WORTH {
        return;
    }
    let t = Tokens::get(ui.ctx());
    // By itself, where the owner has that on.
    if app.ui.assistant.enabled && app.ui.assistant.summaries && !app.summaries.entries.contains_key(&thread) {
        let junk = app.session.mailbox.folder(m.folder).is_none_or(|f| matches!(f.kind, FolderKind::Junk | FolderKind::Deleted));
        let now = ui.input(|i| i.time);
        let since = match app.summaries.since {
            Some((id, since)) if id == m.id => since,
            _ => {
                app.summaries.since = Some((m.id, now));
                now
            }
        };
        if !junk && now - since >= SETTLE {
            // (Without a key it is said in the card: the settings don't open by themselves.)
            keep(app, &thread);
        } else if !junk {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
    }
    step(app, m, &thread);

    let (fill, edge) = t.notice(t.accent);
    let frame = egui::Frame::NONE.fill(fill).stroke(egui::Stroke::new(1.0, edge)).corner_radius(8.0).inner_margin(Margin::symmetric(10, 7));
    let mut ask = false;
    let shown = frame.show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        let small = |text: &str| RichText::new(text).font(regular(11.5)).color(t.accent_text);
        let entry = app.summaries.entries.get(&thread);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tl!("Summary")).font(medium(12.5)).color(t.text));
            match entry {
                None => {
                    let r = ui.link(small(tl!("Summarize with the assistant")));
                    app.hit.add("summarize", m.id, r.rect);
                    ask = r.clicked();
                }
                Some(Entry::Wanted | Entry::Coming(_)) => {
                    ui.add(egui::Spinner::new().size(12.0).color(t.accent));
                    // (The answer wakes the window; the key and another's turn don't.)
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                }
                Some(Entry::Here(_)) => {
                    let folded = app.summaries.folded;
                    if ui.link(small(if folded { tl!("Show") } else { tl!("Hide") })).clicked() {
                        app.summaries.folded = !folded;
                    }
                }
                Some(Entry::Failed(_)) => ask = ui.link(small(tl!("Try Again"))).clicked(),
            }
        });
        match entry {
            Some(Entry::Failed(why)) => {
                ui.add(egui::Label::new(RichText::new(why).font(regular(12.0)).color(t.red)).wrap());
            }
            Some(Entry::Here(lines)) if !app.summaries.folded => {
                for line in lines {
                    let text = match line {
                        Line::Point(text) => RichText::new(format!("•  {text}")).font(regular(12.5)).color(t.text),
                        Line::ToDo(text) => {
                            RichText::new(crate::i18n::fmt(tl!("To do: {what}"), &[("what", text)])).font(medium(12.5)).color(t.accent_text)
                        }
                    };
                    ui.add(egui::Label::new(text).wrap());
                }
            }
            _ => {}
        }
        if actions && app.ui.assistant.enabled {
            row(app, ui, &t, m.id);
        }
    });
    app.hit.add("summary", m.id, shown.response.rect);
    if ask {
        want(app, &thread);
        ui.ctx().request_repaint();
    }
}

/// Ask for the summary of `thread`; without a provider set up, open the assistant's page for it.
fn want(app: &mut MailApp, thread: &[Id]) {
    if assistant::endpoint(app).is_err() {
        assistant::open_setup(app);
        return;
    }
    keep(app, thread);
}

/// Note `thread` as wanted, letting go of the others once there are too many.
fn keep(app: &mut MailApp, thread: &[Id]) {
    let entries = &mut app.summaries.entries;
    if entries.len() >= MOST_KEPT {
        entries.retain(|_, e| matches!(e, Entry::Coming(_)));
    }
    entries.insert(thread.to_vec(), Entry::Wanted);
}

/// What the assistant can do with the message in view, in one click. Each is said to it as the
/// owner would, in its panel, where what it does is seen.
fn actions() -> [(&'static str, &'static str); 3] {
    [
        (tl!("Prepare a Reply"), tl!("Prepare a reply to this message, in my usual style. Leave it open for me to read, and don't send it.")),
        (
            tl!("Make Tasks"),
            tl!("Make a task for each thing this message asks me to do, with its deadline if there is one. If it asks nothing, say so."),
        ),
        (
            tl!("Add to Calendar"),
            tl!("If this message sets a meeting or a date, put it in my calendar with its time and place. If it doesn't, say so."),
        ),
    ]
}

fn row(app: &mut MailApp, ui: &mut Ui, t: &Tokens, id: Id) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        for (i, (label, prompt)) in actions().into_iter().enumerate() {
            let button = egui::Button::new(RichText::new(label).font(regular(11.5)).color(t.text)).min_size(vec2(0.0, 22.0)).corner_radius(11);
            let r = ui.add_enabled(!app.assistant.busy(), button);
            app.hit.add("summaryAction", i as Id, r.rect);
            if r.clicked() {
                // ("This message" is the one selected.)
                if app.session.sel.messages != [id] {
                    let _ = app.run("mail.select", json!({"id": id}));
                }
                if let Err(why) = app.execute("ui.assistant", json!({"prompt": prompt})) {
                    app.status(why);
                }
            }
        }
    });
}

#[cfg(test)]
#[path = "summary_tests.rs"]
mod summary_tests;

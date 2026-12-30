// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! When a message is sent to be summed up, and when it isn't.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{Sender, channel};

use mailcraft_assistant::{Config, Endpoint};
use mailcraft_engine::Session;

use super::*;
use crate::Services;
use crate::assistant::Host;

type Answers = Sender<Result<Vec<Line>, Failure>>;
type Asked = Rc<RefCell<Vec<(Endpoint, Ask, Answers)>>>;

fn app(config: Config) -> (MailApp, Asked, Message) {
    let asked: Asked = Default::default();
    let taken = asked.clone();
    let host = Host {
        run: Box::new(|_| {}),
        record: None,
        speak: None,
        models: Box::new(|_| channel().1),
        summarize: Box::new(move |to, ask| {
            let (tx, rx) = channel();
            taken.borrow_mut().push((to, ask, tx));
            rx
        }),
    };
    let session = Session::at(mailcraft_engine::sample::mailbox(1_791_993_600, 0), 1_791_993_600, 0);
    let mut app = MailApp::new(session, Services { assistant: Some(host), ..Default::default() });
    app.autosave = false;
    app.ui.assistant = config;
    let ids: Vec<Id> = app.session.mailbox.messages.keys().copied().collect();
    let id = ids.into_iter().find(|id| app.session.conversation(*id).len() > 1).expect("a conversation in the sample");
    let m = app.session.mailbox.message(id).cloned().unwrap();
    (app, asked, m)
}

fn local(summaries: bool) -> Config {
    Config { enabled: true, summaries, base: "http://127.0.0.1:9/v1".into(), model: "m".into(), ..Config::default() }
}

/// The card drawn at `time`.
fn draw(app: &mut MailApp, m: &Message, time: f64) {
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let input = egui::RawInput { time: Some(time), ..Default::default() };
    ctx.run_ui(input, |ui| card(app, ui, m, true)).textures_delta.clear();
}

#[test]
fn nothing_is_sent_until_asked() {
    let (mut app, asked, m) = app(local(false));
    draw(&mut app, &m, 0.0);
    draw(&mut app, &m, 60.0);
    assert!(asked.borrow().is_empty());
    // Asked with the assistant off: its page opens, and nothing goes.
    app.ui.assistant.enabled = false;
    let thread = thread_of(&mut app, &m);
    want(&mut app, &thread);
    draw(&mut app, &m, 61.0);
    assert!(asked.borrow().is_empty() && app.assistant.open);
}

#[test]
fn a_conversation_is_summed_up_once_and_kept() {
    let (mut app, asked, m) = app(local(false));
    let thread = thread_of(&mut app, &m);
    want(&mut app, &thread);
    draw(&mut app, &m, 0.0);
    {
        let asked = asked.borrow();
        let (_, ask, answer) = &asked[0];
        assert_eq!(ask.pieces.len(), thread.len());
        assert_eq!(ask.pieces.iter().filter(|p| p.in_view).count(), 1);
        assert!(ask.pieces.iter().all(|p| !p.text.is_empty()));
        answer.send(Ok(vec![Line::Point("x".into()), Line::ToDo("y".into())])).unwrap();
    }
    draw(&mut app, &m, 1.0);
    draw(&mut app, &m, 2.0);
    assert!(matches!(app.summaries.entries.get(&thread), Some(Entry::Here(l)) if l.len() == 2));
    assert_eq!(asked.borrow().len(), 1);
}

#[test]
fn by_itself_it_waits_for_the_message_to_stay() {
    let (mut app, asked, m) = app(local(true));
    draw(&mut app, &m, 0.0);
    draw(&mut app, &m, 1.0);
    assert!(asked.borrow().is_empty(), "passing by");
    draw(&mut app, &m, 2.0);
    assert_eq!(asked.borrow().len(), 1);
    // A failure is said and not tried again by itself.
    asked.borrow()[0].2.send(Err(Failure::KeyRefused)).unwrap();
    draw(&mut app, &m, 3.0);
    draw(&mut app, &m, 9.0);
    assert_eq!(asked.borrow().len(), 1);
    // Junk is never sent by itself.
    let (mut app, asked, mut m) = self::app(local(true));
    m.folder = app.session.mailbox.folder_of_kind(m.account, FolderKind::Junk).expect("junk in the sample");
    draw(&mut app, &m, 0.0);
    draw(&mut app, &m, 9.0);
    assert!(asked.borrow().is_empty());
}

#[test]
fn without_a_key_it_is_said_and_the_settings_stay_shut() {
    let (mut app, asked, m) = app(Config { base: "https://provider.example/v1".into(), ..local(true) });
    draw(&mut app, &m, 0.0);
    draw(&mut app, &m, 2.0);
    draw(&mut app, &m, 3.0);
    let thread = thread_of(&mut app, &m);
    assert!(matches!(app.summaries.entries.get(&thread), Some(Entry::Failed(_))));
    assert!(asked.borrow().is_empty() && !app.assistant.open);
}

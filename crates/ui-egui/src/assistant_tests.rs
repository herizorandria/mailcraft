// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The assistant's panel with a host played by the test.

use std::cell::RefCell;
use std::rc::Rc;

use mailcraft_engine::Session;

use super::*;
use crate::Services;

type Jobs = Rc<RefCell<Vec<Job>>>;

fn app(enabled: bool) -> (MailApp, Jobs) {
    let jobs: Jobs = Default::default();
    let taken = jobs.clone();
    let host = Host {
        run: Box::new(move |job| taken.borrow_mut().push(job)),
        record: None,
        speak: None,
        models: Box::new(|_| channel().1),
        summarize: Box::new(|_, _| channel().1),
    };
    let session = Session::at(mailcraft_engine::sample::mailbox(1_791_993_600, 0), 1_791_993_600, 0);
    let mut app = MailApp::new(session, Services { assistant: Some(host), ..Default::default() });
    app.autosave = false;
    // (A server on this computer: no key.)
    app.ui.assistant = Config { enabled, base: "http://127.0.0.1:9/v1".into(), model: "m".into(), ..Config::default() };
    (app, jobs)
}

#[test]
fn nothing_is_sent_until_the_owner_turned_it_on() {
    let (mut app, jobs) = app(false);
    assert!(app.execute("ui.assistant", json!({"prompt": "hello"})).is_err());
    assert!(jobs.borrow().is_empty());
    assert_eq!(app.execute("ui.assistant", json!({})).unwrap()["enabled"], false);
    // Nor to an address the key could be read on the way to, whatever `ui.json` says.
    app.ui.assistant = Config { enabled: true, base: "http://provider.example/v1".into(), ..Config::default() };
    assert!(app.execute("ui.assistant", json!({"prompt": "hello"})).is_err());
    assert!(jobs.borrow().is_empty());
}

#[test]
fn an_agent_cant_speak_to_it_and_the_browser_has_none() {
    use mailcraft_engine::agent::{Access, access};
    assert_eq!(access("ui.assistant"), Some(Access::Never));
    let mut none = MailApp::new(Session::empty(), Services::default());
    assert!(none.execute("ui.assistant", json!({})).is_err());
}

#[test]
fn what_it_asks_for_goes_through_the_gate() {
    let (mut app, jobs) = app(true);
    app.execute("ui.assistant", json!({"prompt": "send it"})).unwrap();
    let job = jobs.borrow_mut().remove(0);
    let ctx = egui::Context::default();
    // What the model is told holds ids and the owner's own addresses, no text of a message.
    let told: Value = serde_json::from_str(&job.context).unwrap();
    assert_eq!(told["module"], "mail");
    // One request at a time.
    assert!(app.execute("ui.assistant", json!({"prompt": "again"})).is_err());

    let send = |app: &mut MailApp, command: &str, params: Value| {
        let (request, reply) = ControlRequest::new("engine.execute", json!({"command": command, "params": params}));
        job.requests.send(request.from_agent(Vec::new())).unwrap();
        poll(app, &ctx);
        reply.try_recv().ok()
    };
    // A command that is safe runs at once; one that sends waits for the owner.
    job.events.send(Event::Step("mail.new".into())).unwrap();
    let new = send(&mut app, "mail.new", json!({"to": "rado@example.org", "subject": "s", "body": "b"})).unwrap();
    let compose = new["result"]["compose"].as_u64().unwrap();
    assert!(send(&mut app, "compose.send", json!({"compose": compose})).is_none());
    assert_eq!(app.asking.len(), 1);
    crate::agent_gate::answer(&mut app, false);
    assert!(app.session.composing_by_id(compose).is_some(), "still there, not sent");

    job.events.send(Event::Stepped(true)).unwrap();
    job.events.send(Event::Reply("Prêt.".into())).unwrap();
    poll(&mut app, &ctx);
    assert!(!app.assistant.busy());
    let said = inspect(&app);
    assert_eq!(said["lines"][0]["you"], "send it");
    assert_eq!(said["lines"][1]["done"], true);
    assert_eq!(said["lines"][2]["reply"], "Prêt.");
}

#[test]
fn a_host_that_goes_away_is_said() {
    let (mut app, jobs) = app(true);
    app.execute("ui.assistant", json!({"prompt": "x"})).unwrap();
    drop(jobs.borrow_mut().remove(0));
    poll(&mut app, &egui::Context::default());
    assert!(!app.assistant.busy() && inspect(&app)["lines"][1]["problem"].is_string());
}

#[test]
fn the_key_is_never_in_the_settings_file() {
    let (mut app, _jobs) = app(false);
    let c = Config { base: "https://provider.example/v1/".into(), model: "m".into(), ..Config::default() };
    save(&mut app, &c, &Secret::new("very-secret"));
    assert!(matches!(&app.assistant.key, KeyState::Read(k) if *k == *"very-secret"));
    let kept = serde_json::to_string(&app.ui).unwrap();
    assert!(!kept.contains("very-secret") && kept.contains("https://provider.example/v1\""));
}

#[test]
fn a_plan_waits_for_the_owner_and_one_left_unanswered_is_a_no() {
    let (mut app, jobs) = app(true);
    let ctx = egui::Context::default();
    let line =
        |count| PlanLine { action: Action::Move, to: "Factures".into(), new_folder: true, count, kept: 2, from: vec!["Cloudline".into()], more: 1 };
    app.execute("ui.assistant", json!({"prompt": "range"})).unwrap();
    let job = jobs.borrow_mut().remove(0);
    job.events.send(Event::Plan(vec![line(12)])).unwrap();
    poll(&mut app, &ctx);
    assert!(job.answers.try_recv().is_err(), "nobody has answered");
    let shown = inspect(&app);
    assert_eq!(shown["lines"][1]["plan"][0], "New folder Factures: 12 messages");
    assert!(shown["lines"][1]["answer"].is_null());
    assert!(plan_detail(&line(1)).contains("2 flagged or pinned messages stay"));
    answer(&mut app, true);
    answer(&mut app, true);
    assert_eq!(job.answers.try_iter().collect::<Vec<_>>(), [true], "one answer for one plan");
    job.events.send(Event::Plan(vec![line(1)])).unwrap();
    job.events.send(Event::Failed(Failure::Stopped)).unwrap();
    poll(&mut app, &ctx);
    assert_eq!(inspect(&app)["lines"][2]["answer"], false);
}

#[test]
fn signing_out_is_there_only_where_a_server_signed_in_and_asks_first() {
    let (mut app, _) = app(false);
    assert!(!app.enabled("ui.signOut") && app.execute("ui.signOut", json!({"confirmed": true})).is_err());
    let left = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = left.clone();
    app.services.sign_out = Some(Box::new(move || seen.set(seen.get() + 1)));
    assert!(app.enabled("ui.signOut"));
    let _ = app.run("ui.signOut", json!({}));
    assert!(matches!(&app.dialog, Some(crate::dialogs::Dialog::Confirm { command, .. }) if command == "ui.signOut"));
    assert!(app.execute("ui.signOut", json!({})).is_err());
    assert_eq!(left.get(), 0);
    app.execute("ui.signOut", json!({"confirmed": true})).unwrap();
    assert_eq!(left.get(), 1);
}

#[test]
fn a_server_that_ended_the_sign_in_is_gone_back_to_by_the_owner() {
    let (mut app, _) = app(false);
    app.jmap_secret_refused(1);
    assert!(app.dialog.is_none(), "elsewhere the window asks for the password itself");
    let went = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = went.clone();
    app.services.sign_in_again = Some(Box::new(move || seen.set(true)));
    app.jmap_secret_refused(1);
    assert!(matches!(&app.dialog, Some(crate::dialogs::Dialog::Confirm { command, .. }) if command == "ui.webSignIn"));
    app.execute("ui.webSignIn", json!({})).unwrap();
    assert!(went.get());
}

#[test]
fn an_answer_is_read_aloud_only_when_the_owner_wants_it_and_stops_with_the_next_request() {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    struct Reading(Rc<Cell<i32>>);
    impl Speaking for Reading {
        fn going(&mut self) -> bool {
            true
        }
    }
    impl Drop for Reading {
        fn drop(&mut self) {
            self.0.set(self.0.get() - 1);
        }
    }
    let (mut app, jobs) = app(true);
    let (going, said) = (Rc::new(Cell::new(0)), Rc::new(RefCell::new(Vec::new())));
    let (count, heard) = (going.clone(), said.clone());
    app.services.assistant.as_mut().unwrap().speak = Some(Box::new(move |text, language| {
        count.set(count.get() + 1);
        heard.borrow_mut().push((text.to_string(), language.to_string()));
        Some(Box::new(Reading(count.clone())))
    }));
    let ctx = egui::Context::default();
    let turn = |app: &mut MailApp| {
        app.execute("ui.assistant", json!({"prompt": "hello"})).unwrap();
        let job = jobs.borrow_mut().pop().unwrap();
        job.events.send(Event::Reply("Trois mails.".into())).unwrap();
        poll(app, &ctx);
    };
    turn(&mut app);
    assert!(said.borrow().is_empty(), "off until it is turned on");
    app.ui.assistant.speak = true;
    app.ui.assistant.language = "fr".into();
    turn(&mut app);
    assert_eq!((said.borrow().as_slice(), going.get()), ([("Trois mails.".to_string(), "fr".to_string())].as_slice(), 1));
    app.execute("ui.assistant", json!({"prompt": "again"})).unwrap();
    assert_eq!(going.get(), 0);
}

#[test]
fn a_page_of_the_servers_stands_in_for_the_panel_in_a_browser() {
    let (mut app, _) = app(false);
    app.services.assistant = None;
    assert!(!app.enabled("ui.assistant") && app.execute("ui.assistant", json!({})).is_err());
    let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = asked.clone();
    app.services.assistant_page = Some(Box::new(move |about| {
        seen.borrow_mut().push(about.to_string());
        seen.borrow().len() < 2
    }));
    assert!(app.enabled("ui.assistant"));
    app.execute("ui.assistant", json!({})).unwrap();
    assert!(!app.assistant.open, "no panel of its own");
    assert!(app.execute("ui.assistant", json!({})).is_err(), "the browser wouldn't");
    assert!(app.execute("ui.assistant", json!({"prompt": "x"})).is_err());
    assert_eq!(asked.borrow().len(), 2);
}

// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the assistant says beside a message, and its help with one being written.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use mailcraft_assistant::{Answer, Call, Config, Transport};

use super::*;
use crate::gateway::Gateway;
use crate::site::Site;
use crate::tests::{ask, header};

const HERE: (&str, &str) = ("origin", "https://webmail.example.org");

/// A provider that gives these texts in turn, and keeps what it was sent.
#[derive(Clone, Default)]
struct Played(Arc<Mutex<(Vec<String>, Vec<String>)>>);

impl Transport for Played {
    fn pause(&self, _: Duration) {}
    fn send(&self, call: &Call) -> Result<Answer, String> {
        let mut p = lock(&self.0);
        p.1.push(String::from_utf8_lossy(&call.body).into_owned());
        if p.0.is_empty() {
            return Err("nobody there".into());
        }
        let text = p.0.remove(0);
        let body = json!({"choices": [{"message": {"role": "assistant", "content": text}}]}).to_string().into_bytes();
        Ok(Answer { status: 200, body, retry_after: None })
    }
}

#[test]
fn a_hint_is_read_out_of_what_a_model_writes_and_junk_isnt() {
    let long = "x".repeat(9_000);
    let h = read(&format!(
        "Voici :\n```json\n{{\"summary\": [\"Un\", 3, \" \", \"Deux\", \"Trois\", \"Quatre\"], \"replies\": [{{\"label\": \"Oui\", \"text\": \"D'accord.\"}}, {{\"label\": \"x\"}}, {{\"text\": \"{long}\"}}], \"event\": {{\"title\": \"Point\", \"start\": \"2026-12-29T15:00\"}}}}\n```"
    ))
    .unwrap();
    assert_eq!(h.summary, ["Un", "Deux", "Trois"]);
    assert_eq!((h.replies.len(), h.replies[0].0.as_str(), h.replies[1].1.len(), h.replies[1].0.len()), (2, "Oui", 4_000, 48));
    assert_eq!(h.event.unwrap().title, "Point");
    assert_eq!(read("{}"), Some(Hint::default()));
    assert_eq!(read("{\"summary\": \"x\", \"replies\": {}, \"event\": {\"title\": \"x\"}}"), Some(Hint::default()));
    for bad in ["", "{", "}{", "non", "{x}"] {
        assert_eq!(read(bad), None, "{bad}");
    }
}

#[test]
fn hints_are_kept_for_so_many_messages() {
    let mut all = Hints::default();
    (0..MOST_KEPT + 5).for_each(|n| all.keep(&n.to_string(), Hint::default()));
    all.keep("10", Hint { summary: vec!["x".into()], ..Hint::default() });
    assert!(all.0.len() == MOST_KEPT && all.of("0").is_none() && all.of("10").is_some_and(|h| h.summary.len() == 1));
}

#[test]
fn what_a_model_wrote_is_text_on_the_page() {
    let h = Hint { summary: vec!["<script>".into()], replies: vec![("\"><b>".into(), "<i>".into())], event: None };
    let near = Near { agreed: true, ..Near::default() };
    let out = beside("e1", At::Top, Some(&h), &near, true)
        + &beside("e1", At::End, Some(&h), &near, true)
        + &helper(&near, Some("</textarea><script>"), true);
    assert!(!out.contains("<script") && !out.contains("<b>\"") && !out.contains("<i>"), "{out}");
}

/// As `dovecot_tests`: with a real IMAP and SMTP server of invented people on this machine.
#[test]
#[ignore = "wants an IMAP and an SMTP server on this machine"]
fn mail_goes_nowhere_unasked_and_an_answer_waits_for_its_reader() {
    let port = |name: &str| std::env::var(name).unwrap().parse().unwrap();
    let played = Played::default();
    let mut g = Gateway::new(port("MAILCRAFT_TEST_IMAP"), port("MAILCRAFT_TEST_SMTP"), Site::default());
    g.light = true;
    g.assistant = Some(Assistant::new(Config::default().with_key("k"), Box::new(played.clone())));
    let r = g.handle(&ask("POST", "/sign-in", &[HERE], b"email=vola%40example.org&password=secret-2"));
    let first_cookie = |r: &Response| header(r, "set-cookie").unwrap().split(';').next().unwrap().to_string();
    let mut cookie = first_cookie(&r);
    let get = |cookie: &str, path: &str| g.handle(&ask("GET", path, &[("cookie", cookie), ("accept-language", "fr")], b""));
    let post =
        |cookie: &str, path: &str, body: &str| g.handle(&ask("POST", path, &[HERE, ("cookie", cookie), ("accept-language", "fr")], body.as_bytes()));
    let text = |r: &Response| String::from_utf8_lossy(&r.body).into_owned();
    let form = |fields: &[(&str, &str)]| {
        let all: String = fields.iter().map(|(n, v)| format!("--X\r\nContent-Disposition: form-data; name=\"{n}\"\r\n\r\n{v}\r\n")).collect();
        format!("{all}--X--\r\n")
    };
    let kind = ("content-type", "multipart/form-data; boundary=X");
    let write = |cookie: &str, fields: &[(&str, &str)]| {
        g.handle(&ask("POST", "/m/send", &[HERE, kind, ("cookie", cookie), ("accept-language", "fr")], form(fields).as_bytes()))
    };
    let subject = format!("Visite {}", mailcraft_time::now());
    write(&cookie, &[("to", "vola@example.org"), ("subject", &subject), ("text", "On se voit mardi 15 h ? <<end>>")]);
    let mut list = String::new();
    for _ in 0..40 {
        list = text(&get(&cookie, "/m/"));
        if list.contains(&subject) {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let id = list.split(&subject).next().unwrap().rsplit("/m/e/").next().unwrap().split('"').next().unwrap().to_string();
    let (page, hint, e) = (format!("/m/e/{id}"), "/m/ask/hint".to_string(), format!("e={id}"));
    let sent = || lock(&played.0).1.len();

    // Before the yes: a button, no frame, and nothing sent whatever is asked. What was asked goes on after it.
    let shown = text(&get(&cookie, &page));
    assert!(shown.contains("Résumer et proposer des réponses") && !shown.contains("<iframe"), "{shown}");
    assert!(
        text(&post(&cookie, &hint, &e)).contains("J'accepte")
            && text(&post(&cookie, "/m/ask", "said=Bonjour+%22x")).contains("value=\"Bonjour &quot;x\"")
    );
    post(&cookie, "/m/ask/auto", &format!("{e}&on=1"));
    write(&cookie, &[("text", "x"), ("help", "polish")]);
    assert_eq!(sent(), 0);
    lock(&played.0).0 = vec!["Bonjour à vous.".into()];
    let yes = post(&cookie, "/m/ask/agree", "said=Bonjour");
    cookie = format!("{cookie}; {}", first_cookie(&yes));
    assert!(sent() == 1 && text(&get(&cookie, "/m/ask")).contains("Bonjour à vous."));

    // Opened, a message goes nowhere by itself; nor by a frame somebody asks for.
    assert!(!text(&get(&cookie, &page)).contains("<iframe"));
    assert_eq!(get(&cookie, &format!("{hint}?{e}&part=top")).status, 303);
    assert_eq!(g.handle(&ask("POST", &hint, &[("cookie", &cookie)], e.as_bytes())).status, 403, "another site's form");
    assert_eq!(sent(), 1);
    let answer = json!({"summary": ["Vola propose mardi."], "replies": [{"label": "Oui", "text": "Mardi me va."}], "event": {"title": "Visite", "start": "2026-12-29T15:00"}});
    lock(&played.0).0 = vec![answer.to_string()];
    assert_eq!(header(&post(&cookie, &hint, &format!("{e}&ai=1")), "location"), Some(format!("{page}?hint=&ai=1").as_str()));
    let shown = text(&get(&cookie, &page));
    assert!(shown.contains("Vola propose mardi.") && shown.contains("29/12/2026 · 15:00") && shown.contains(&format!("{hint}/0?{e}")), "{shown}");
    assert!(lock(&played.0).1.last().unwrap().contains("‹‹end››"));
    // Kept: asked for again, it isn't sent again.
    post(&cookie, &hint, &e);
    assert_eq!(sent(), 2);
    assert!(text(&get(&cookie, &format!("{hint}/event.ics?{e}"))).contains("DTSTART:20261229T150000"));
    let writing = text(&get(&cookie, &format!("{hint}/0?{e}")));
    assert!(writing.contains("Mardi me va.") && writing.contains("&gt; On se voit") && writing.contains(&format!("Re: {subject}")), "{writing}");
    assert_eq!(get(&cookie, &format!("{hint}/7?{e}")).status, 303);

    // Turned on, a page of a message not looked at yet has frames, which this site alone shows.
    let on = post(&cookie, "/m/ask/auto", &format!("{e}&on=1"));
    let auto = format!("{cookie}; {}", first_cookie(&on));
    let again = get(&auto, &format!("{hint}?{e}&part=end"));
    assert!(text(&again).contains("Oui") && header(&again, "x-frame-options") == Some("SAMEORIGIN"));
    assert!(header(&again, "content-security-policy").unwrap().contains("frame-ancestors 'self'"));
    let other = list.split("/m/e/").skip(1).map(|r| r.split('"').next().unwrap()).find(|o| *o != id).unwrap();
    assert_eq!(text(&get(&auto, &format!("/m/e/{other}"))).matches("<iframe").count(), 2);
    assert!(header(&post(&auto, "/m/ask/auto", &format!("{e}&on=0")), "set-cookie").unwrap().contains("Max-Age=0"));
    // The panel beside mail, and the page in it, whose links leave it.
    assert!(text(&get(&cookie, "/m/?ai=1")).contains("class=\"panel\"") && text(&get(&cookie, &format!("{page}?ai=1"))).contains("class=\"panel\""));

    // Words: the owner's change, the quote doesn't, and what they were can come back.
    lock(&played.0).0 = vec!["```\nMardi me convient.\n```".into()];
    let quote = "Le 27/12/2026 10:00, Vola a écrit :\r\n> On se voit";
    let body = format!("ok mardi\r\n\r\n{quote}");
    let r =
        write(&cookie, &[("about", &id), ("how", "reply"), ("to", "vola@example.org"), ("subject", "Re: x"), ("text", &body), ("help", "formal")]);
    let shown = text(&r);
    assert!(r.status == 200 && shown.contains("Mardi me convient.\n\nLe 27/12/2026") && shown.contains("&gt; On se voit"), "{shown}");
    assert!(shown.contains("name=\"before\" hidden>\nok mardi</textarea>") && shown.contains("value=\"vola@example.org\""));
    assert!(!lock(&played.0).1.last().unwrap().contains("a écrit"));
    let long = "é".repeat(MOST_DRAFT + 1);
    assert!(text(&write(&cookie, &[("text", &long), ("help", "short")])).contains(&format!(">\n{long}</textarea>")), "a long one is left whole");
    let r = text(&write(&cookie, &[("to", "vola@example.org"), ("text", "Mardi me convient."), ("before", "ok mardi"), ("help", "undo")]));
    assert!(r.contains(">\nok mardi</textarea>") && !r.contains("name=\"before\""), "{r}");
    // Nothing to help with, or a provider that is gone: said, and nothing is lost.
    let count = sent();
    assert!(text(&write(&cookie, &[("text", " "), ("help", "short")])).contains("pas encore de texte") && sent() == count);
    assert!(text(&write(&cookie, &[("text", "Gardé"), ("help", "short")])).contains(">\nGardé</textarea>"));
}

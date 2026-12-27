// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use mailcraft_jmap::pictures::Failure;
use mailcraft_jmap::{Error, TransportError};
use mailcraft_model::sync::{JmapMailRequest, JmapMailResult};
use mailcraft_ui_egui::jmap_mail::NoPicture;

use crate::jmap_rules::*;

const SESSION: &str = "https://mail.example.org/jmap/session";

fn page() -> Vec<PageAccount> {
    vec![PageAccount { email: "ada@example.org".into(), session: SESSION.into(), bearer: true, name: String::new() }]
}

#[test]
fn the_page_holds_an_account_only_at_the_server_it_named() {
    let accounts = page();
    assert!(named(&accounts, "ada@example.org", SESSION));
    // The address in any case, and either one as typed with spaces around it.
    assert!(named(&accounts, " Ada@Example.ORG ", &format!(" {SESSION} ")));
    // Another server, on the same host or not, is not the one the page named; nor another address.
    for session in ["https://mail.example.org/jmap/other", "https://mail.example.org", "https://other.example/jmap/session", ""] {
        assert!(!named(&accounts, "ada@example.org", session), "{session}");
    }
    assert!(!named(&accounts, "bo@example.org", SESSION));
    assert!(!named(&[], "ada@example.org", SESSION));
}

fn refused() -> JmapMailResult {
    JmapMailResult { auth_refused: true, ..Default::default() }
}

#[test]
fn a_run_turned_down_goes_once_more_only_with_a_newer_page_credential() {
    // The first try: whatever is at hand goes, and nothing at all ends the run.
    assert!(matches!(next(Some("one".into()), None), Next::Go(s) if s == "one"));
    assert!(matches!(next(None, None), Next::NoSecret));
    // The page's turned down: tried once more.
    assert!(again(&refused(), true, false));
    // With a newer one it goes; with the same one, or none, it ends as the server answered.
    assert!(matches!(next(Some("two".into()), Some(("one".into(), refused()))), Next::Go(s) if s == "two"));
    assert!(matches!(next(Some("one".into()), Some(("one".into(), refused()))), Next::End(last) if last.auth_refused));
    assert!(matches!(next(None, Some(("one".into(), refused()))), Next::End(last) if last.auth_refused));
    // Never a third time; never for a secret the owner typed (the window asks for it); never for
    // a run that wasn't turned down.
    assert!(!again(&refused(), true, true));
    assert!(!again(&refused(), false, false));
    assert!(!again(&JmapMailResult::default(), true, false));
}

#[test]
fn a_run_stopped_before_it_read_anything_says_it_was_stopped_and_nothing_else() {
    let request = JmapMailRequest { account: 7, email: "ada@example.org".into(), session: SESSION.into(), ..Default::default() };
    let last = stopped(&request);
    assert!(last.stopped && !last.partial && !last.auth_refused && last.errors.is_empty());
    assert_eq!((last.account, last.email.as_str(), last.session.as_str()), (7, "ada@example.org", SESSION));
}

#[test]
fn a_redirect_the_browser_does_not_follow_says_which_address_to_give() {
    let redirect = Error::Transport(TransportError::RedirectRefused);
    for downloading in [false, true] {
        let line = redirect_line(&redirect, downloading).unwrap();
        assert!(line.contains("address of the JMAP session itself") && line.contains("/.well-known/jmap"), "{line}");
    }
    assert!(redirect_line(&redirect, true).unwrap().starts_with("Couldn't download"));
    for other in [Error::Transport(TransportError::Unreachable), Error::Transport(TransportError::Aborted), Error::CredentialsRefused] {
        assert_eq!(redirect_line(&other, false), None, "{other:?}");
    }
}

#[test]
fn a_picture_that_didnt_come_says_why_in_our_own_words() {
    for (error, why) in [
        (Error::CredentialsRefused, NoPicture::Refused),
        (Error::Busy { retry_after: None }, NoPicture::Busy(None)),
        (Error::Busy { retry_after: mailcraft_jmap::RetryAfter::parse("90") }, NoPicture::Busy(Some(90))),
        (Error::from(TransportError::BodyTooLarge), NoPicture::TooLarge),
        (Error::Transport(TransportError::Unreachable), NoPicture::Unreachable),
        (Error::Transport(TransportError::RedirectRefused), NoPicture::Failed),
        (Error::NotFound, NoPicture::Failed),
    ] {
        assert_eq!(no_picture(&Failure::Session(error.clone())), why, "{error:?}");
        // What is answered to the picture itself may be its host's word: it signs nobody out.
        let why = if why == NoPicture::Refused { NoPicture::Denied } else { why };
        assert_eq!(no_picture(&Failure::Picture(error.clone())), why, "{error:?}");
    }
}

#[test]
fn the_window_waits_longer_for_a_picture_than_one_may_take() {
    assert!(f64::from(PICTURE_MS) < mailcraft_ui_egui::reading::PICTURE_PATIENCE_MS);
}

#[test]
fn a_host_says_whom_it_signed_in() {
    let text = r#"{"email": "ada@example.org", "session": "https://h.example/jmap/session", "token": "t", "signOut": "sign-out"}"#;
    let told = host_told(text).unwrap();
    assert_eq!((told.email.as_str(), told.token.as_str(), told.sign_out.as_deref()), ("ada@example.org", "t", Some("sign-out")));
    for way in ["https://evil.example/", "//evil.example", "javascript:x", "../x", ""] {
        assert_eq!(host_told(&text.replace("\"sign-out\"", &format!("\"{way}\""))).unwrap().sign_out, None, "{way}");
    }
    assert_eq!(told.assistant, None);
    for (page, given) in [("m/ask", Some("m/ask")), ("/m/ask", None), ("https://evil.example/m/ask", None)] {
        let text = text.replace("\"signOut\"", &format!("\"assistant\": \"{page}\", \"signOut\""));
        assert_eq!(host_told(&text).unwrap().assistant.as_deref(), given, "{page}");
    }
    assert_eq!(assistant_address("m/ask", "e00000000000000000000-1-2"), "m/ask?about=e00000000000000000000-1-2");
    for none in ["", "x&said=y", "é", "a/b"] {
        assert_eq!(assistant_address("m/ask", none), "m/ask?about=", "{none}");
    }
    for bad in ["", "[]", "{}", &text.replace("ada@example.org", " "), &text.replace("\"t\"", "1")] {
        assert_eq!(host_told(bad), None, "{bad}");
    }
}

#[test]
fn the_servers_signature_is_told_and_leaves_ones_own_choice_alone() {
    let told = |s: &str| host_told(&format!(r#"{{"email":"a@example.org","session":"https://w/s","token":"t","signature":{s}}}"#)).unwrap().signature;
    let signed = told(r#"{"html":"<p>Rado</p>","text":"Rado","company":false}"#).unwrap();
    let names = |s: &Signed, there, unset| sign_steps(s, 7, there, unset).into_iter().map(|(c, _)| c).collect::<Vec<_>>();
    let kept = ["signature.set", "signature.html"];
    let chosen = ["signature.set", "signature.html", "signature.defaults"];
    assert_eq!(names(&signed, false, false), chosen, "the first time");
    assert_eq!(names(&signed, true, false), kept, "another was chosen here");
    assert_eq!(names(&signed, true, true), chosen);
    assert_eq!(names(&Signed { company: true, ..signed }, true, false), chosen);
    let none = told("{}").unwrap();
    assert_eq!(names(&none, true, false), ["signature.remove"]);
    assert!(names(&none, false, true).is_empty());
    assert_eq!(told("1"), None);
}

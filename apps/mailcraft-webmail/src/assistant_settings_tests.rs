// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The settings page, with a provider on this machine that plays its part.

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt as _;

use super::*;
use crate::tests::ask;

fn folder(name: &str) -> PathBuf {
    let f = std::env::temp_dir().join(format!("mailcraft-settings-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&f);
    std::fs::create_dir_all(&f).unwrap();
    f
}

fn text(r: &Response) -> String {
    String::from_utf8_lossy(&r.body).into_owned()
}

/// A provider that answers so many requests, and what it was asked.
fn provider(count: usize) -> (u16, std::thread::JoinHandle<Vec<String>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let all = std::thread::spawn(move || {
        (0..count)
            .map(|_| {
                let (mut c, _) = l.accept().unwrap();
                let mut got = Vec::new();
                let mut b = [0; 4096];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = c.read(&mut b).unwrap();
                    got.extend_from_slice(&b[..n]);
                }
                let asked = String::from_utf8_lossy(&got).into_owned();
                let body = if asked.starts_with("GET") {
                    r#"{"data": [{"id": "small"}, {"id": "large"}]}"#
                } else {
                    r#"{"choices": [{"message": {"role": "assistant", "content": "OK"}}]}"#
                };
                write!(c, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
                    .unwrap();
                asked
            })
            .collect()
    });
    (port, all)
}

#[test]
fn only_the_addresses_of_the_file_administer() {
    let f = folder("who");
    let s = Settings::new(&f.join("a"), &f.join("who")).unwrap();
    assert!(!s.is_administrator("a@example.org"), "no file, nobody");
    std::fs::write(f.join("who"), "# them\n A@example.org \n\n").unwrap();
    assert!(s.is_administrator("a@example.org") && !s.is_administrator("b@example.org") && !s.is_administrator("") && !s.is_administrator("# them"));
    std::fs::remove_dir_all(&f).unwrap();
}

#[test]
fn what_is_typed_is_tried_then_kept_and_the_key_never_shown() {
    let f = folder("keep");
    let s = Settings::new(&f, &f.join("who")).unwrap();
    let page = text(&s.handle(&ask("GET", "/m/assistant-settings", &[], b""), true).0);
    assert!(
        page.contains("name=\"base\" type=\"url\" required maxlength=\"400\" placeholder=\"https://…/v1\" value=\"\""),
        "nothing filled in: {page}"
    );
    let (port, asked) = provider(2);
    let base = format!("http%3A%2F%2F127.0.0.1%3A{port}%2Fv1");
    let post = |body: String| s.handle(&ask("POST", "/m/assistant-settings", &[], body.as_bytes()), true);

    let (r, then) = post(format!("base={base}&key=very-secret&model=&voice=&what=models"));
    assert!(text(&r).contains("<option value=\"large\">") && !text(&r).contains("very-secret"));
    assert!(matches!(then, Then::Nothing) && s.load().is_none(), "looking keeps nothing");

    // The key typed a moment ago still holds.
    let (r, then) = post(format!("base={base}&key=&model=large&voice=ear&what=keep"));
    assert!(text(&r).contains("enregistré") && !text(&r).contains("very-secret"), "{}", text(&r));
    assert!(matches!(then, Then::Use(Some(_))) && s.load().is_some());
    assert!(asked.join().unwrap().iter().all(|a| a.contains("Bearer very-secret")));
    for name in [SETTINGS, KEY] {
        assert_eq!(std::fs::metadata(f.join(name)).unwrap().permissions().mode() & 0o777, 0o600);
    }

    // Another server doesn't get it, and what doesn't answer isn't kept.
    let (r, _) = post("base=https%3A%2F%2Felsewhere.example%2Fv1&key=&model=m&what=keep".into());
    assert!(r.status == 422 && text(&r).contains("Tapez la clé"));
    let (r, _) = post("base=http%3A%2F%2Fai.example%2Fv1&key=k&model=m&what=keep".into());
    assert!(r.status == 422 && text(&r).contains("https://"));
    let (r, _) = post("base=http%3A%2F%2F127.0.0.1%3A1%2Fv1&key=k&model=m&what=keep".into());
    assert!(r.status == 422 && text(&r).contains("Pas de réponse"));
    assert_eq!(std::fs::read_to_string(f.join(KEY)).unwrap(), "very-secret");

    let (_, then) = post("what=off".into());
    assert!(matches!(then, Then::Use(None)) && s.load().is_none() && !f.join(KEY).exists());
    std::fs::remove_dir_all(&f).unwrap();
}

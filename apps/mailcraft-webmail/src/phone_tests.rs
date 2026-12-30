// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The phone's pages: what of a message reaches them, and what a form may do.

use super::*;
use crate::gateway::Gateway;
use crate::site::Site;
use crate::tests::{ask, header};

const HERE: (&str, &str) = ("origin", "https://webmail.example.org");

fn gateway(imap: u16, smtp: u16) -> Gateway {
    Gateway::new(imap, smtp, Site { index: "<head></head>".into(), ..Default::default() })
}

#[test]
fn nothing_but_the_look_is_given_to_who_is_not_signed_in() {
    let g = gateway(1, 1);
    for (method, path) in [("GET", "/m/"), ("GET", "/m/folders"), ("GET", "/m/e/x"), ("POST", "/m/send"), ("POST", "/m/e/x/do")] {
        let r = g.handle(&ask(method, path, &[HERE, ("cookie", "__Host-mailcraft=1")], b""));
        assert_eq!((r.status, header(&r, "location")), (303, Some("/")), "{path}");
    }
    for path in ["/m/style.css", "/m/app.webmanifest", "/m/icon-128.png", "/m/icon-256.png", "/m/icon-512.png"] {
        assert_eq!(g.handle(&ask("GET", path, &[], b"")).status, 200, "{path}");
    }
}

#[test]
fn what_a_message_says_is_written_without_its_own_html() {
    let png = Attachment { content_id: "logo".into(), inline: true, data: b"\x89PNG\r\n\x1a\n".to_vec().into(), ..Default::default() };
    let html = "<script>alert(1)</script><p onclick=x style='background:url(https://evil.example/a)'>Hi <b>R&amp;D</b> <a href='javascript:alert(1)'>bad</a> \
        <a href='https://ok.example/?a=1&amp;b=\"2'>good</a> <a href='mailto:bob@example.org?subject=x'>bob</a></p><img src='https://evil.example/p.png'><img src='cid:logo'>\
        <iframe src='https://evil.example'></iframe><form action='https://evil.example'><input name=x></form>";
    let out = body("e1", &mailcraft_html::parse(html), &[png]);
    for bad in ["<script", "onclick", "javascript:", "evil.example", "<iframe", "<form", "<input", "style="] {
        assert!(!out.contains(bad), "{bad}: {out}");
    }
    assert!(out.contains("<b>R&amp;D</b>") && out.contains("rel=\"noopener noreferrer\"") && out.contains("/m/new?to=bob%40example.org\""), "{out}");
    assert!(out.contains("src=\"/m/e/e1/file/0\""), "{out}");
    let out = body("e1", &plain("See <https://a.example/x>, <b>\n> old\n\nhttp://b.example."), &[]);
    assert!(
        out.contains("href=\"https://a.example/x\"")
            && out.contains("href=\"http://b.example\"")
            && !out.contains("<b>")
            && out.contains("class=\"q\""),
        "{out}"
    );
}

#[test]
fn a_picture_is_known_by_its_bytes() {
    let file = |data: &[u8], mime: &str| Attachment { data: data.to_vec().into(), mime: mime.into(), ..Default::default() };
    assert_eq!(picture(&file(b"<svg onload=alert(1)>", "image/png")), None);
    assert_eq!(picture(&file(b"<html>", "image/jpeg")), None);
    assert_eq!(picture(&file(b"\xff\xd8\xff\xe0", "text/html")), Some("image/jpeg"));
}

#[test]
fn a_form_with_files_is_read_as_it_was_written_and_junk_isnt() {
    let kind = "multipart/form-data; boundary=XX";
    let form = b"--XX\r\nContent-Disposition: form-data; name=\"to\"\r\n\r\na@b.example\r\n--XX\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a %22b%22.txt\"\r\nContent-Type: text/html\r\n\r\n1\r\n--X\r\n\r\n--XX--\r\n";
    let got = parts(kind, form).unwrap();
    assert_eq!((got[0].name.as_str(), got[0].data.as_slice(), got[0].file.is_none()), ("to", b"a@b.example".as_slice(), true));
    assert_eq!((got[1].file.as_deref(), got[1].data.as_slice()), (Some("a \"b\".txt"), b"1\r\n--X\r\n".as_slice()));
    assert!(parts("text/plain", form).is_none() && parts("multipart/form-data", form).is_none());
    // Cut anywhere, it is refused or read as far as it goes, and nothing breaks.
    for n in 0..form.len() {
        let _ = parts(kind, &form[..n]);
        let _ = parts(kind, &form[n..]);
    }
    for (given, kept) in [("../../etc/passwd", "passwd"), ("C:\\x\\y.txt", "y.txt"), ("..", "file"), ("a\r\nb", "ab")] {
        assert_eq!(file_name(given), kept);
    }
}

#[test]
fn addresses_are_read_as_people_type_them_and_write_no_header() {
    let got: Vec<String> = addresses("Rado <rado@example.org>; vola@example.org\r\nBcc: x@evil.example").iter().map(|a| a.email.clone()).collect();
    assert_eq!(got.first().map(String::as_str), Some("rado@example.org"));
    assert!(
        !mailcraft_mime::write(&Message { to: addresses("a@b.example\r\nX-Evil: 1"), ..Default::default() }, &WriteOptions::default())
            .windows(9)
            .any(|w| w == b"\r\nX-Evil:")
    );
}

#[test]
fn what_is_quoted_in_a_draft_is_found() {
    assert_eq!(quote_line("Oui :\n\nLe 25/12/2026 22:02, Rado a écrit :\n> Bonjour"), Some("Le 25/12/2026 22:02, Rado a écrit :"));
    assert_eq!(quote_line("On 2026-12-25, Rado wrote:\n> Hi"), Some("On 2026-12-25, Rado wrote:"));
    for none in ["", "Rado a écrit :", "Rado a écrit :\nBonjour", "Voici :\n> x"] {
        assert_eq!(quote_line(none), None, "{none}");
    }
}

/// As `dovecot_tests`: with a real IMAP and SMTP server of invented people on this machine.
#[test]
#[ignore = "wants an IMAP and an SMTP server on this machine"]
fn a_phone_reads_answers_files_and_deletes() {
    let port = |name: &str| std::env::var(name).unwrap().parse().unwrap();
    let g = gateway(port("MAILCRAFT_TEST_IMAP"), port("MAILCRAFT_TEST_SMTP"));
    let phone = ("user-agent", "Mozilla/5.0 (Linux; Android 16) Mobile Safari/537.36");
    let r = g.handle(&ask("POST", "/sign-in", &[HERE, phone], b"email=vola%40example.org&password=secret-2"));
    let cookie = header(&r, "set-cookie").unwrap().split(';').next().unwrap().to_string();
    let with = ("cookie", cookie.as_str());
    let get = |path: &str| g.handle(&ask("GET", path, &[with, phone, ("accept-language", "fr")], b""));
    let text = |r: &Response| String::from_utf8_lossy(&r.body).into_owned();
    assert_eq!(header(&get("/"), "location"), Some("/m/"));
    assert_eq!(get("/?full").status, 200);

    // Written to herself, with a file, and a subject that would be HTML.
    let subject = format!("<i>Été {}", mailcraft_time::now());
    let form = |to: &str| {
        let field = |n: &str, v: &str| format!("--XX\r\nContent-Disposition: form-data; name=\"{n}\"\r\n\r\n{v}\r\n");
        let file = "--XX\r\nContent-Disposition: form-data; name=\"file\"; filename=\"n.html\"\r\n\r\n<script>1</script>\r\n--XX--\r\n";
        format!("{}{}{}{file}", field("to", to), field("subject", &subject), field("text", "Bonjour\r\n<b>toi</b>")).into_bytes()
    };
    let kind = ("content-type", "multipart/form-data; boundary=XX");
    assert_eq!(g.handle(&ask("POST", "/m/send", &[with, kind], &form("vola@example.org"))).status, 403, "no origin");
    assert_eq!(g.handle(&ask("POST", "/m/send", &[with, kind, ("origin", "https://evil.example")], &form("vola@example.org"))).status, 403);
    let no = g.handle(&ask("POST", "/m/send", &[with, kind, HERE], &form("nobody")));
    assert!(no.status == 422 && text(&no).contains("&lt;b&gt;toi&lt;/b&gt;"), "what was written is still there");
    let sent = g.handle(&ask("POST", "/m/send", &[with, kind, HERE], &form("vola@example.org")));
    assert_eq!(header(&sent, "location"), Some("/m/?ok=sent"), "{}", text(&sent));

    let mark = escape(&subject);
    let mut list = String::new();
    for _ in 0..40 {
        list = text(&get("/m/"));
        if list.contains(&mark) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    assert!(!list.contains("<i>Été"));
    let before = list.split(&mark).next().unwrap();
    let id = before.rsplit("/m/e/").next().unwrap().split('"').next().unwrap().to_string();
    let page = text(&get(&format!("/m/e/{id}")));
    assert!(page.contains("&lt;b&gt;toi") && page.contains("n.html"), "{page}");
    let file = get(&format!("/m/e/{id}/file/0"));
    assert!(header(&file, "content-disposition").unwrap().starts_with("attachment"));
    assert_eq!((header(&file, "content-type"), file.body.as_slice()), (Some("application/octet-stream"), b"<script>1</script>".as_slice()));
    assert!(text(&get(&format!("/m/e/{id}/reply"))).contains("&gt; Bonjour"));
    let found = text(&get(&format!("/m/f/{}?q={}", folder_id("INBOX"), encode(&subject))));
    assert!(found.contains(&id), "{found}");
    assert_eq!(get("/m/e/e00000000000000000000-1-1").status, 404);

    // To Deleted, and from there for good. Never by a link.
    assert_ne!(get(&format!("/m/e/{id}/do")).status, 303);
    let act = |id: &str| g.handle(&ask("POST", &format!("/m/e/{id}/do"), &[with, HERE], b"what=trash"));
    assert!(header(&act(&id), "location").unwrap().ends_with("?ok=trash"));
    assert_eq!(act(&id).status, 404);
}

/// Drafts, blind copies, and many messages at once, with the same server.
#[test]
#[ignore = "wants an IMAP and an SMTP server on this machine"]
fn a_phone_goes_on_with_a_draft_and_files_many_at_once() {
    let port = |name: &str| std::env::var(name).unwrap().parse().unwrap();
    let g = gateway(port("MAILCRAFT_TEST_IMAP"), port("MAILCRAFT_TEST_SMTP"));
    let sign_in = |form: &[u8]| {
        let r = g.handle(&ask("POST", "/sign-in", &[HERE], form));
        header(&r, "set-cookie").unwrap().split(';').next().unwrap().to_string()
    };
    let (vola, rado) = (sign_in(b"email=vola%40example.org&password=secret-2"), sign_in(b"email=rado%40example.org&password=secret-1"));
    let text = |r: &Response| String::from_utf8_lossy(&r.body).into_owned();
    let get = |who: &str, path: &str| {
        g.handle(&ask(
            "GET",
            path,
            &[("cookie", who), ("user-agent", "Mozilla/5.0 (Linux; Android 16) Mobile Safari/537.36"), ("accept-language", "fr")],
            b"",
        ))
    };
    let post = |path: &str, body: &str| g.handle(&ask("POST", path, &[("cookie", &vola), HERE, ("accept-language", "fr")], body.as_bytes()));
    let write = |fields: &[(&str, &str)], file: bool| {
        let mut form: String = fields.iter().map(|(n, v)| format!("--XX\r\nContent-Disposition: form-data; name=\"{n}\"\r\n\r\n{v}\r\n")).collect();
        if file {
            form.push_str("--XX\r\nContent-Disposition: form-data; name=\"file\"; filename=\"devis.txt\"\r\n\r\n1200 Ar\r\n");
        }
        form.push_str("--XX--\r\n");
        g.handle(&ask("POST", "/m/send", &[("cookie", &vola), HERE, ("content-type", "multipart/form-data; boundary=XX")], form.as_bytes()))
    };
    let ids = |page: &str, subject: &str| -> Vec<String> {
        let at = |row: &str| if row.contains(subject) { row.split('"').next().map(str::to_string) } else { None };
        page.split("/m/e/").skip(1).filter_map(at).collect()
    };
    let stamp = mailcraft_time::now();
    let subject = format!("Devis {stamp}");
    let drafts = format!("/m/f/{}", folder_id("Drafts"));

    // Kept half written: nobody to send it to yet.
    let kept = write(&[("subject", &subject), ("text", "Bonjour,"), ("save", "1")], true);
    assert_eq!(header(&kept, "location"), Some(format!("{drafts}?ok=draft").as_str()), "{}", text(&kept));
    let list = text(&get(&vola, &drafts));
    let [first] = ids(&list, &subject).try_into().unwrap_or_else(|l| panic!("{l:?}: {list}"));
    let page = text(&get(&vola, &format!("/m/e/{first}")));
    assert!(page.contains(&format!("/m/e/{first}/edit")) && !page.contains("/reply\""), "{page}");
    let page = text(&get(&vola, &format!("/m/e/{first}/edit")));
    assert!(page.contains("Bonjour,") && page.contains("devis.txt") && page.contains(&subject), "{page}");

    // Kept again: in place of the first, with its file.
    write(&[("about", &first), ("how", "edit"), ("subject", &subject), ("text", "Bonjour Rado,"), ("save", "1")], false);
    let [second] = ids(&text(&get(&vola, &drafts)), &subject).try_into().unwrap();
    assert_ne!(first, second);
    assert_eq!(get(&vola, &format!("/m/e/{first}/edit")).status, 404);
    // The page of the one that went says so, and loses nothing that was written.
    let late = write(&[("about", &first), ("how", "edit"), ("to", "vola@example.org"), ("subject", "x"), ("text", "Pas perdu")], false);
    assert!(late.status == 422 && text(&late).contains("Pas perdu") && text(&late).contains("no longer there"), "{}", text(&late));

    // Without a subject, it is asked about first, and nothing goes; another mistake is no yes to that.
    let bare = [("to", "vola@example.org"), ("text", "Sans objet")];
    let asked = write(&bare, false);
    assert!(asked.status == 422 && text(&asked).contains("no subject") && text(&asked).contains("name=\"bare\""), "{}", text(&asked));
    let wrong = write(&[("to", "vola"), ("text", "Sans objet")], false);
    assert!(wrong.status == 422 && !text(&wrong).contains("name=\"bare\""), "{}", text(&wrong));
    assert_eq!(write(&[bare[0], bare[1], ("bare", "1")], false).status, 303);

    // Sent, with a blind copy nobody is told of, and the draft goes.
    let form = [
        ("about", second.as_str()),
        ("how", "edit"),
        ("to", "vola@example.org"),
        ("bcc", "rado@example.org"),
        ("subject", &subject),
        ("text", "Fini."),
    ];
    let sent = write(&form, false);
    assert_eq!(header(&sent, "location"), Some("/m/?ok=sent"), "{}", text(&sent));
    assert!(ids(&text(&get(&vola, &drafts)), &subject).is_empty());
    let arrived = |who: &str| {
        for _ in 0..40 {
            if let [id] = ids(&text(&get(who, "/m/")), &subject).as_slice() {
                return id.clone();
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        panic!("not delivered");
    };
    let (hers, his) = (arrived(&vola), arrived(&rado));
    for (who, id) in [(&vola, &hers), (&rado, &his)] {
        let page = text(&get(who, &format!("/m/e/{id}")));
        assert!(page.contains("devis.txt") && !page.contains("Cci"), "{page}");
    }
    let copy = ids(&text(&get(&vola, &format!("/m/f/{}", folder_id("Sent")))), &subject);
    assert!(text(&get(&vola, &format!("/m/e/{}", copy[0]))).contains("Cci : rado@example.org"));
    // Only a draft is gone on with, and only a draft goes when it is sent.
    assert_eq!(get(&vola, &format!("/m/e/{hers}/edit")).status, 404);
    assert_eq!(write(&[("about", &hers), ("how", "edit"), ("subject", "x"), ("save", "1")], false).status, 422);
    assert_eq!(get(&vola, &format!("/m/e/{hers}")).status, 200);

    // Many at once.
    let many = format!("Lot {stamp}");
    for n in 0..3 {
        write(&[("to", "vola@example.org"), ("subject", &format!("{many} n{n}")), ("text", "x")], false);
    }
    let mut lot = Vec::new();
    for _ in 0..40 {
        lot = ids(&text(&get(&vola, "/m/")), &many);
        if lot.len() == 3 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let inbox = format!("/m/f/{}", folder_id("INBOX"));
    let picked = text(&get(&vola, &format!("{inbox}?pick=all")));
    assert!(lot.len() == 3 && lot.iter().all(|id| picked.contains(&format!("value=\"{id}\" checked"))), "{picked}");
    let form = |ids: &[String], rest: &str| ids.iter().map(|id| format!("id={id}&")).collect::<String>() + rest;
    let go = |path: &str, body: &str| header(&post(path, body), "location").unwrap_or_default().to_string();
    let act = format!("{inbox}/do");
    let unread = |id: &String| text(&get(&vola, &format!("{inbox}?u=1"))).contains(id.as_str());
    assert!(lot.iter().all(unread));
    assert_eq!(go(&act, &form(&lot[..2], "u=1&p=0&what=read")), format!("{inbox}?p=0&u=1&ok=read&n=2"));
    assert!(!unread(&lot[0]) && !unread(&lot[1]) && unread(&lot[2]));
    assert!(text(&get(&vola, &format!("{inbox}?ok=read&n=2"))).contains("2 messages modifiés."));
    // Nothing ticked, no folder, another folder's message, another site's form: nothing is done.
    assert!(go(&act, "what=trash").ends_with("&pick=1") && go(&act, &form(&lot, "what=move&to=")).ends_with("&pick=1"));
    assert!(go(&act, &form(&copy, "what=trash")).ends_with("&pick=1"));
    assert_eq!(g.handle(&ask("POST", &act, &[("cookie", &vola)], form(&lot, "what=trash").as_bytes())).status, 403);
    assert_eq!(post(&act, &form(&lot, "what=gone")).status, 404, "for good is from Deleted alone");
    assert!(go(&act, &form(&lot, "what=trash")).ends_with("ok=trash&n=3"));
    assert!(go(&act, &form(&lot, "what=trash")).ends_with("ok=trash&n=0"), "they are gone already");

    // From Deleted, for good, and only after a yes.
    let trash = format!("/m/f/{}", folder_id("Trash"));
    let there = ids(&text(&get(&vola, &trash)), &many);
    let asked = post(&format!("{trash}/do"), &form(&there, "what=trash"));
    assert!(asked.status == 200 && text(&asked).contains("ces 3 messages"), "{}", text(&asked));
    assert_eq!(ids(&text(&get(&vola, &trash)), &many).len(), 3);
    assert!(go(&format!("{trash}/do"), &form(&there, "what=gone")).ends_with("ok=gone&n=3"));
    assert!(ids(&text(&get(&vola, &trash)), &many).is_empty());
}

/// The light version gives a computer the same pages, with the folders beside them.
#[test]
#[ignore = "wants an IMAP and an SMTP server on this machine"]
fn a_computer_gets_the_light_pages_too() {
    let port = |name: &str| std::env::var(name).unwrap().parse().unwrap();
    let mut g = Gateway::new(port("MAILCRAFT_TEST_IMAP"), port("MAILCRAFT_TEST_SMTP"), Site::default());
    g.light = true;
    let desk = ("user-agent", "Mozilla/5.0 (X11; Linux x86_64) Chrome/140 Safari/537.36");
    let r = g.handle(&ask("POST", "/sign-in", &[HERE, desk], b"email=rado%40example.org&password=secret-1"));
    assert_eq!(header(&r, "clear-site-data"), Some("\"storage\""));
    let cookie = header(&r, "set-cookie").unwrap().split(';').next().unwrap().to_string();
    let get = |path: &str| g.handle(&ask("GET", path, &[desk, ("cookie", &cookie)], b""));
    assert_eq!((header(&get("/"), "location"), header(&get("/?full"), "location")), (Some("/m/"), Some("/m/")));
    let page = String::from_utf8(get("/m/").body).unwrap();
    assert!(page.contains("class=\"side\"") && page.contains("aria-current=\"true\""), "{page}");
    let page = String::from_utf8(get("/m/folders").body).unwrap();
    assert!(!page.contains("/?full") && page.contains("/sign-out"), "{page}");
}

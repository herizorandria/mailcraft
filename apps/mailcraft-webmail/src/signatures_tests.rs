// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Signatures: whose is used, what of one is sent, and what a file's name or a cell can't do.

use super::*;
use crate::gateway::Gateway;
use crate::pages::app;
use crate::site::Site;
use crate::tests::{ask, header};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let at = std::env::temp_dir().join(format!("mailcraft-signatures-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(at.join("company")).unwrap();
        Folder(at)
    }
    fn put(&self, name: &str, bytes: &[u8]) {
        std::fs::write(self.0.join("company").join(name), bytes).unwrap();
    }
    fn all(&self) -> Signatures {
        Signatures::new(&self.0.join("own"), Some(&self.0.join("company"))).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_person_keeps_their_own_and_nobody_elses() {
    let f = Folder::new("own");
    let all = f.all();
    assert_eq!(all.of("rado@example.org"), None);
    all.set("Rado@Example.org", "Rado <Andria>\nGérant\nwww.shop.example rado@example.org").unwrap();
    let s = all.of("rado@example.org").unwrap();
    assert!(!s.company && s.html.starts_with("<p><strong>Rado &lt;Andria&gt;</strong><br>Gérant<br>"), "{}", s.html);
    assert!(s.html.contains("href=\"https://www.shop.example\"") && s.html.contains("href=\"mailto:rado@example.org\""), "{}", s.html);
    assert_eq!(s.text(), "Rado <Andria>\nGérant\nwww.shop.example rado@example.org");
    assert_eq!(all.of("vola@example.org"), None);
    let files: Vec<_> = std::fs::read_dir(f.0.join("own")).unwrap().map(|e| e.unwrap()).collect();
    use std::os::unix::fs::PermissionsExt as _;
    assert_eq!(files.len(), 1, "nothing is left beside it");
    assert_eq!(files[0].metadata().unwrap().permissions().mode() & 0o777, 0o600);
    assert!(!files[0].file_name().to_string_lossy().contains("rado"));
    assert_eq!(all.set("rado@example.org", &format!("<p>{}</p>", "x".repeat(MAX_HTML))), Err(No::TooLong));
    assert_eq!(all.set("rado@example.org", "<div><script>x</script></div>"), Err(No::Empty));
    assert_eq!(all.of("rado@example.org"), Some(s), "what was refused changed nothing");
    all.remove("rado@example.org").unwrap();
    all.remove("rado@example.org").unwrap();
    assert_eq!(all.of("rado@example.org"), None);
}

#[test]
fn the_companys_goes_before_ones_own_and_is_filled_for_each() {
    let f = Folder::new("company");
    let all = f.all();
    all.set("vola@example.org", "Mine").unwrap();
    f.put("example.org.html", "<p><b>{{name}}</b> {{ Title }}<br>{{email}} {{nothing}}{{".as_bytes());
    // As a French Excel writes it: Windows-1252 and semicolons.
    f.put("people.csv", b"Email;Name;Title\r\nvola@example.org;Vola <b>R</b>;\"Directrice; adjointe \"\"RH\"\" \xe9t\xe9\"\r\n");
    let s = all.of("VOLA@example.org").unwrap();
    assert!(s.company);
    assert_eq!(s.html, "<p><b>Vola &lt;b&gt;R&lt;/b&gt;</b> Directrice; adjointe &quot;RH&quot; été<br>vola@example.org {{");
    assert!(all.of("soa@example.org").unwrap().html.starts_with("<p><b></b> <br>soa@example.org"), "one the list doesn't have");
    assert_eq!(all.of("soa@other.example"), None);
    f.put("soa@example.org.html", b"<p>Soa alone</p>");
    assert_eq!(all.of("soa@example.org").unwrap().html, "<p>Soa alone</p>");
    f.put("example.org.html", &vec![b'x'; MAX_HTML + 1]);
    assert_eq!(all.of("vola@example.org").unwrap().text(), "Mine", "one that is too large is none");
}

#[test]
fn an_address_is_no_way_out_of_the_folder() {
    let f = Folder::new("names");
    std::fs::write(f.0.join("secret.html"), "<p>secret</p>").unwrap();
    for email in ["x@../secret", "../secret", "x@/etc/passwd", "@", "x@", "x@.hidden", "x@a\0b"] {
        assert_eq!(f.all().of(email), None, "{email}");
    }
    assert!(Signatures::new(Path::new("here"), None).is_err());
}

#[test]
fn what_is_sent_runs_nothing_and_carries_its_pictures() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    let html = format!(
        "<table onclick=x><tr><td style=\"color:#123456\">Rado<script>1</script><img src=\"data:image/png;base64,{png}\"><img src=\"https://cdn.example/logo.png\" width=\"90\">\
         <a href=\"javascript:1\">x</a><a href=\"https://shop.example/\">Shop</a></td></tr></table>"
    );
    let (out, pictures) = Signature { html, company: false }.parts("example.org", 7);
    for bad in ["<script", "onclick", "javascript:", "data:"] {
        assert!(!out.contains(bad), "{bad}: {out}");
    }
    assert!(out.contains("https://cdn.example/logo.png") && out.contains("href=\"https://shop.example/\"") && out.contains("123456"), "{out}");
    assert_eq!(pictures.len(), 1);
    assert!(pictures[0].inline && out.contains(&format!("cid:{}", pictures[0].content_id)), "{out}");
}

#[test]
fn the_words_of_a_signature_are_its_own_and_not_its_logos() {
    let words = |html: &str| Signature { html: html.into(), company: false }.text();
    assert_eq!(words("<p><img src=\"https://a.example/l.png\" alt=\"Logo\"></p><p>Rado</p>"), "Rado");
    assert_eq!(words("<p><img src=\"https://a.example/l.png\" alt=\"Logo\"></p>"), "[Logo]");
}

#[test]
fn a_text_is_the_same_as_html() {
    assert_eq!(
        html_of("a <b>\n\n> x\n>> y\nhttps://a.example/?a=1&b"),
        "<div>a &lt;b&gt;</div><div><br></div><blockquote style=\"margin:0 0 0 8px;padding-left:8px;border-left:2px solid #ccc\"><div>x</div><blockquote style=\"margin:0 0 0 8px;padding-left:8px;border-left:2px solid #ccc\"><div>y</div></blockquote></blockquote><div><a href=\"https://a.example/?a=1&amp;b\">https://a.example/?a=1&amp;b</a></div>"
    );
    let deep = html_of(&">".repeat(100_000));
    assert_eq!(deep.matches("<blockquote").count(), deep.matches("</blockquote>").count());
    assert!(deep.matches("<blockquote").count() <= 10);
}

#[test]
fn junk_never_panics() {
    for t in ["{{", "}}", "{{{{a}}", "é{{é}}", "\"", ";;;\n;;;", "email\n\"", ">é", "> ", "\u{feff}"] {
        let _ = (filled(t, &person(t, t)), html_of(t), of_lines(t), cells(t, ';'), text_of(t.as_bytes()));
    }
    let _ = text_of(&[0xff, 0xfe, 0x41]);
}

/// The app is told in the page, as text of an attribute.
#[test]
fn the_page_of_the_app_says_it_without_being_changed_by_it() {
    let s = Signature { html: "\"><script>x</script>".into(), company: true };
    let page = app("<head></head>", "a@example.org", "t", "https://w.example", Some(Some(s)), false);
    assert!(!page.contains("<script>") && page.contains("signature"), "{page}");
    assert!(!app("<head></head>", "a@example.org", "t", "https://w.example", None, false).contains("signature"));
}

/// With the Dovecot and Exim of `docs/hestia.md` › tests.
#[test]
#[ignore = "wants an IMAP and an SMTP server on this machine"]
fn a_message_goes_with_its_signature_above_what_it_quotes() {
    let port = |name: &str| std::env::var(name).unwrap().parse().unwrap();
    let f = Folder::new("sent");
    let mut g = Gateway::new(port("MAILCRAFT_TEST_IMAP"), port("MAILCRAFT_TEST_SMTP"), Site { index: "<head></head>".into(), ..Default::default() });
    g.signatures = Some(f.all());
    g.light_first = true;
    let (here, kind) = (("origin", "https://webmail.example.org"), ("content-type", "multipart/form-data; boundary=XX"));
    let r = g.handle(&ask("POST", "/sign-in", &[here], b"email=vola%40example.org&password=secret-2"));
    let cookie = header(&r, "set-cookie").unwrap().split(';').next().unwrap().to_string();
    let with = ("cookie", cookie.as_str());
    let get = |path: &str| String::from_utf8_lossy(&g.handle(&ask("GET", path, &[with, ("accept-language", "fr")], b"")).body).into_owned();
    let post = |path: &str, fields: &[(&str, &str)], from: (&str, &str)| {
        let body: String = fields.iter().map(|(n, v)| format!("--XX\r\nContent-Disposition: form-data; name=\"{n}\"\r\n\r\n{v}\r\n")).collect();
        g.handle(&ask("POST", path, &[with, kind, from, ("accept-language", "fr")], format!("{body}--XX--\r\n").as_bytes()))
    };
    let mine = "<p><b>Vola R.</b><br><a href=\"https://shop.example/\">Boutique</a></p>";
    assert_eq!(post("/m/signature", &[("written", mine)], ("origin", "https://evil.example")).status, 403);
    assert_eq!(header(&post("/m/signature", &[("written", mine)], here), "location"), Some("/m/signature?ok=1"));
    assert!(get("/m/signature").contains("/m/signature/view") && get("/m/signature/view").contains("Vola R."));
    assert!(get("/m/new").contains("name=\"sign\"") && get("/?full").contains("Boutique"));

    let subject = format!("Signée {}", mailcraft_time::now());
    let sent = post("/m/send", &[("to", "vola@example.org"), ("subject", &subject), ("text", "Bonjour"), ("sign", "1")], here);
    assert_eq!(header(&sent, "location"), Some("/m/?ok=sent"));
    let find = |mark: &str| {
        for _ in 0..40 {
            let list = get("/m/");
            if let Some((before, _)) = list.split_once(&format!("<div class=\"s\">{mark}")) {
                return before.rsplit("/m/e/").next().unwrap().split('"').next().unwrap().to_string();
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        panic!("not delivered: {mark}")
    };
    let id = find(&subject);
    let page = get(&format!("/m/e/{id}"));
    assert!(page.contains("Bonjour") && page.contains("<b>Vola R.</b>") && page.contains("href=\"https://shop.example/\""), "{page}");

    // The answer: under what is written now, above what was then.
    let sheet = get(&format!("/m/e/{id}/reply"));
    let quoted = sheet.split("<textarea").nth(1).unwrap().split_once('>').unwrap().1.split("</textarea>").next().unwrap().replace("&gt;", ">");
    let text = format!("D'accord.{}", quoted.trim_start_matches('\n').replace('\n', "\r\n"));
    let text = text.replacen("D'accord.", "D'accord.\r\n\r\n", 1);
    let r = post(
        "/m/send",
        &[("about", &id), ("how", "reply"), ("to", "vola@example.org"), ("subject", &format!("Re: {subject}")), ("text", &text), ("sign", "1")],
        here,
    );
    assert_eq!(header(&r, "location"), Some("/m/?ok=sent"));
    let page = get(&format!("/m/e/{}", find(&format!("Re: {subject}"))));
    let at = |t: &str| page.find(t).unwrap_or_else(|| panic!("{t}: {page}"));
    assert!(at("accord.") < at("<b>Vola R.</b>") && at("<b>Vola R.</b>") < at("a écrit"), "{page}");

    // The company's is not the person's to change; and none is sent when it isn't wanted.
    f.put("example.org.html", b"<p>Example SARL</p>");
    assert!(!get("/m/signature").contains("<textarea"));
    assert_eq!(header(&post("/m/signature", &[("what", "remove")], here), "location"), Some("/m/signature"));
    assert!(f.0.join("own").read_dir().unwrap().next().is_some());
    let bare = format!("Nue {}", mailcraft_time::now());
    post("/m/send", &[("to", "vola@example.org"), ("subject", &bare), ("text", "Rien")], here);
    assert!(!get(&format!("/m/e/{}", find(&bare))).contains("SARL"));
}

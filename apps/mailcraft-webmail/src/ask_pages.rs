// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The assistant's page on the phone, `/m/ask`. It works as plain HTML, by typing (or the
//! keyboard's own microphone); a small program (`apps/mailcraft-voice`) adds a microphone and
//! reading aloud. It is the one page of the phone's with a program on it, and no message's own
//! HTML is ever on it.

use crate::api::Work;
use crate::ask::{Assistant, Line, Meeting, Offer, Piece, Reply, Said, Talk, Why, agree, calendar_file, marks, touch};
use crate::gateway::{Request, Response, form};
use crate::imap::Trouble;
use crate::pages::escape;
use crate::phone::{Has, Near, No, Phone, addresses, shown};
use crate::phone_pages::{cmd, encode, icon, page};
use crate::sessions::{Session, lock};

/// Agreed: mail may go to the provider. For this browser, a year.
const AGREED: &str = "__Host-mailcraft-ai";
const CSP: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'; style-src 'self'; img-src 'self'; manifest-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";
/// Hints for each message opened, turned on. For this browser, a year.
const AUTO: &str = "__Host-mailcraft-ai-auto";
/// The one line that starts the program (as the browser app's page has one).
const START: &str = concat!(
    "import init from '/voice.js?v=",
    env!("CARGO_PKG_VERSION"),
    "';\ninit({ module_or_path: '/voice_bg.wasm?v=",
    env!("CARGO_PKG_VERSION"),
    "' });\n"
);

/// What this person said yes to for this mailbox and provider, as their browser has it.
fn mark(a: &Assistant, s: &Session) -> String {
    crate::sessions::digest(format!("{}\n{}", s.email, a.provider()).as_bytes())
}

/// What a page beside mail knows of the assistant.
pub fn near(a: &Assistant, r: &Request, s: &Session) -> Near {
    let query = form(r.query.as_bytes());
    let asked = |k: &str| query.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or_default();
    let mark = mark(a, s);
    let agreed = r.cookie(AGREED) == Some(mark.as_str());
    Near {
        agreed,
        auto: agreed && r.cookie(AUTO) == Some(mark.as_str()),
        panel: asked("ai") == "1",
        framed: r.field("sec-fetch-dest") == Some("iframe"),
        trouble: asked("hint").chars().take(10).collect(),
    }
}

/// Why there is no help, by the name an address has for it.
pub fn why_words(why: &str, french: bool) -> Option<&'static str> {
    let say = |fr: &'static str, en: &'static str| if french { fr } else { en };
    Some(match why {
        "enough" => say("Vous avez atteint la limite de demandes pour aujourd'hui.", "You have reached today's limit of requests."),
        "busy" => say("Trop de demandes en ce moment. Réessayez dans une minute.", "Too many requests right now. Try again in a minute."),
        "down" => say("L'assistant n'a pas pu répondre. Réessayez.", "The assistant couldn't answer. Try again."),
        _ => return None,
    })
}

/// The file of an event.
pub fn calendar(m: &Meeting, mark: &str) -> Response {
    Response::new(200, "text/calendar; charset=utf-8", calendar_file(m, mark)).with("content-disposition", "attachment; filename=\"rendez-vous.ics\"")
}

/// The same page in a frame beside mail: its links open in the page around it, which keeps the frame.
fn outward(html: &str) -> String {
    let mut out = String::with_capacity(html.len() + 200);
    for (n, part) in html.split("href=\"/m/e/").enumerate() {
        match part.split_once('"').filter(|_| n > 0) {
            Some((id, rest)) => out.push_str(&format!("target=\"_top\" href=\"/m/e/{id}?ai=1\"{rest}")),
            None => out.push_str(part),
        }
    }
    out.replace("href=\"/m/ask/write/", "target=\"_top\" href=\"/m/ask/write/")
}

pub fn handle(a: &Assistant, r: &Request, rest: &str, s: &Session, smtp: u16, french: bool, has: &Has) -> Response {
    let say = |fr: &'static str, en: &'static str| if french { fr } else { en };
    let failed = |t: &Trouble| match t {
        Trouble::Refused => Response::text(401, ""),
        _ => shown(
            503,
            page(
                french,
                "MailCraft",
                "<h1>MailCraft</h1>",
                &format!(
                    "<p class=\"said no\" role=\"alert\">{}</p>",
                    say("Le serveur de messagerie ne répond pas.", "The mail server doesn't answer.")
                ),
            ),
        ),
    };
    let fields = form(&r.body);
    let field = |k: &str| fields.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or_default();
    let back = || Response::to("/m/ask");
    if (r.method.as_str(), rest) == ("GET", "/start.js") {
        return Response::new(200, "text/javascript; charset=utf-8", START).with("cache-control", "public, max-age=3600");
    }
    // Whose mail it is says yes first: before that nothing goes anywhere.
    let provider = a.provider();
    let near = near(a, r, s);
    let kept = |name: &str, on: bool| {
        format!(
            "{name}={}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age={}",
            if on { mark(a, s) } else { String::new() },
            if on { 31_536_000 } else { 0 }
        )
    };
    let clean = |t: &str| t.trim().chars().filter(|c| *c == '\n' || !c.is_control()).take(4_000).collect::<String>();
    if (r.method.as_str(), rest) == ("POST", "/agree") {
        // (What was asked before the yes is asked now.)
        let said = clean(field("said"));
        if !said.is_empty()
            && let Err(t) = a.ask(s, &mut lock(&s.talk), Said::Words(said), smtp, french)
        {
            return failed(&t);
        }
        return back().with("set-cookie", kept(AGREED, true));
    }
    if !near.agreed {
        let asked = r.method == "GET" || rest.is_empty() || rest == "/hint";
        return if asked { consent(&provider, &clean(field("said")), &near, french) } else { back() };
    }
    if rest == "/auto" && r.method == "POST" {
        let id = field("e");
        let to = if crate::imap::place(id).is_some() { format!("/m/e/{id}") } else { "/m/".into() };
        return Response::to(&to).with("set-cookie", kept(AUTO, field("on") == "1"));
    }
    if rest == "/hint" || rest.starts_with("/hint/") {
        return crate::hints::handle(a, r, rest, s, smtp, french, has, &near);
    }
    let mut talk = lock(&s.talk);
    match (r.method.as_str(), rest) {
        ("GET", "" | "/") => {
            if let Some((_, id)) = form(r.query.as_bytes()).iter().find(|(k, _)| k == "about") {
                talk.about = if crate::imap::place(id).is_some() { id.clone() } else { String::new() };
            }
            sheet(&talk, french, has.voice, near.framed)
        }
        ("POST", "" | "/") => {
            let said = clean(field("said"));
            if said.is_empty() {
                return back();
            }
            // (The button of one message names it by its number, which two alike don't share.)
            let said = match field("n").parse::<usize>() {
                Ok(n) if n > 0 && n <= talk.told.len() => format!("{said} [#{n}]"),
                _ => said,
            };
            match a.ask(s, &mut talk, Said::Words(said), smtp, french) {
                Ok(()) => back(),
                Err(t) => failed(&t),
            }
        }
        ("POST", "/voice") => match a.ask(s, &mut talk, Said::Sound(r.body.clone()), smtp, french) {
            Ok(()) => back(),
            Err(t) => failed(&t),
        },
        ("POST", "/new") => {
            *talk = Talk::default();
            back()
        }
        ("POST", "/do") => {
            let mut desk = lock(&s.desk);
            let mut p =
                Phone { w: Work::new(&mut desk, s, smtp), french, helped: true, signatures: has.signatures, light: has.light, near: near.clone() };
            match field("n").parse().map_err(|_| No::NotFound).and_then(|n| agree(&mut p, &mut talk, n)) {
                Err(No::Server(t)) => failed(&t),
                _ => back(),
            }
        }
        ("POST", "/touch") => {
            let mut desk = lock(&s.desk);
            let mut p =
                Phone { w: Work::new(&mut desk, s, smtp), french, helped: true, signatures: has.signatures, light: has.light, near: near.clone() };
            match field("n").parse().map_err(|_| No::NotFound).and_then(|n| touch(&mut p, &mut talk, n, field("what"))) {
                Err(No::Server(t)) => failed(&t),
                _ => back(),
            }
        }
        ("GET", path) if path.starts_with("/event/") => {
            let n = path.strip_prefix("/event/").and_then(|n| n.strip_suffix(".ics")).and_then(|n| n.parse::<usize>().ok());
            match n.and_then(|n| talk.offers.get(n)) {
                Some(Offer::Meet(m, _)) => calendar(m, &format!("{}{path}{}", s.email, m.title)),
                _ => back(),
            }
        }
        ("GET", path) => {
            let offer = path.strip_prefix("/write/").and_then(|n| talk.offers.get(n.parse::<usize>().ok()?)).cloned();
            let Some(Offer::Write { to, cc, subject, text, about, how }) = offer else { return back() };
            drop(talk);
            let mut desk = lock(&s.desk);
            let mut p =
                Phone { w: Work::new(&mut desk, s, smtp), french, helped: true, signatures: has.signatures, light: has.light, near: near.clone() };
            let mut m = match how.as_str() {
                "" => mailcraft_mime::Message::default(),
                how => match p.answer_to(&about, how) {
                    Ok((m, _)) => m,
                    Err(No::Server(t)) => return failed(&t),
                    Err(No::NotFound) => return back(),
                },
            };
            m.body.text = format!("{text}{}", m.body.text);
            // (An answer goes to whom it answers, whatever address the model gave.)
            if how.is_empty() {
                (m.to, m.cc, m.subject) = (addresses(&to), addresses(&cc), subject);
            }
            p.writing(&about, &how, &m, &[], None)
        }
        _ => Response::text(404, "nothing here"),
    }
}

fn consent(provider: &str, said: &str, near: &Near, french: bool) -> Response {
    let who = escape(provider);
    let text = if french {
        format!(
            "<h2>Demander à l'IA</h2><p>Écrivez ou dites ce que vous voulez : « résume mes mails non lus », « range les newsletters », « réponds à Vola que c'est d'accord ».</p>\
             <p>Pour répondre, l'assistant envoie à <b>{who}</b> votre demande (ou votre enregistrement) et les messages qu'il doit lire. Rien n'est envoyé tant que vous ne demandez rien.</p>\
             <p>Il ne peut ni envoyer un mail ni supprimer définitivement : il propose, vous décidez.</p>"
        )
    } else {
        format!(
            "<h2>Ask the AI</h2><p>Write or say what you want: \"sum up my unread mail\", \"file the newsletters\", \"tell Vola it's fine\".</p>\
             <p>To answer, the assistant sends <b>{who}</b> your request (or your recording) and the messages it has to read. Nothing is sent until you ask for something.</p>\
             <p>It can't send mail or delete for good: it proposes, you decide.</p>"
        )
    };
    let (yes, title, back) = if french { ("J'accepte", "Assistant", "Retour") } else { ("I agree", "Assistant", "Back") };
    let main = format!(
        "<section class=\"sheet\"><div class=\"pad\">{text}<form method=\"post\" action=\"/m/ask/agree\"><input type=\"hidden\" name=\"said\" value=\"{}\"><button class=\"go\">{yes}</button></form></div></section>",
        escape(said)
    );
    let to = if near.framed { String::new() } else { format!("<a href=\"/m/\" aria-label=\"{back}\">{}</a>", icon("back")) };
    shown(200, page(french, title, &format!("{to}<h1>{title}</h1>"), &main)).framed()
}

/// `text` without its marks.
fn words_of(text: &str) -> String {
    marks(text).into_iter().filter_map(|p| if let Piece::Words(w) = p { Some(w) } else { None }).collect()
}

fn sheet(talk: &Talk, french: bool, voice: bool, framed: bool) -> Response {
    let say = |fr: &'static str, en: &'static str| if french { fr } else { en };
    let mut main = String::from("<section class=\"sheet\"><div class=\"talk\" aria-live=\"polite\">");
    let last = talk.lines.iter().rposition(|l| matches!(l, Line::Reply(_)));
    for (at, line) in talk.lines.iter().enumerate() {
        match line {
            Line::You(t) => main.push_str(&format!("<div class=\"you\">{}</div>", escape(words_of(t).trim()))),
            Line::Did(looked, opened) => main.push_str(&format!("<p class=\"did\">{}{}</p>", icon("search"), did(*looked, *opened, french))),
            Line::Reply(r) => main.push_str(&answer(r, talk, Some(at) == last, &say)),
            Line::Trouble(why) => {
                let text = match why {
                    Why::Enough => say("Vous avez atteint la limite de demandes pour aujourd'hui.", "You have reached today's limit of requests."),
                    Why::Busy => {
                        say("Trop de demandes en ce moment. Réessayez dans une minute.", "Too many requests right now. Try again in a minute.")
                    }
                    Why::NothingHeard => {
                        say("Je n'ai rien entendu. Réessayez plus près du micro.", "I heard nothing. Try again closer to the microphone.")
                    }
                    Why::Down => say(
                        "L'assistant ne répond pas. Réessayez, ou prévenez la personne qui gère le serveur.",
                        "The assistant doesn't answer. Try again, or tell whoever runs the server.",
                    ),
                };
                main.push_str(&format!("<div class=\"said no\" role=\"alert\">{text}</div>"));
            }
            Line::Offer(n) => {
                if let Some(o) = talk.offers.get(*n) {
                    main.push_str(&card(*n, o, talk, french));
                }
            }
        }
    }
    main.push_str("</div>");
    // What it thinks comes next, after its last answer; to begin with, what most people ask.
    if let Some(Line::Reply(r)) = talk.lines.last()
        && !r.next.is_empty()
    {
        main.push_str("<form class=\"quick\" method=\"post\" action=\"/m/ask\">");
        r.next.iter().for_each(|q| main.push_str(&format!("<button name=\"said\" value=\"{0}\">{0}</button>", escape(q))));
        main.push_str("</form>");
    }
    let quick: &[&str] = if !talk.lines.is_empty() && talk.about.is_empty() {
        &[]
    } else if talk.about.is_empty() {
        if french {
            &["Résume mes mails non lus", "Qu'est-ce qui est urgent ?", "Qui attend une réponse de moi ?", "Propose d'archiver les newsletters"]
        } else {
            &["Sum up my unread mail", "What is urgent?", "Who is waiting for my answer?", "Propose archiving the newsletters"]
        }
    } else if french {
        &["Résume ce message", "Prépare une réponse dans mon style", "Réponds que je suis d'accord", "Où ranger ce message ?"]
    } else {
        &["Sum up this message", "Draft an answer in my style", "Answer that I agree", "Where should this message go?"]
    };
    if !quick.is_empty() {
        main.push_str("<form class=\"quick\" method=\"post\" action=\"/m/ask\">");
        quick.iter().for_each(|q| main.push_str(&format!("<button name=\"said\" value=\"{0}\">{0}</button>", escape(q))));
        main.push_str("</form>");
    }
    let (wait, speak) = (say("Je réfléchis…", "Thinking…"), say("Parler", "Speak"));
    main.push_str(&format!(
        "<p id=\"wait\" class=\"said\" role=\"status\" hidden>{wait}</p>\
         <p id=\"trouble\" class=\"said no\" role=\"alert\" hidden data-denied=\"{}\" data-lost=\"{}\"></p>\
         <form class=\"askbar\" method=\"post\" action=\"/m/ask\"><textarea name=\"said\" required maxlength=\"4000\" aria-label=\"{ask}\" placeholder=\"{ask}\"></textarea>\
         <div class=\"askrow\"><button type=\"button\" id=\"mic\" hidden data-to=\"/m/ask/voice\" data-speak=\"{speak}\" data-stop=\"{}\">{}<span id=\"mic-label\">{speak}</span></button>\
         <button class=\"go\">{}</button></div></form>",
        say("Le micro n'est pas autorisé. Autorisez-le dans les réglages du navigateur, ou utilisez le micro du clavier.", "The microphone isn't allowed. Allow it in the browser's settings, or use the keyboard's."),
        say("L'enregistrement n'est pas parti. Vérifiez la connexion et réessayez.", "The recording wasn't sent. Check the connection and try again."),
        say("Envoyer", "Send"),
        icon("mic"),
        cmd("send", say("Demander", "Ask")),
        ask = say("Écrivez votre demande", "Write your request"),
    ));
    if !talk.lines.is_empty() {
        let listen = if last.is_some() {
            format!("<button type=\"button\" id=\"listen\" hidden>{}</button>", cmd("speaker", say("Écouter", "Listen")))
        } else {
            String::new()
        };
        main.push_str(&format!(
            "<form class=\"quick\" method=\"post\" action=\"/m/ask/new\">{listen}<button>{}</button></form>",
            say("Nouvelle conversation", "New conversation")
        ));
    }
    main.push_str("</section>");
    if voice {
        main.push_str("<script type=\"module\" src=\"/m/ask/start.js\"></script>");
    }
    let back = if talk.about.is_empty() { "/m/".to_string() } else { format!("/m/e/{}", escape(&talk.about)) };
    let mut bar = format!("<a href=\"{back}\" aria-label=\"{}\">{}</a>", say("Retour", "Back"), icon("back"));
    if framed {
        (main, bar) = (outward(&main), String::new());
    }
    let mut r = shown(200, page(french, "Assistant", &format!("{bar}<h1>Assistant</h1>"), &main));
    if voice {
        r.fields.retain(|(k, _)| *k != "content-security-policy");
        r = r.with("content-security-policy", CSP);
    }
    r.framed()
}

type Say<'a> = &'a dyn Fn(&'static str, &'static str) -> &'static str;

/// What it looked at, in words.
fn did(looked: usize, opened: usize, french: bool) -> String {
    let many = |n: usize, one: &str, more: &str| format!("{n} {}", if n < 2 { one } else { more });
    let (a, b) = if french {
        (many(looked, "recherche", "recherches"), many(opened, "message lu", "messages lus"))
    } else {
        (format!("{looked} search{}", if looked == 1 { "" } else { "es" }), format!("{opened} message{} read", if opened == 1 { "" } else { "s" }))
    };
    match (looked, opened) {
        (_, 0) => a,
        (0, _) => b,
        _ => format!("{a} · {b}"),
    }
}

/// An answer: its words, with each message it speaks of a touch away, and what can be done to it.
fn answer(r: &Reply, talk: &Talk, last: bool, say: Say) -> String {
    let told = |n: usize| n.checked_sub(1).and_then(|n| talk.told.get(n));
    let mut out = format!("<div{}>", if last { " id=\"last\"" } else { "" });
    for piece in marks(&r.text) {
        match piece {
            Piece::Words(t) => out.push_str(&escape(t)),
            // (No words in the link: the answer is read aloud too.)
            Piece::Marks(all) => all.iter().filter_map(|n| told(*n)).for_each(|t| {
                let title = escape(&format!("{} {} · {}", say("Ouvrir :", "Open:"), t.who, t.subject));
                out.push_str(&format!("<a class=\"mark\" href=\"/m/e/{}\" title=\"{title}\" aria-label=\"{title}\">{}</a>", t.id, icon("open")));
            }),
        }
    }
    out.push_str("</div>");
    let cards: Vec<_> = r.about.iter().filter_map(|n| Some((*n, told(*n)?))).collect();
    if cards.is_empty() {
        return out;
    }
    out.push_str("<ul class=\"refs\">");
    for (n, t) in cards {
        out.push_str(&format!(
            "<li><a href=\"/m/e/{}\"><b>{}</b><time>{}</time><span>{}</span></a>",
            t.id,
            escape(&t.who),
            escape(&t.when),
            escape(if t.subject.is_empty() { say("(sans objet)", "(no subject)") } else { &t.subject })
        ));
        let done = match t.done.as_deref() {
            Some("archive") => say("Archivé", "Archived"),
            Some("trash") => say("Mis à la corbeille", "Deleted"),
            Some("flag") => say("Suivi", "Flagged"),
            Some(_) => say("Marqué comme lu", "Marked as read"),
            None => "",
        };
        // (Only the last answer has buttons: those before are what was said.)
        if !done.is_empty() {
            out.push_str(&format!("<p class=\"did\">{}{done}</p>", icon("check")));
        } else if last {
            let ask = escape(&format!("{} {} : « {} »", say("Prépare une réponse à", "Draft an answer to"), t.who, t.subject));
            out.push_str(&format!(
                "<div class=\"ribbon\"><form method=\"post\" action=\"/m/ask\"><input type=\"hidden\" name=\"n\" value=\"{n}\"><button name=\"said\" value=\"{ask}\">{}</button></form>\
                 <form method=\"post\" action=\"/m/ask/touch\"><input type=\"hidden\" name=\"n\" value=\"{n}\"><button name=\"what\" value=\"archive\">{}</button>\
                 <button name=\"what\" value=\"read\">{}</button><button name=\"what\" value=\"flag\">{}</button></form></div>",
                cmd("reply", say("Répondre", "Reply")),
                cmd("archive", say("Archiver", "Archive")),
                cmd("read", say("Lu", "Read")),
                cmd("flag", say("Suivre", "Flag")),
            ));
        }
        out.push_str("</li>");
    }
    out.push_str("</ul>");
    out
}

/// The day and the hours of an event, as people write them.
pub fn hours(m: &Meeting, french: bool) -> String {
    let day = |d: mailcraft_time::Date| if french { format!("{:02}/{:02}/{}", d.day, d.month, d.year) } else { d.iso() };
    let time = |t: mailcraft_time::DateTime| format!("{:02}:{:02}", t.hour, t.minute);
    match (m.whole_day, m.start.date == m.end.date) {
        (true, true) => day(m.start.date),
        (true, false) => format!("{} – {}", day(m.start.date), day(m.end.date)),
        (false, true) => format!("{} · {} – {}", day(m.start.date), time(m.start), time(m.end)),
        (false, false) => format!("{} {} – {} {}", day(m.start.date), time(m.start), day(m.end.date), time(m.end)),
    }
}

/// Google Calendar's page with the event filled in. It goes there when it is touched, not before.
pub fn google(m: &Meeting) -> String {
    let day = |d: mailcraft_time::Date| d.iso().replace('-', "");
    let time = |t: mailcraft_time::DateTime| format!("{}T{:02}{:02}00", day(t.date), t.hour, t.minute);
    let dates =
        if m.whole_day { format!("{}/{}", day(m.start.date), day(m.end.date.add_days(1))) } else { format!("{}/{}", time(m.start), time(m.end)) };
    let notes: String = m.notes.chars().take(800).collect();
    format!(
        "https://calendar.google.com/calendar/render?action=TEMPLATE&text={}&dates={dates}&location={}&details={}",
        encode(&m.title),
        encode(&m.place),
        encode(&notes)
    )
}

/// What the assistant offers, and the button that agrees.
fn card(n: usize, offer: &Offer, talk: &Talk, french: bool) -> String {
    let say = |fr: &'static str, en: &'static str| if french { fr } else { en };
    match offer {
        Offer::Change { what, ids, to, subjects, done } => {
            let place = to.as_ref().map(|(_, name)| escape(name)).unwrap_or_default();
            let count = ids.len();
            let what = match what.as_str() {
                "archive" => say("Archiver", "Archive").to_string(),
                "trash" => say("Mettre à la corbeille", "Delete").into(),
                "move" => format!("{} « {place} »", say("Déplacer vers", "Move to")),
                "flag" => say("Suivre", "Flag").into(),
                "unflag" => say("Ne plus suivre", "Unflag").into(),
                "read" => say("Marquer comme lu", "Mark as read").into(),
                _ => say("Marquer comme non lu", "Mark as unread").into(),
            };
            let mut out = format!("<div class=\"card\"><b>{what} ({count})</b><ul>");
            subjects.iter().take(8).for_each(|s| out.push_str(&format!("<li>{}</li>", escape(s))));
            if count > 8 {
                out.push_str(&format!("<li>+ {}</li>", count - 8));
            }
            out.push_str("</ul>");
            match done {
                Some(d) => out.push_str(&format!("{} ({d})", say("Fait", "Done"))),
                None => out.push_str(&format!(
                    "<form method=\"post\" action=\"/m/ask/do\"><button class=\"go\" name=\"n\" value=\"{n}\">{}</button></form>",
                    say("Appliquer", "Apply")
                )),
            }
            out.push_str("</div>");
            out
        }
        Offer::Meet(m, from) => {
            let place = if m.place.is_empty() { String::new() } else { format!("<br>{}", escape(&m.place)) };
            let notes = if m.notes.trim().is_empty() { String::new() } else { format!("<p>{}</p>", escape(&m.notes)) };
            let from = from.and_then(|n| talk.told.get(n.checked_sub(1)?));
            let from = from.map(|t| format!("<a href=\"/m/e/{}\">{}</a>", t.id, say("Voir le mail", "See the message"))).unwrap_or_default();
            format!(
                "<div class=\"card\"><b>{}{}</b><br>{}{place}{notes}<div class=\"act\"><a class=\"go\" href=\"/m/ask/event/{n}.ics\">{}</a>\
                 <a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">Google Agenda</a>{from}</div></div>",
                icon("calendar"),
                escape(&m.title),
                hours(m, french),
                say("Ajouter à mon agenda", "Add to my calendar"),
                escape(&google(m)),
            )
        }
        Offer::Write { to, subject, text, how, .. } => {
            let head = if how.is_empty() { format!("{} · {}", escape(to), escape(subject)) } else { say("Réponse", "Answer").to_string() };
            format!(
                "<div class=\"card\"><b>{head}</b><p>{}</p><a class=\"go\" href=\"/m/ask/write/{n}\">{}</a></div>",
                escape(text),
                say("Relire et envoyer", "Read and send")
            )
        }
    }
}

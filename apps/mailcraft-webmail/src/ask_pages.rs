// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The assistant's page on the phone, `/m/ask`. It works as plain HTML, by typing (or the
//! keyboard's own microphone); a small program (`apps/mailcraft-voice`) adds a microphone and
//! reading aloud. It is the one page of the phone's with a program on it, and no message's own
//! HTML is ever on it.

use crate::api::Work;
use crate::ask::{Assistant, Line, Offer, Said, Talk, Why, agree};
use crate::gateway::{Request, Response, form};
use crate::imap::Trouble;
use crate::pages::escape;
use crate::phone::{Has, No, Phone, addresses, shown};
use crate::phone_pages::{cmd, icon, page};
use crate::sessions::{Session, lock};

/// Agreed: mail may go to the provider. For this browser, a year.
const AGREED: &str = "__Host-mailcraft-ai";
const CSP: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'; style-src 'self'; img-src 'self'; manifest-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";
/// The one line that starts the program (as the browser app's page has one).
const START: &str = concat!(
    "import init from '/voice.js?v=",
    env!("CARGO_PKG_VERSION"),
    "';\ninit({ module_or_path: '/voice_bg.wasm?v=",
    env!("CARGO_PKG_VERSION"),
    "' });\n"
);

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
    let agreed = r.cookie(AGREED) == Some(crate::sessions::digest(format!("{}\n{provider}", s.email).as_bytes()).as_str());
    if (r.method.as_str(), rest) == ("POST", "/agree") {
        let mark = crate::sessions::digest(format!("{}\n{provider}", s.email).as_bytes());
        return back().with("set-cookie", format!("{AGREED}={mark}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=31536000"));
    }
    if !agreed {
        return if r.method == "GET" { consent(&provider, french, has.administers) } else { back() };
    }
    let mut talk = lock(&s.talk);
    match (r.method.as_str(), rest) {
        ("GET", "" | "/") => {
            if let Some((_, id)) = form(r.query.as_bytes()).iter().find(|(k, _)| k == "about") {
                talk.about = if crate::imap::place(id).is_some() { id.clone() } else { String::new() };
            }
            sheet(&talk, french, has.voice, has.administers)
        }
        ("POST", "" | "/") => {
            let said: String = field("said").trim().chars().filter(|c| *c == '\n' || !c.is_control()).take(4_000).collect();
            if said.is_empty() {
                return back();
            }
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
                Phone { w: Work::new(&mut desk, s, smtp), french, helped: true, administers: false, signatures: has.signatures, light: has.light };
            match field("n").parse().map_err(|_| No::NotFound).and_then(|n| agree(&mut p, &mut talk, n)) {
                Err(No::Server(t)) => failed(&t),
                _ => back(),
            }
        }
        ("GET", path) => {
            let offer = path.strip_prefix("/write/").and_then(|n| talk.offers.get(n.parse::<usize>().ok()?)).cloned();
            let Some(Offer::Write { to, cc, subject, text, about, how }) = offer else { return back() };
            drop(talk);
            let mut desk = lock(&s.desk);
            let mut p =
                Phone { w: Work::new(&mut desk, s, smtp), french, helped: true, administers: false, signatures: has.signatures, light: has.light };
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

/// The way to the settings, for whom they are.
fn settings(french: bool, administers: bool) -> String {
    let label = if french { "Réglages de l'assistant" } else { "Assistant settings" };
    if administers { format!("<p class=\"pad\"><a href=\"/m/assistant-settings\">{label}</a></p>") } else { String::new() }
}

fn consent(provider: &str, french: bool, administers: bool) -> Response {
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
        "<section class=\"sheet\"><div class=\"pad\">{text}<form method=\"post\" action=\"/m/ask/agree\"><button class=\"go\">{yes}</button></form></div>{}</section>",
        settings(french, administers)
    );
    shown(200, page(french, title, &format!("<a href=\"/m/\" aria-label=\"{back}\">{}</a><h1>{title}</h1>", icon("back")), &main))
}

fn sheet(talk: &Talk, french: bool, voice: bool, administers: bool) -> Response {
    let say = |fr: &'static str, en: &'static str| if french { fr } else { en };
    let mut main = String::from("<section class=\"sheet\"><div class=\"talk\" aria-live=\"polite\">");
    let last = talk.lines.iter().rposition(|l| matches!(l, Line::Reply(_)));
    for (at, line) in talk.lines.iter().enumerate() {
        match line {
            Line::You(t) => main.push_str(&format!("<div class=\"you\">{}</div>", escape(t))),
            Line::Reply(t) if Some(at) == last => main.push_str(&format!("<div id=\"last\">{}</div>", escape(t))),
            Line::Reply(t) => main.push_str(&format!("<div>{}</div>", escape(t))),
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
                    main.push_str(&card(*n, o, &say));
                }
            }
        }
    }
    main.push_str("</div>");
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
    main.push_str(&settings(french, administers));
    main.push_str("</section>");
    if voice {
        main.push_str("<script type=\"module\" src=\"/m/ask/start.js\"></script>");
    }
    let back = if talk.about.is_empty() { "/m/".to_string() } else { format!("/m/e/{}", escape(&talk.about)) };
    let bar = format!("<a href=\"{back}\" aria-label=\"{}\">{}</a><h1>Assistant</h1>", say("Retour", "Back"), icon("back"));
    let mut r = shown(200, page(french, "Assistant", &bar, &main));
    if voice {
        r.fields.retain(|(k, _)| *k != "content-security-policy");
        r = r.with("content-security-policy", CSP);
    }
    r
}

/// What the assistant offers, and the button that agrees.
fn card(n: usize, offer: &Offer, say: &dyn Fn(&'static str, &'static str) -> &'static str) -> String {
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

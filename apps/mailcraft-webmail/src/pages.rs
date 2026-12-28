// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The sign-in page, which has no script, and the app's page with who is signed in written in.

use serde_json::json;

use crate::signatures::Signature;

pub const STYLE: &str = "\
:root{color-scheme:light dark}\
body{margin:0;min-height:100vh;display:grid;place-items:center;font:16px/1.5 Inter,\"Segoe UI\",system-ui,sans-serif;background:#f2f4f7;color:#1d2330}\
main{width:min(22rem,calc(100vw - 3rem))}\
h1{font-size:1.6rem;margin:0 0 .25rem}\
p{margin:0 0 1.5rem;color:#5a6275}\
label{display:block;font-weight:600;margin:0 0 1rem}\
input{box-sizing:border-box;display:block;width:100%;margin-top:.3rem;padding:.65rem .75rem;font:inherit;border:1px solid #b9c0ce;border-radius:4px;background:#fff;color:inherit}\
input:focus-visible,button:focus-visible{outline:3px solid #7aa7f0;outline-offset:1px}\
button{width:100%;padding:.7rem;font:inherit;font-weight:600;border:0;border-radius:4px;background:#0f68f0;color:#fff;cursor:pointer}\
button:hover{background:#0634c4}\
.no{padding:.6rem .75rem;border-radius:4px;background:#fbe4e4;color:#8d1f1f}\
small{display:block;margin-top:1.25rem;color:#5a6275}\
@media(prefers-color-scheme:dark){body{background:#18181a;color:#eeeef0}p,small{color:#b6b6bc}input{background:#222224;border-color:#84848b}.no{background:#4a1f24;color:#ffd6d6}}";

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// Why the sign-in page is shown again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    Wrong,
    TooMany,
    Unreachable,
}

pub fn sign_in(french: bool, email: &str, no: Option<No>, light: bool) -> String {
    let say = |fr: &'static str, en: &'static str| if french { fr } else { en };
    let why = match no {
        None => String::new(),
        Some(no) => {
            let text = match no {
                No::Wrong => say("Adresse ou mot de passe incorrect.", "The address or the password is wrong."),
                No::TooMany => say("Trop d'essais. Réessayez dans 15 minutes.", "Too many tries. Try again in 15 minutes."),
                No::Unreachable => say(
                    "Le serveur de messagerie ne répond pas. Réessayez dans un instant.",
                    "The mail server doesn't answer. Try again in a moment.",
                ),
            };
            format!("<p class=\"no\" role=\"alert\">{text}</p>")
        }
    };
    let focus = |here: bool| if here { " autofocus" } else { "" };
    format!(
        "<!DOCTYPE html><html lang=\"{}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>MailCraft</title><link rel=\"stylesheet\" href=\"sign-in.css\"></head><body><main><h1>MailCraft</h1><p>{}</p>{why}\
         <form method=\"post\" action=\"sign-in\">\
         <label>{}<input name=\"email\" type=\"email\" autocomplete=\"username\" required maxlength=\"254\" value=\"{}\"{}></label>\
         <label>{}<input name=\"password\" type=\"password\" autocomplete=\"current-password\" required maxlength=\"1000\"{}></label>\
         <button>{}</button></form><small>{}</small></main></body></html>",
        say("fr", "en"),
        say("Connectez-vous à votre boîte mail.", "Sign in to your mailbox."),
        say("Adresse e-mail", "Email address"),
        escape(email),
        focus(email.is_empty()),
        say("Mot de passe", "Password"),
        focus(!email.is_empty()),
        say("Se connecter", "Sign in"),
        if light {
            say("Sur un ordinateur partagé, déconnectez-vous en partant.", "On a shared computer, sign out when you leave.")
        } else {
            say(
                "Sur un ordinateur partagé, déconnectez-vous en partant : le courrier lu est gardé dans ce navigateur jusque-là.",
                "On a shared computer, sign out when you leave: the mail you read is kept in this browser until then.",
            )
        },
    )
}

/// `index.html` for the person signed in: the app reads whom to open, and with what, from it.
///
/// With `signature`, what they sign with too (`Some(None)`: nothing, any more).
pub fn app(index: &str, email: &str, token: &str, origin: &str, signature: Option<Option<Signature>>, assistant: bool) -> String {
    let mut told = json!({"email": email, "session": format!("{origin}/jmap/session"), "token": token, "signOut": "sign-out"});
    if assistant {
        // (The phone's page of it, which works on any screen.)
        told["assistant"] = json!("m/ask");
    }
    if let Some(s) = signature {
        told["signature"] = s.map_or(json!({}), |s| json!({"html": s.html, "text": s.text(), "company": s.company}));
    }
    let told = told.to_string();
    // (The assistant opens beside the app: see `panel.js`.)
    let panel = if assistant { "<link rel=\"stylesheet\" href=\"assistant-panel.css\"><script src=\"assistant-panel.js\"></script>" } else { "" };
    let meta = format!("<meta name=\"mailcraft-host\" content=\"{}\">{panel}", escape(&told));
    match index.split_once("</head>") {
        Some((head, rest)) => format!("{head}{meta}</head>{rest}"),
        None => format!("{meta}{index}"),
    }
}

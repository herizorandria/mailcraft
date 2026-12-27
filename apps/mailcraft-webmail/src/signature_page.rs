// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! `/m/signature`: what this person signs with, written in lines, or brought as the HTML that a
//! signature program (Letsignit, say) made.

use crate::gateway::{Request, Response};
use crate::pages::escape;
use crate::phone::{parts, shown};
use crate::phone_pages::{icon, page};
use crate::signatures::{No, Signatures, text_of};

/// (The preview is a page in the page, below.)
const CSP: &str = "default-src 'none'; style-src 'self'; img-src 'self'; manifest-src 'self'; frame-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";
/// The preview: the cleaned signature alone. It runs nothing and leads nowhere; its pictures come
/// from where it says, for it is this person's own, or the company's.
const VIEW: &str =
    "default-src 'none'; style-src 'unsafe-inline'; img-src https: data:; base-uri 'none'; form-action 'none'; frame-ancestors 'self'; sandbox";

pub fn handle(all: &Signatures, email: &str, r: &Request, rest: &str, french: bool) -> Response {
    match (r.method.as_str(), rest) {
        ("GET", "" | "/") => sheet(all, email, french, r.query == "ok=1", None),
        ("GET", "/view") => {
            let html = all.of(email).map(|s| {
                let (mut html, pictures) = s.parts("invalid", 0);
                // (A picture written into it is a part of a message; here there is none.)
                for p in &pictures {
                    html = html.replace(
                        &format!("cid:{}", p.content_id),
                        &format!("data:{};base64,{}", p.mime, mailcraft_charset::base64::STANDARD.encode(p.data.as_slice())),
                    );
                }
                html
            });
            let html = html.unwrap_or_default();
            let html = format!(
                "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"></head><body style=\"background:#fff;color:#000;font-family:sans-serif\">{html}</body></html>"
            );
            Response::new(200, "text/html; charset=utf-8", html).with("content-security-policy", VIEW)
        }
        ("POST", "" | "/") => {
            let Some(parts) = parts(r.field("content-type").unwrap_or_default(), &r.body) else { return Response::to("/m/signature") };
            let field = |k: &str| parts.iter().find(|p| p.name == k).map(|p| p.data.as_slice()).unwrap_or_default();
            if all.of(email).is_some_and(|s| s.company) {
                return Response::to("/m/signature");
            }
            let (file, written) = (field("file"), String::from_utf8_lossy(field("written")).into_owned());
            let text = if file.is_empty() { written } else { text_of(file) };
            let done = if field("what") == b"remove" { all.remove(email) } else { all.set(email, &text) };
            match done {
                Ok(()) => Response::to("/m/signature?ok=1"),
                Err(no) => sheet(all, email, french, false, Some((no, &text))),
            }
        }
        _ => Response::text(404, "nothing here"),
    }
}

fn sheet(all: &Signatures, email: &str, french: bool, kept: bool, no: Option<(No, &str)>) -> Response {
    let say = |fr: &'static str, en: &'static str| if french { fr } else { en };
    let now = all.of(email);
    let company = now.as_ref().is_some_and(|s| s.company);
    let mut main = String::new();
    if let Some((no, _)) = no {
        let why = match no {
            No::TooLong => say(
                "Cette signature est trop lourde (64 Ko au plus). Mettez vos images en ligne et gardez leur adresse https dans le code.",
                "This signature is too large (64 KB at most). Put its pictures on the web and keep their https address in the code.",
            ),
            No::Empty => say("Il n'y a rien à montrer dans cette signature.", "There is nothing to show in this signature."),
            No::Disk => {
                say("Le serveur n'a pas pu l'enregistrer. Prévenez la personne qui le gère.", "The server couldn't keep it. Tell whoever runs it.")
            }
        };
        main.push_str(&format!("<p class=\"said no\" role=\"alert\">{why}</p>"));
    } else if kept {
        main.push_str(&format!("<p class=\"said\" role=\"status\">{}</p>", say("C'est enregistré.", "Saved.")));
    }
    if now.is_some() {
        main.push_str(&format!(
            "<div class=\"pad\"><p class=\"n\">{}</p><iframe class=\"sign\" src=\"/m/signature/view\" sandbox title=\"{}\"></iframe></div>",
            say("Ajoutée à vos nouveaux messages et à vos réponses :", "Added to your new messages and your answers:"),
            say("Aperçu de la signature", "Preview of the signature"),
        ));
    }
    if company {
        main.push_str(&format!(
            "<p class=\"said\">{}</p>",
            say(
                "Cette signature est celle de votre entreprise. Pour la changer, demandez à la personne qui gère la messagerie.",
                "This signature is your company's. To change it, ask whoever runs the mail.",
            )
        ));
    } else {
        let text = no.map_or_else(|| now.as_ref().map(|s| s.html.clone()).unwrap_or_default(), |(_, text)| text.to_string());
        main.push_str(&format!(
            "<form class=\"pad\" method=\"post\" action=\"/m/signature\" enctype=\"multipart/form-data\">\
             <label>{}<textarea class=\"short\" name=\"written\" autocapitalize=\"sentences\" placeholder=\"{}\">\n{}</textarea></label>\
             <label>{}<input type=\"file\" name=\"file\" accept=\".html,.htm,.txt,text/html,text/plain\"></label>\
             <div class=\"askrow\">",
            say("Vos lignes, ou le code HTML de votre signature", "Your lines, or your signature's HTML code"),
            say("Rado Andria&#10;Gérant, Boutique&#10;034 00 000 00", "Rado Andria&#10;Manager, Shop&#10;034 00 000 00"),
            escape(&text.chars().take(200_000).collect::<String>()),
            say(
                "Ou un fichier .html (Letsignit, Outlook, un générateur de signatures…)",
                "Or an .html file (Letsignit, Outlook, a signature maker…)"
            ),
        ));
        if now.is_some() {
            main.push_str(&format!("<button name=\"what\" value=\"remove\" formnovalidate>{}</button>", say("Retirer", "Remove")));
        }
        main.push_str(&format!("<button class=\"go\" name=\"what\" value=\"keep\">{}</button></div></form>", say("Enregistrer", "Save")));
    }
    let title = "Signature";
    let bar = format!("<a href=\"/m/folders\" aria-label=\"{}\">{}</a><h1>{title}</h1>", say("Retour", "Back"), icon("back"));
    let mut out = shown(if no.is_some() { 422 } else { 200 }, page(french, title, &bar, &format!("<section class=\"sheet\">{main}</section>")));
    out.fields.retain(|(k, _)| *k != "content-security-policy");
    out.with("content-security-policy", CSP)
}

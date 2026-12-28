// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The MCP servers of the assistant, on its settings page: typed by whoever runs the mail, tried
//! before they are kept, and their keys never shown again.

use serde_json::{Value, json};

use crate::mcp_client::{Fault, Server, is_safe};
use crate::pages::escape;

/// The most servers.
pub const MOST: usize = 8;

#[derive(Clone, Copy)]
pub enum Said {
    Added(usize),
    Removed,
    Name,
    Address,
    Many,
    No(Fault),
    Disk,
}

pub fn read(text: &[u8]) -> Vec<Server> {
    let all: Value = serde_json::from_slice(text).unwrap_or_default();
    let one = |s: &Value| {
        let (name, url) = (s["name"].as_str()?, s["url"].as_str()?);
        (!name.is_empty() && is_safe(url)).then(|| Server::new(name, url, s["key"].as_str().unwrap_or_default()))
    };
    all.as_array().into_iter().flatten().filter_map(one).take(MOST).collect()
}

pub fn write(all: &[Server]) -> String {
    json!(all.iter().map(|s| json!({"name": s.name, "url": s.url, "key": s.key()})).collect::<Vec<_>>()).to_string()
}

/// The server typed, once it has listed its tools.
pub fn typed(name: &str, url: &str, key: &str, now: &[Server]) -> Result<(Server, usize), Said> {
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(40).collect();
    if !name.chars().any(|c| c.is_ascii_alphanumeric()) || now.iter().any(|s| s.name.eq_ignore_ascii_case(&name)) {
        return Err(Said::Name);
    }
    if !is_safe(url) {
        return Err(Said::Address);
    }
    if now.len() >= MOST {
        return Err(Said::Many);
    }
    if key.len() > 4_000 || !key.chars().all(|c| c.is_ascii_graphic()) {
        return Err(Said::No(Fault::Refused));
    }
    let server = Server::new(&name, url, key);
    let tools = server.list().map_err(Said::No)?;
    Ok((server, tools.len()))
}

/// Whether it went well, and what is said of it.
pub fn words(said: Said, french: bool) -> (bool, String) {
    let say = |fr: &'static str, en: &'static str| if french { fr } else { en };
    let text = match said {
        Said::Added(n) => {
            return (true, format!("{} {n}.", say("Le serveur MCP est ajouté. Outils trouvés :", "The MCP server is added. Tools found:")));
        }
        Said::Removed => {
            return (true, say("Le serveur MCP est retiré et sa clé est effacée.", "The MCP server is removed and its key erased.").into());
        }
        Said::Name => say("Donnez un nom que n'a pas déjà un autre serveur MCP.", "Give a name no other MCP server has."),
        Said::Address => say(
            "Il faut une adresse MCP en https:// (ou http://127.0.0.1 pour un service sur ce serveur).",
            "The MCP address must be https:// (or http://127.0.0.1 for a service on this server).",
        ),
        Said::Many => say("Il y a déjà le nombre maximum de serveurs MCP.", "There are as many MCP servers as there can be."),
        Said::No(Fault::Unreachable) => {
            say("Le serveur MCP ne répond pas. Rien n'est enregistré.", "The MCP server doesn't answer. Nothing is saved.")
        }
        Said::No(Fault::Refused) => {
            say("Le serveur MCP refuse cette clé. Rien n'est enregistré.", "The MCP server refuses this key. Nothing is saved.")
        }
        Said::No(Fault::Unreadable) => say(
            "Cette adresse ne répond pas comme un serveur MCP. Rien n'est enregistré.",
            "This address doesn't answer as an MCP server. Nothing is saved.",
        ),
        Said::Disk => say("Le serveur n'a pas pu l'enregistrer.", "The server couldn't keep it."),
    };
    (false, text.into())
}

/// The part of the settings page about them; `name` and `url`: what was typed and not kept.
pub fn section(all: &[Server], name: &str, url: &str, french: bool) -> String {
    let say = |fr: &'static str, en: &'static str| if french { fr } else { en };
    let mut out = format!("<section class=\"sheet\"><div class=\"pad\"><h2>{}</h2>", say("Outils MCP", "MCP tools"));
    for s in all {
        out.push_str(&format!(
            "<div class=\"card\"><b>{}</b><p>{}</p><form method=\"post\" action=\"/m/assistant-settings\"><input type=\"hidden\" name=\"name\" value=\"{}\">\
             <button name=\"what\" value=\"mcp-remove\">{}</button></form></div>",
            escape(&s.name),
            escape(&s.url),
            escape(&s.name),
            say("Retirer", "Remove")
        ));
    }
    out.push_str(&format!(
        "<form method=\"post\" action=\"/m/assistant-settings\" autocomplete=\"off\"><label>{}<input name=\"name\" required maxlength=\"40\" value=\"{}\"></label>\
         <label>{}<input name=\"url\" type=\"url\" required maxlength=\"400\" placeholder=\"https://…/mcp\" value=\"{}\"></label>\
         <label>{}<input name=\"mcpkey\" type=\"password\" autocomplete=\"new-password\" maxlength=\"4000\"></label>\
         <div class=\"askrow\"><button class=\"go\" name=\"what\" value=\"mcp-add\">{}</button></div></form><p class=\"n\">{}</p></div></section>",
        say("Nom du service", "Name of the service"),
        escape(name),
        say("Adresse du serveur MCP", "Address of the MCP server"),
        escape(url),
        say("Clé d'accès (facultatif)", "Access key (optional)"),
        say("Essayer et ajouter", "Try and add"),
        say(
            "L'assistant de toutes les boîtes pourra s'en servir, avec cette clé. Un outil que son serveur déclare en lecture seule est utilisé directement ; tout autre attend l'accord de la personne. N'ajoutez que des services de confiance.",
            "The assistant of every mailbox can use it, with this key. A tool its server marks as read-only is used directly; any other waits for the person's yes. Add only services you trust.",
        )
    ));
    out
}

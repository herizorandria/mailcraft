// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! `/m/assistant-settings`: the assistant's address, key and models, typed by whoever runs the
//! mail. Nothing is filled in for them, and what they keep holds at once, without a restart.
//!
//! The administrators are the addresses in a file only root writes. The key goes in and never
//! comes out: the page says whether there is one, and another server asks for its own.

use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use mailcraft_assistant::{Config, Endpoint, Failure};

use crate::ask::Assistant;
use crate::gateway::{Request, Response, form};
use crate::mcp_client::Server;
use crate::mcp_settings;
use crate::pages::escape;
use crate::phone::shown;
use crate::phone_pages::{icon, page};
use crate::sessions::lock;

const SETTINGS: &str = "assistant.json";
const KEY: &str = "assistant-key";
const SERVERS: &str = "mcp.json";
/// The most models listed to choose from.
const MOST_MODELS: usize = 3_000;

pub struct Settings {
    folder: PathBuf,
    administrators: PathBuf,
    /// What was typed last and isn't kept yet: the key needn't be typed again for each try.
    typed: Mutex<Option<Endpoint>>,
}

/// What a form asks the gateway to do with the assistant it has.
pub enum Then {
    Nothing,
    /// The new one, or none.
    Use(Option<Box<Assistant>>),
}

#[derive(Clone, Copy)]
enum Said {
    Kept,
    Off,
    Works,
    Listed(usize),
    Address,
    Key,
    Model,
    Refused,
    Unreachable,
    Unlisted,
    Disk,
}

impl Settings {
    pub fn new(folder: &Path, administrators: &Path) -> Result<Settings, String> {
        std::fs::create_dir_all(folder).map_err(|e| format!("can't make {}: {e}", folder.display()))?;
        Ok(Settings { folder: folder.into(), administrators: administrators.into(), typed: Mutex::default() })
    }

    /// Read each time: whoever is taken off the list is off it at once.
    pub fn is_administrator(&self, email: &str) -> bool {
        let list = std::fs::read_to_string(&self.administrators).unwrap_or_default();
        list.lines().map(str::trim).any(|l| !l.is_empty() && !l.starts_with('#') && l.eq_ignore_ascii_case(email))
    }

    fn read(&self) -> Option<Endpoint> {
        let config: Config = serde_json::from_slice(&std::fs::read(self.folder.join(SETTINGS)).ok()?).ok()?;
        let key = std::fs::read_to_string(self.folder.join(KEY)).unwrap_or_default();
        Some(config.with_key(&key))
    }

    /// The assistant as it was last kept.
    pub fn load(&self) -> Option<Assistant> {
        self.read().filter(|to| missing(to).is_none()).map(|to| Assistant::to(to).beside(self.servers()))
    }

    /// The services whose tools it has.
    fn servers(&self) -> Vec<Server> {
        mcp_settings::read(&std::fs::read(self.folder.join(SERVERS)).unwrap_or_default())
    }

    fn keep(&self, to: &Endpoint) -> std::io::Result<()> {
        let config = serde_json::json!({"base": to.config.address(), "model": to.config.model, "voiceModel": to.config.voice_model});
        // (The key first: settings beside another server's key would send it there.)
        self.remove()?;
        self.write(KEY, to.key.as_str())?;
        self.write(SETTINGS, &config.to_string())
    }

    fn write(&self, name: &str, text: &str) -> std::io::Result<()> {
        let new = self.folder.join(format!("{name}.new"));
        let _ = std::fs::remove_file(&new);
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&new, self.folder.join(name))
    }

    fn remove(&self) -> std::io::Result<()> {
        for name in [SETTINGS, KEY] {
            match std::fs::remove_file(self.folder.join(name)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }

    pub fn handle(&self, r: &Request, french: bool) -> (Response, Then) {
        let ((status, mut main), then) = self.page(r, french);
        if !main.ends_with("</section>") {
            main = format!("<section class=\"sheet\">{main}</section>{}", mcp_settings::section(&self.servers(), "", "", french));
        }
        let say = |fr: &'static str, en: &'static str| if french { fr } else { en };
        let title = say("Réglages de l'assistant", "Assistant settings");
        let bar = format!("<a href=\"/m/folders\" aria-label=\"{}\">{}</a><h1>{title}</h1>", say("Retour", "Back"), icon("back"));
        (shown(status, page(french, title, &bar, &main)), then)
    }

    /// The page's status and what is on it, and what becomes of the assistant.
    fn page(&self, r: &Request, french: bool) -> ((u16, String), Then) {
        let now = self.read();
        if r.method != "POST" {
            return (sheet(now.as_ref(), now.is_some(), &[], french, None), Then::Nothing);
        }
        let fields = form(&r.body);
        let field = |k: &str| fields.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim()).unwrap_or_default();
        if let Some(what) = field("what").strip_prefix("mcp-") {
            let mut servers = self.servers();
            let (name, url) = (field("name"), field("url"));
            let said = match what {
                "remove" => {
                    servers.retain(|s| s.name != name);
                    Ok(mcp_settings::Said::Removed)
                }
                _ => mcp_settings::typed(name, url, field("mcpkey"), &servers).map(|(s, tools)| {
                    servers.push(s);
                    mcp_settings::Said::Added(tools)
                }),
            };
            let said = said.and_then(|said| self.write(SERVERS, &mcp_settings::write(&servers)).map(|()| said).map_err(|_| mcp_settings::Said::Disk));
            let typed = if said.is_ok() { ("", "") } else { (name, url) };
            let then = if said.is_ok() { Then::Use(self.load().map(Box::new)) } else { Then::Nothing };
            let said = mcp_settings::words(said.unwrap_or_else(|no| no), french);
            let (_, main) = sheet(now.as_ref(), now.is_some(), &[], french, None);
            let (class, role) = if said.0 { ("said", "status") } else { ("said no", "alert") };
            let section = mcp_settings::section(&self.servers(), typed.0, typed.1, french);
            let main = format!("<p class=\"{class}\" role=\"{role}\">{}</p><section class=\"sheet\">{main}</section>{section}", said.1);
            return ((if said.0 { 200 } else { 422 }, main), then);
        }
        let before = lock(&self.typed).take();
        if field("what") == "off" {
            return match self.remove() {
                Ok(()) => (sheet(None, false, &[], french, Some(Said::Off)), Then::Use(None)),
                Err(_) => (sheet(now.as_ref(), true, &[], french, Some(Said::Disk)), Then::Nothing),
            };
        }
        let typed = |k: &str, most: usize| field(k).chars().filter(|c| c.is_ascii_graphic()).take(most).collect::<String>();
        let config = Config { base: typed("base", 400), model: typed("model", 200), voice_model: typed("voice", 200), ..Config::default() };
        // A key left empty is the one kept, for the server it was typed for and no other.
        let same = |n: &&Endpoint| n.config.origin().is_some() && n.config.origin() == config.origin() && !n.key.as_str().is_empty();
        let kept = before.as_ref().filter(same).or_else(|| now.as_ref().filter(same));
        let key = match (field("key"), kept) {
            ("", Some(n)) => n.key.as_str().to_string(),
            (new, _) => new.to_string(),
        };
        let to = config.with_key(&key);
        let answer = |said, models: &[String], then| {
            let refused = matches!(said, Said::Refused | Said::Key);
            if !refused {
                *lock(&self.typed) = Some(to.clone());
            }
            (sheet(Some(&to), !refused && !key.is_empty(), models, french, Some(said)), then)
        };
        let list = field("what") == "models";
        if let Some(no) = missing(&to).filter(|no| !(list && matches!(no, Said::Model))) {
            return answer(no, &[], Then::Nothing);
        }
        let assistant = Assistant::to(to.clone());
        if list {
            return match assistant.models() {
                Ok(names) if !names.is_empty() => {
                    let names: Vec<String> = names.into_iter().take(MOST_MODELS).collect();
                    answer(Said::Listed(names.len()), &names, Then::Nothing)
                }
                Err(Failure::KeyRefused) => answer(Said::Refused, &[], Then::Nothing),
                Err(Failure::Unreachable(_)) => answer(Said::Unreachable, &[], Then::Nothing),
                _ => answer(Said::Unlisted, &[], Then::Nothing),
            };
        }
        // What doesn't answer isn't kept: everybody's assistant would stop.
        match assistant.works() {
            Err(Failure::KeyRefused) => return answer(Said::Refused, &[], Then::Nothing),
            Err(_) => return answer(Said::Unreachable, &[], Then::Nothing),
            Ok(()) if field("what") == "test" => return answer(Said::Works, &[], Then::Nothing),
            Ok(()) => {}
        }
        match self.keep(&to) {
            Ok(()) => (sheet(Some(&to), true, &[], french, Some(Said::Kept)), Then::Use(Some(Box::new(assistant.beside(self.servers()))))),
            Err(_) => answer(Said::Disk, &[], Then::Nothing),
        }
    }
}

/// What these settings lack to be used.
fn missing(to: &Endpoint) -> Option<Said> {
    let key = to.key.as_str();
    if !to.config.is_safe() {
        Some(Said::Address)
    } else if !key.chars().all(|c| c.is_ascii_graphic()) || key.len() > 500 || (key.is_empty() && !to.config.is_local()) {
        Some(Said::Key)
    } else if to.config.model.is_empty() {
        Some(Said::Model)
    } else {
        None
    }
}

fn sheet(to: Option<&Endpoint>, key_kept: bool, models: &[String], french: bool, said: Option<Said>) -> (u16, String) {
    let say = |fr: &'static str, en: &'static str| if french { fr } else { en };
    let mut main = String::new();
    let mut status = 200;
    if let Some(said) = said {
        let (good, text) = match said {
            Said::Kept => (true, say("C'est enregistré. L'assistant utilise ces réglages.", "Saved. The assistant uses these settings.").to_string()),
            Said::Off => (true, say("L'assistant est arrêté et la clé est effacée.", "The assistant is off and the key is erased.").into()),
            Said::Works => (true, say("Le modèle répond. Rien n'est encore enregistré.", "The model answers. Nothing is saved yet.").into()),
            Said::Listed(n) => (
                true,
                format!("{n} {}", say("modèles : choisissez-en un dans les champs « Modèle ».", "models: choose one in the \"Model\" fields.")),
            ),
            Said::Address => (
                false,
                say(
                    "Il faut une adresse en https:// (ou http://127.0.0.1 pour un modèle sur ce serveur).",
                    "The address must be https:// (or http://127.0.0.1 for a model on this server).",
                )
                .into(),
            ),
            Said::Key => (false, say("Tapez la clé de ce serveur.", "Type this server's key.").into()),
            Said::Model => (false, say("Indiquez le modèle.", "Name the model.").into()),
            Said::Refused => (false, say("Le serveur d'IA refuse cette clé.", "The AI server refuses this key.").into()),
            Said::Unreachable => (
                false,
                say(
                    "Pas de réponse avec ces réglages. Vérifiez l'adresse et le modèle. Rien n'est enregistré.",
                    "No answer with these settings. Check the address and the model. Nothing is saved.",
                )
                .into(),
            ),
            Said::Unlisted => (
                false,
                say("Ce serveur ne donne pas la liste de ses modèles : tapez le nom.", "This server doesn't list its models: type the name.").into(),
            ),
            Said::Disk => (false, say("Le serveur n'a pas pu l'enregistrer.", "The server couldn't keep it.").into()),
        };
        if good {
            main.push_str(&format!("<p class=\"said\" role=\"status\">{text}</p>"));
        } else {
            status = 422;
            main.push_str(&format!("<p class=\"said no\" role=\"alert\">{text}</p>"));
        }
    }
    let of = |f: fn(&Config) -> &str| to.map(|t| escape(f(&t.config))).unwrap_or_default();
    let names: String = models.iter().map(|m| format!("<option value=\"{}\">", escape(m))).collect();
    let key = if key_kept { say("Clé déjà saisie. Laissez vide pour la garder.", "Key already typed. Leave empty to keep it.") } else { "" };
    main.push_str(&format!(
        "<form class=\"pad\" method=\"post\" action=\"/m/assistant-settings\" autocomplete=\"off\">\
         <label>{}<input name=\"base\" type=\"url\" required maxlength=\"400\" placeholder=\"https://…/v1\" value=\"{}\"></label>\
         <label>{}<input name=\"key\" type=\"password\" autocomplete=\"new-password\" maxlength=\"500\" placeholder=\"{key}\"></label>\
         <label>{}<input name=\"model\" list=\"models\" maxlength=\"200\" value=\"{}\"></label>\
         <label>{}<input name=\"voice\" list=\"models\" maxlength=\"200\" value=\"{}\"></label>\
         <datalist id=\"models\">{names}</datalist><div class=\"askrow\">\
         <button name=\"what\" value=\"models\">{}</button><button name=\"what\" value=\"test\">{}</button>\
         <button class=\"go\" name=\"what\" value=\"keep\">{}</button></div></form>",
        say("Adresse du serveur d'IA (compatible OpenAI)", "Address of the AI server (OpenAI-compatible)"),
        of(|c| &c.base),
        say("Clé", "Key"),
        say("Modèle", "Model"),
        of(|c| &c.model),
        say("Modèle pour la dictée (facultatif)", "Model for dictation (optional)"),
        of(|c| &c.voice_model),
        say("Voir les modèles", "List the models"),
        say("Tester", "Test"),
        say("Enregistrer", "Save"),
    ));
    if key_kept {
        main.push_str(&format!(
            "<form class=\"pad\" method=\"post\" action=\"/m/assistant-settings\"><button name=\"what\" value=\"off\">{}</button></form>",
            say("Arrêter l'assistant et effacer la clé", "Turn the assistant off and erase the key")
        ));
    }
    main.push_str(&format!(
        "<p class=\"pad n\">{}</p>",
        say(
            "Ces réglages valent pour toutes les boîtes. Les demandes, et les mails que l'assistant doit lire, vont à ce serveur ; chacun l'accepte avant de s'en servir.",
            "These settings are for every mailbox. Requests, and the mail the assistant has to read, go to this server; each person agrees before using it.",
        )
    ));
    (status, main)
}

#[cfg(test)]
#[path = "assistant_settings_tests.rs"]
mod tests;

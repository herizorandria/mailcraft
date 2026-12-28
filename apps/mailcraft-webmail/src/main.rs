// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! MailCraft as webmail, on the machine of an IMAP and SMTP server (Dovecot and Exim under
//! HestiaCP, say). It serves the browser app and a sign-in page, and stands between the two
//! protocols: the app speaks JMAP, the server IMAP and SMTP.
//!
//! - It listens on loopback only, behind the web server that ends TLS, and speaks to the mail
//!   server on loopback only.
//! - It keeps nothing on disk but the signatures people set ([`signatures`]) and the settings of the
//!   assistant ([`assistant_settings`]). Who is signed in, their password among it, is in memory
//!   ([`sessions`]), overwritten when they sign out, when the time is up and when it stops.
//! - It logs each sign-in, whose and from where, and no password and nothing of a message.
//!
//! ```text
//! mailcraft-webmail --site /opt/mailcraft-webmail/site [--listen 127.0.0.1:8025] [--imap 143] [--smtp 587]
//! mailcraft-webmail --light
//! ```
//!
//! `--light` is without the browser app and its API: the phone's pages, a few kilobytes each,
//! are what a computer gets too.
//!
//! On a machine other people have accounts on, `--listen unix:/run/mailcraft-webmail/web.sock`, in
//! a folder only the web server gets to: a port could be taken by any of them while this is down.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod api;
mod ask;
mod ask_pages;
mod assistant_settings;
mod gateway;
mod imap;
mod mail;
mod mcp_access;
mod mcp_client;
mod mcp_server;
mod mcp_settings;
mod pages;
mod phone;
mod phone_pages;
mod send;
mod server;
mod sessions;
mod signature_page;
mod signatures;
mod site;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

/// Where it listens: never beyond this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listen {
    Port(SocketAddr),
    /// A socket in a folder, open to its owner and its group.
    Socket(PathBuf),
}

/// What the command line says.
#[derive(Clone, Debug)]
pub struct Config {
    /// The browser app; in the light version, the microphone's program at most.
    pub site: Option<PathBuf>,
    /// Without the browser app: the pages of the phone's serve every screen.
    pub light: bool,
    /// Those pages first, and the browser app from a link of theirs.
    pub light_first: bool,
    pub listen: Listen,
    pub imap: u16,
    pub smtp: u16,
    /// The settings of the assistant; without them there is none.
    pub assistant: Option<PathBuf>,
    /// Or the folder where an administrator's page keeps them, and the file of who that is.
    pub assistant_settings: Option<PathBuf>,
    pub administrators: Option<PathBuf>,
    /// The folder of the signatures; without it a message goes as it was written.
    pub signatures: Option<PathBuf>,
    /// The signatures of whole domains, or of one person, set by whoever runs the server.
    pub company_signatures: Option<PathBuf>,
    /// Where the keys to mailboxes for other programs are kept.
    pub mcp: Option<PathBuf>,
}

const USAGE: &str = "usage: mailcraft-webmail (--site <folder of the browser app> [--light-first] | --light [--site <folder of the microphone>]) [--listen 127.0.0.1:8025 | unix:<socket>] [--imap 143] [--smtp 587] [--assistant <settings.json> | --assistant-settings <folder> --administrators <file>] [--signatures <folder> [--company-signatures <folder>]] [--mcp <folder>]";

impl Config {
    fn read(args: impl Iterator<Item = String>) -> Result<Config, String> {
        let mut c = Config {
            site: None,
            light: false,
            light_first: false,
            listen: Listen::Port(SocketAddr::from(([127, 0, 0, 1], 8025))),
            imap: 143,
            smtp: 587,
            assistant: None,
            assistant_settings: None,
            administrators: None,
            signatures: None,
            company_signatures: None,
            mcp: None,
        };
        let mut args = args;
        while let Some(name) = args.next() {
            if name == "--light" {
                c.light = true;
                continue;
            }
            if name == "--light-first" {
                c.light_first = true;
                continue;
            }
            let value = args.next().ok_or_else(|| format!("{name} needs a value"))?;
            let port = || value.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(|| format!("{value} is not a port"));
            match name.as_str() {
                "--site" => c.site = Some(PathBuf::from(&value)),
                "--listen" => {
                    c.listen = match value.strip_prefix("unix:") {
                        Some(path) if path.starts_with('/') => Listen::Socket(PathBuf::from(path)),
                        Some(_) => return Err("unix: needs the whole path of the socket".into()),
                        None => Listen::Port(value.parse().map_err(|_| format!("{value} is not an address and a port"))?),
                    }
                }
                "--imap" => c.imap = port()?,
                "--smtp" => c.smtp = port()?,
                "--assistant" => c.assistant = Some(PathBuf::from(&value)),
                "--assistant-settings" => c.assistant_settings = Some(PathBuf::from(&value)),
                "--administrators" => c.administrators = Some(PathBuf::from(&value)),
                "--company-signatures" => c.company_signatures = Some(PathBuf::from(&value)),
                "--mcp" => c.mcp = Some(PathBuf::from(&value)),
                "--signatures" => c.signatures = Some(PathBuf::from(&value)),
                _ => return Err(format!("no option {name}")),
            }
        }
        if c.site.is_none() && !c.light {
            return Err("--site or --light is needed".into());
        }
        if c.assistant_settings.is_some() != c.administrators.is_some() || (c.assistant.is_some() && c.assistant_settings.is_some()) {
            return Err("--assistant-settings and --administrators go together, without --assistant".into());
        }
        // Passwords and mail come this way unencrypted: from this machine alone.
        if matches!(&c.listen, Listen::Port(at) if !at.ip().is_loopback()) {
            return Err("--listen must be a loopback address: put a web server with TLS in front".into());
        }
        Ok(c)
    }
}

fn main() -> ExitCode {
    let run = || -> Result<(), String> {
        let config = Config::read(std::env::args().skip(1)).map_err(|e| format!("{e}\n{USAGE}"))?;
        let mut site = match &config.site {
            Some(folder) if config.light => site::Site::light(folder),
            Some(folder) => site::Site::load(folder)?,
            None => site::Site::default(),
        };
        if std::env::var("MAILCRAFT_LANGUAGE").as_deref() == Ok("fr") {
            site.in_french();
        }
        let mut gateway = gateway::Gateway::new(config.imap, config.smtp, site);
        gateway.light = config.light;
        gateway.light_first = config.light_first;
        if let Some(file) = &config.assistant {
            gateway.set_assistant(Some(ask::Assistant::load(file)?));
        }
        if let (Some(folder), Some(who)) = (&config.assistant_settings, &config.administrators) {
            let settings = assistant_settings::Settings::new(folder, who)?;
            gateway.set_assistant(settings.load());
            gateway.settings = Some(settings);
        }
        if let Some(folder) = &config.signatures {
            gateway.signatures = Some(signatures::Signatures::new(folder, config.company_signatures.as_deref())?);
        }
        if let Some(folder) = &config.mcp {
            gateway.access = Some(mcp_access::Access::new(folder)?);
        }
        server::serve(config.listen, gateway)
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("mailcraft-webmail: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod dovecot_tests;
#[cfg(test)]
mod tests;

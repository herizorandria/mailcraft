// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The browser app's files, read once at the start: a request picks one by its name out of a
//! list, so no path of a request ever reaches the disk.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;

/// The most one file may be, and the most files.
const MAX_FILE: u64 = 128 << 20;
const MAX_FILES: usize = 500;

pub struct File {
    pub kind: &'static str,
    pub whole: Vec<u8>,
    /// Compressed, when that is worth it.
    pub gzip: Option<Vec<u8>>,
    /// The same in Brotli, when the package brings it (`<name>.br`): far smaller on a slow line.
    pub brotli: Option<Vec<u8>>,
}

#[derive(Default)]
pub struct Site {
    /// `index.html`, which is served with who is signed in written in.
    pub index: String,
    pub files: HashMap<String, File>,
    /// Its own pages in French too, rather than by the browser's language.
    pub french: bool,
}

fn kind(name: &str) -> Option<&'static str> {
    Some(match name.rsplit_once('.')?.1 {
        "wasm" => "application/wasm",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "png" => "image/png",
        "ttf" => "font/ttf",
        "txt" => "text/plain; charset=utf-8",
        _ => return None,
    })
}

impl Site {
    pub fn load(folder: &Path) -> Result<Site, String> {
        let trouble = |e: std::io::Error| format!("can't read the browser app in {}: {e}", folder.display());
        let index = std::fs::read_to_string(folder.join("index.html")).map_err(trouble)?;
        let mut site = Site { index, ..Default::default() };
        for entry in std::fs::read_dir(folder).map_err(trouble)?.take(MAX_FILES) {
            let entry = entry.map_err(trouble)?;
            let (name, about) = (entry.file_name().to_string_lossy().into_owned(), entry.metadata().map_err(trouble)?);
            if let Some(kind) = kind(&name).filter(|_| about.is_file() && about.len() <= MAX_FILE) {
                site.add(&name, kind, std::fs::read(entry.path()).map_err(trouble)?);
                site.packed(folder, &name);
            }
        }
        Ok(site)
    }

    /// Take the Brotli form of `name` that `folder` has beside it, if any.
    fn packed(&mut self, folder: &Path, name: &str) {
        let path = folder.join(format!("{name}.br"));
        let there = std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE);
        if let (true, Some(f)) = (there, self.files.get_mut(name)) {
            f.brotli = std::fs::read(&path).ok();
        }
    }

    /// What the light version has of `folder`: the microphone's program, when it is there.
    pub fn light(folder: &Path) -> Site {
        let mut site = Site::default();
        for name in ["voice.js", "voice_bg.wasm"] {
            let small = std::fs::metadata(folder.join(name)).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE);
            if let (true, Some(kind), Ok(bytes)) = (small, kind(name), std::fs::read(folder.join(name))) {
                site.add(name, kind, bytes);
                site.packed(folder, name);
            }
        }
        site
    }

    /// Everything in French, whatever the browser's language (`MAILCRAFT_LANGUAGE=fr`): the app
    /// follows `navigator.language`, so its first script says so before the app starts. The
    /// script's address changes with it, for who kept the other one.
    pub fn in_french(&mut self) {
        self.french = true;
        self.index = self.index.replace("<html lang=\"en\">", "<html lang=\"fr\">").replace(
            "Loading MailCraft&hellip;",
            "Chargement de MailCraft&hellip;<br>La premi&egrave;re ouverture peut prendre une &agrave; deux minutes. N&rsquo;actualisez pas la page.",
        );
        let Some(name) = self.files.keys().find(|n| n.starts_with("init-") && n.ends_with(".js")).cloned() else { return };
        let Some(old) = self.files.remove(&name) else { return };
        let mut whole = b"Object.defineProperty(navigator, 'language', { get: () => 'fr-FR' });\n".to_vec();
        whole.extend_from_slice(&old.whole);
        self.index = self.index.replace(&name, &format!("{name}?fr"));
        self.add(&name, old.kind, whole);
    }

    pub fn add(&mut self, name: &str, kind: &'static str, whole: Vec<u8>) {
        let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(6));
        let gzip = packed.write_all(&whole).and_then(|()| packed.finish()).ok().filter(|z| z.len() < whole.len() / 10 * 9);
        self.files.insert(name.to_string(), File { kind, whole, gzip, brotli: None });
    }
}

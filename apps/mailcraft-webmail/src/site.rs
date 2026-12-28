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

const LOADING: &str = "Loading MailCraft&hellip;";
const EN_ATTENDANT: &str = "<br><a href=\"m/\" target=\"_blank\">Lire vos mails en attendant</a>";
const MEANWHILE: &str = "<br><a href=\"m/\" target=\"_blank\">Read your mail meanwhile</a>";
/// Counts the program as it comes. Its bytes are counted unpacked, as the browser gives them.
const ARRIVING: &str = "\
async function arriving() {
  const r = await fetch('./PROGRAM');
  const part = document.getElementById('mailcraft_part');
  if (!r.ok || !r.body || !part) return r;
  let got = 0, shown = -1;
  const count = new TransformStream({ transform(piece, to) {
    got += piece.length;
    const now = Math.min(100, Math.floor(got * 100 / SIZE));
    if (now !== shown) { shown = now; part.textContent = now + ' %'; }
    to.enqueue(piece);
  } });
  return new Response(r.body.pipeThrough(count), { headers: { 'content-type': 'application/wasm' } });
}
";

pub struct File {
    pub kind: &'static str,
    pub whole: Vec<u8>,
    /// Compressed, when that is worth it.
    pub gzip: Option<Vec<u8>>,
    /// The same in Brotli, when the package brings it (`<name>.br`): far smaller on a slow line.
    pub brotli: Option<Vec<u8>>,
    /// What it holds, in short: a download cut off goes on from where it was.
    pub mark: String,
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
        site.tells_how_far();
        Ok(site)
    }

    /// The first download is long on a slow line: the page says how much of it is there, and
    /// leads to the light pages meanwhile. (The app takes the whole of `mailcraft_loading` away.)
    fn tells_how_far(&mut self) {
        let Some(name) = self.files.keys().find(|n| n.starts_with("init-") && n.ends_with(".js")).cloned() else { return };
        let Some(program) = self.files.keys().find(|n| n.ends_with("_bg.wasm") && !n.starts_with("voice")).cloned() else { return };
        let (Some(first), Some(size)) = (self.files.get(&name), self.files.get(&program).map(|f| f.whole.len())) else { return };
        let script = String::from_utf8_lossy(&first.whole).into_owned();
        let (asked, kind) = (format!("module_or_path: './{program}'"), first.kind);
        if !script.contains(&asked) || !self.index.contains(LOADING) {
            return;
        }
        let script = script.replace(&asked, "module_or_path: await arriving()");
        let (import, rest) = script.split_once('\n').unwrap_or((&script, ""));
        let whole = format!("{import}\n{}{rest}", ARRIVING.replace("PROGRAM", &program).replace("SIZE", &size.max(1).to_string()));
        self.files.remove(&name);
        self.index = self.index.replace(LOADING, &format!("{LOADING}<br><span id=\"mailcraft_part\"></span>{MEANWHILE}"));
        // (Asked for ahead with its digest it would come in one piece at the end, and nothing to count.)
        let ahead = self.index.split_once("<link rel=\"preload\"").and_then(|(before, after)| {
            let (link, after) = after.split_once('>')?;
            link.contains(&program).then(|| format!("{before}{after}"))
        });
        if let Some(index) = ahead {
            self.index = index;
        }
        self.index = self.index.replace(&name, &format!("{name}?part"));
        self.add(&name, kind, whole.into_bytes());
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

    /// The app's page without its link to the light pages, where there are none.
    pub fn without_meanwhile(&self) -> String {
        self.index.replace(MEANWHILE, "").replace(EN_ATTENDANT, "")
    }

    /// Everything in French, whatever the browser's language (`MAILCRAFT_LANGUAGE=fr`): the app
    /// follows `navigator.language`, so its first script says so before the app starts. The
    /// script's address changes with it, for who kept the other one.
    pub fn in_french(&mut self) {
        self.french = true;
        self.index = self
            .index
            .replace("<html lang=\"en\">", "<html lang=\"fr\">")
            .replace(
                LOADING,
                "Chargement de MailCraft&hellip;<br>La premi&egrave;re ouverture peut prendre plusieurs minutes sur une connexion lente. \
                 Laissez cet onglet ouvert.",
            )
            .replace(MEANWHILE, EN_ATTENDANT);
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
        let mark = crate::sessions::digest(&whole).chars().take(24).collect();
        self.files.insert(name.to_string(), File { kind, whole, gzip, brotli: None, mark });
    }
}

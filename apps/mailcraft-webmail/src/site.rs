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
}

#[derive(Default)]
pub struct Site {
    /// `index.html`, which is served with who is signed in written in.
    pub index: String,
    pub files: HashMap<String, File>,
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
        let mut site = Site { index, files: HashMap::new() };
        for entry in std::fs::read_dir(folder).map_err(trouble)?.take(MAX_FILES) {
            let entry = entry.map_err(trouble)?;
            let (name, about) = (entry.file_name().to_string_lossy().into_owned(), entry.metadata().map_err(trouble)?);
            if let Some(kind) = kind(&name).filter(|_| about.is_file() && about.len() <= MAX_FILE) {
                site.add(&name, kind, std::fs::read(entry.path()).map_err(trouble)?);
            }
        }
        Ok(site)
    }

    /// What the light version has of `folder`: the microphone's program, when it is there.
    pub fn light(folder: &Path) -> Site {
        let mut site = Site::default();
        for name in ["voice.js", "voice_bg.wasm"] {
            let small = std::fs::metadata(folder.join(name)).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE);
            if let (true, Some(kind), Ok(bytes)) = (small, kind(name), std::fs::read(folder.join(name))) {
                site.add(name, kind, bytes);
            }
        }
        site
    }

    pub fn add(&mut self, name: &str, kind: &'static str, whole: Vec<u8>) {
        let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(6));
        let gzip = packed.write_all(&whole).and_then(|()| packed.finish()).ok().filter(|z| z.len() < whole.len() / 10 * 9);
        self.files.insert(name.to_string(), File { kind, whole, gzip });
    }
}

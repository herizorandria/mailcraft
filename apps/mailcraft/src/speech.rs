// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The assistant's answers read aloud, by the voices the system already has: nothing goes to a
//! provider for it. A program of the system's own, named by its whole path, is started with
//! arguments that never hold the text; the text goes to its input, where it is only words.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use mailcraft_ui_egui::assistant::Speaking;

/// The most that is read of one answer.
const MOST: usize = 3000;

/// What Windows is told: read UTF-8 words from the input with a voice of the language in the one
/// argument that varies, two letters.
#[cfg(any(windows, test))]
const WINDOWS: &str = "Add-Type -AssemblyName System.Speech; \
$r = New-Object IO.StreamReader([Console]::OpenStandardInput(), [Text.Encoding]::UTF8); $t = $r.ReadToEnd(); \
$s = New-Object Speech.Synthesis.SpeechSynthesizer; \
$v = $s.GetInstalledVoices() | Where-Object { $_.Enabled -and $_.VoiceInfo.Culture.TwoLetterISOLanguageName -eq 'LANGUAGE' } | Select-Object -First 1; \
if ($v) { $s.SelectVoice($v.VoiceInfo.Name) }; $s.Speak($t)";

/// A reading under way; dropped, it falls silent.
struct Voice {
    child: Child,
    /// The program that tells a speech service to stop, when the reader is only its messenger.
    hush: Option<(PathBuf, &'static str)>,
}

impl Speaking for Voice {
    fn going(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        let going = self.going();
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some((program, argument)) = self.hush.take().filter(|_| going) {
            let _ = Command::new(program).arg(argument).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
    }
}

/// The language as two plain letters; anything else is English.
fn letters(language: &str) -> &str {
    language.get(..2).filter(|l| l.bytes().all(|b| b.is_ascii_lowercase())).unwrap_or("en")
}

/// The words to say: no control characters, and an end.
fn words(text: &str) -> String {
    text.chars().map(|c| if c.is_control() && c != '\n' { ' ' } else { c }).take(MOST).collect()
}

struct Reader {
    program: PathBuf,
    arguments: Vec<String>,
    hush: Option<&'static str>,
}

#[cfg(windows)]
fn reader(language: &str) -> Option<Reader> {
    let program = crate::file_launcher::system32_program(std::env::var_os("SystemRoot"), r"WindowsPowerShell\v1.0\powershell.exe");
    let script = WINDOWS.replace("LANGUAGE", letters(language));
    let arguments = ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", &script].map(str::to_string).to_vec();
    program.is_file().then_some(Reader { program, arguments, hush: None })
}

#[cfg(target_os = "macos")]
fn reader(_: &str) -> Option<Reader> {
    // (The voice the owner chose in the system's settings.)
    let program = PathBuf::from("/usr/bin/say");
    program.is_file().then(|| Reader { program, arguments: vec!["-f".into(), "-".into()], hush: None })
}

#[cfg(not(any(windows, target_os = "macos")))]
fn reader(language: &str) -> Option<Reader> {
    let language = letters(language).to_string();
    let service = PathBuf::from("/usr/bin/spd-say");
    if service.is_file() {
        return Some(Reader { program: service, arguments: vec!["-w".into(), "-e".into(), "-l".into(), language], hush: Some("-C") });
    }
    let program = PathBuf::from("/usr/bin/espeak-ng");
    program.is_file().then(|| Reader { program, arguments: vec!["-v".into(), language, "--stdin".into()], hush: None })
}

/// Whether this system can read aloud.
pub fn can() -> bool {
    reader("en").is_some()
}

/// Read `text` aloud; `None` when it can't be.
pub fn say(text: &str, language: &str) -> Option<Box<dyn Speaking>> {
    let r = reader(language)?;
    let mut command = Command::new(&r.program);
    command.args(&r.arguments).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // CREATE_NO_WINDOW: no console flashes up.
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(|e| log::warn!("couldn't read aloud: {e}")).ok()?;
    if let Some(mut input) = child.stdin.take() {
        let text = words(text);
        // (On a thread: a reader slow to begin doesn't hold the window up.)
        let _ = std::thread::Builder::new().name("assistant voice".into()).spawn(move || input.write_all(text.as_bytes()));
    }
    Some(Box::new(Voice { child, hush: r.hush.map(|argument| (r.program, argument)) }))
}

#[cfg(test)]
#[path = "speech_tests.rs"]
mod speech_tests;

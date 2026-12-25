// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the webmail's assistant page (`apps/mailcraft-webmail`, `/m/ask`) can't do as plain HTML:
//! record a request, and read an answer aloud. Loaded on that page alone, never on one that
//! shows a message. Without it, or without a microphone, the page works by typing.
//!
//! The page holds the words (`data-…`), so none are written here:
//! `#mic` records and, touched again, sends; `#wait` says that work is going on; `#trouble` shows
//! why the microphone didn't work; `#listen` reads the text of `#last`.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

/// Samples a second of what is sent, which the gateway expects.
pub const RATE: u32 = 16_000;
/// The longest recording, in seconds.
pub const LONGEST: u32 = 60;

/// A recording as 16-bit samples, lowest byte first.
pub fn pcm(samples: &[f32]) -> Vec<u8> {
    let most = (RATE * LONGEST) as usize;
    samples
        .iter()
        .take(most)
        .flat_map(|s| ((if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 } * f32::from(i16::MAX)) as i16).to_le_bytes())
        .collect()
}

#[cfg(target_arch = "wasm32")]
mod page;

#[cfg(test)]
mod tests;

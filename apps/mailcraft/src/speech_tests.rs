// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! What reading aloud hands to the system's program.

use super::*;

#[test]
fn nothing_but_two_letters_varies_in_what_is_started() {
    for (given, taken) in [("fr", "fr"), ("pt-BR", "pt"), ("zh_CN", "zh"), ("'; rm", "en"), ("", "en"), ("é", "en"), ("F'", "en")] {
        assert_eq!(letters(given), taken, "{given}");
    }
    assert_eq!(WINDOWS.matches("LANGUAGE").count(), 1);
    let text = "$(calc); 'x' `y`";
    if let Some(r) = reader(text) {
        assert!(r.arguments.iter().all(|a| !a.contains("calc")));
        assert!(r.program.is_absolute());
    }
}

#[test]
fn an_answer_is_read_without_control_characters_and_ends() {
    assert_eq!(words("a\u{1b}[31mb\nc"), "a [31mb\nc");
    assert_eq!(words(&"é".repeat(10_000)).chars().count(), MOST);
}

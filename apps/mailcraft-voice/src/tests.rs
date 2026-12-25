// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use super::*;

#[test]
fn a_recording_is_sixteen_bits_and_ends() {
    assert_eq!(pcm(&[0.0, 1.0, -1.0, 9.0, f32::NAN]), [0, 0, 0xff, 0x7f, 0x01, 0x80, 0xff, 0x7f, 0, 0]);
    assert_eq!(pcm(&vec![0.1; 2_000_000]).len(), (RATE * LONGEST * 2) as usize);
}

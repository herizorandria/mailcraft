#!/usr/bin/env bash
# SPDX-FileCopyrightText: MailCraft contributors
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# The microphone of the phone's assistant (apps/mailcraft-voice), into the folder of the browser
# app: voice.js and voice_bg.wasm. Run after packaging/web/build.sh, with the same tools.
#
# Usage: packaging/hestia/voice.sh [folder of the browser app: dist/web]
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SITE="$(cd "${1:-$ROOT/dist/web}" && pwd)"
TARGET="${CARGO_TARGET_DIR:-$ROOT/target}"
cd "$ROOT"
flags=("--remap-path-prefix=$ROOT=/mailcraft" "--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo" "--remap-path-prefix=${RUSTUP_HOME:-$HOME/.rustup}=/rustup")
CARGO_ENCODED_RUSTFLAGS="$(IFS=$'\x1f'; printf '%s' "${flags[*]}")" \
  cargo build --release --locked --target wasm32-unknown-unknown -p mailcraft-voice
wasm-bindgen --target web --no-typescript --out-dir "$SITE" --out-name voice "$TARGET/wasm32-unknown-unknown/release/mailcraft_voice.wasm"
if command -v wasm-opt >/dev/null; then
  wasm-opt -Oz --all-features "$SITE/voice_bg.wasm" -o "$SITE/voice_bg.wasm"
fi
echo "wrote $SITE/voice.js and voice_bg.wasm"

#!/usr/bin/env bash
# SPDX-FileCopyrightText: MailCraft contributors
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Pack MailCraft for HestiaCP:  dist/mailcraft-hestia-<version>-<arch>.tar.gz
#
# Usage: packaging/hestia/package.sh <mailcraft-webmail program> [folder of the browser app: dist/web]
#        packaging/hestia/package.sh --light <mailcraft-webmail program> [folder with voice.js]
#
# The light one, dist/mailcraft-hestia-light-…, is without the browser app: a computer gets the
# phone's pages too. The microphone goes in when it has been built (voice.sh).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
HERE="$ROOT/packaging/hestia"
LIGHT=""
if [[ ${1:-} == --light ]]; then LIGHT=light-; shift; fi
PROGRAM="${1:?which program?}"
SITE="${2:-$ROOT/dist/web}"
[[ -n $LIGHT || -f $SITE/index.html ]] || { echo "error: no index.html in $SITE (packaging/web/build.sh makes it)" >&2; exit 1; }
VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$ROOT/Cargo.toml" | head -n1)"
NAME="mailcraft-hestia-$LIGHT$VERSION-${ARCH:-$(uname -m)}"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/$NAME/bin" "$ROOT/dist"
install -m 755 "$PROGRAM" "$WORK/$NAME/bin/mailcraft-webmail"
if [[ -n $LIGHT ]]; then
  mkdir "$WORK/$NAME/site"
  for file in voice.js voice_bg.wasm; do
    if [[ -f $SITE/$file ]]; then cp "$SITE/$file" "$WORK/$NAME/site/"; else echo "warning: no $file: a package without the microphone" >&2; fi
  done
else
  cp -R "$SITE" "$WORK/$NAME/site"
fi
# Brotli beside each file worth it: far less than gzip on a slow line. The gateway sends it to who takes it.
if command -v brotli >/dev/null; then
  find "$WORK/$NAME/site" -type f \( -name '*.wasm' -o -name '*.js' -o -name '*.css' -o -name '*.ttf' \) -exec brotli -q 11 -k {} +
else
  echo "warning: no brotli: the files go out in gzip" >&2
fi
cp -R "$HERE/templates" "$HERE/mailcraft-webmail.service" "$HERE/install.sh" "$HERE/uninstall.sh" "$HERE/assistant.sh" "$WORK/$NAME/"
cp "$ROOT/docs/hestia.md" "$WORK/$NAME/LISEZMOI.md"
cp "$ROOT"/LICENSE* "$WORK/$NAME/"
chmod -R u=rwX,go=rX "$WORK/$NAME"
tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner -C "$WORK" -cf - "$NAME" | gzip -9n >"$ROOT/dist/$NAME.tar.gz"
echo "wrote dist/$NAME.tar.gz"

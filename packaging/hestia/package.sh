#!/usr/bin/env bash
# SPDX-FileCopyrightText: MailCraft contributors
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Pack MailCraft for HestiaCP:  dist/mailcraft-hestia-<version>-<arch>.tar.gz
#
# Usage: packaging/hestia/package.sh <mailcraft-webmail program> [folder of the browser app: dist/web]
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
HERE="$ROOT/packaging/hestia"
PROGRAM="${1:?which program?}"
SITE="${2:-$ROOT/dist/web}"
[[ -f $SITE/index.html ]] || { echo "error: no index.html in $SITE (packaging/web/build.sh makes it)" >&2; exit 1; }
VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$ROOT/Cargo.toml" | head -n1)"
NAME="mailcraft-hestia-$VERSION-${ARCH:-$(uname -m)}"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/$NAME/bin" "$ROOT/dist"
install -m 755 "$PROGRAM" "$WORK/$NAME/bin/mailcraft-webmail"
cp -R "$SITE" "$WORK/$NAME/site"
cp -R "$HERE/templates" "$HERE/mailcraft-webmail.service" "$HERE/install.sh" "$HERE/uninstall.sh" "$HERE/assistant.sh" "$WORK/$NAME/"
cp "$ROOT/docs/hestia.md" "$WORK/$NAME/LISEZMOI.md"
cp "$ROOT"/LICENSE* "$WORK/$NAME/"
chmod -R u=rwX,go=rX "$WORK/$NAME"
tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner -C "$WORK" -cf - "$NAME" | gzip -9n >"$ROOT/dist/$NAME.tar.gz"
echo "wrote dist/$NAME.tar.gz"

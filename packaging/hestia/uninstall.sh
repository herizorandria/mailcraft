#!/usr/bin/env bash
# SPDX-FileCopyrightText: MailCraft contributors
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Take MailCraft off a HestiaCP server. Domains that use it go back to Roundcube (or to the
# program named: ./uninstall.sh snappymail). No mail is touched.
set -euo pipefail
NAME=mailcraft-webmail
[[ $EUID -eq 0 ]] || { echo "Erreur : lancez ce script en root." >&2; exit 1; }
# shellcheck source=/dev/null
# Its last line fails when there is no local.conf, which is the usual case.
source /etc/hestiacp/hestia.conf || true
: "${HESTIA:=/usr/local/hestia}"
BIN="$HESTIA/bin"
now="$(sed -n "s/^WEBMAIL_SYSTEM='\(.*\)'\$/\1/p" "$HESTIA/conf/hestia.conf" | head -n1)"
left="$(tr ',' '\n' <<<"$now" | { grep -vx mailcraft || true; } | paste -sd, -)"
back="${1:-}"
if [[ -z $back ]]; then
  case ",$left," in *,roundcube,*) back=roundcube ;; *) back="${left##*,}" ;; esac
fi
back="${back:-disabled}"
for conf in "$HESTIA"/data/users/*/mail.conf; do
  [[ -f $conf ]] || continue
  user="$(basename "$(dirname "$conf")")"
  while read -r domain; do
    echo "· $domain : $back"
    "$BIN/v-add-mail-domain-webmail" "$user" "$domain" "$back" yes
  done < <(sed -n "/WEBMAIL='mailcraft'/s/^DOMAIN='\([^']*\)'.*/\1/p" "$conf")
done
[[ $left == "$now" ]] || "$BIN/v-change-sys-config-value" WEBMAIL_SYSTEM "$left"
rm -f "$HESTIA"/data/templates/mail/*/mailcraft.{tpl,stpl} "$HESTIA"/data/templates/mail/nginx/default_mailcraft.{tpl,stpl}
systemctl disable --quiet --now "$NAME" 2>/dev/null || true
rm -f "/etc/systemd/system/$NAME.service"
rm -rf "/etc/systemd/system/$NAME.service.d"
# The key of the assistant goes with it. Signatures are people's work: they stay until you say so.
rm -f "/etc/$NAME/assistant.json" "/etc/$NAME/assistant-key"
systemctl daemon-reload
rm -rf /opt/mailcraft-webmail
if id -u "$NAME" >/dev/null 2>&1; then userdel "$NAME"; fi
echo "MailCraft est retiré."
if [[ -d /etc/$NAME || -d /var/lib/$NAME ]]; then
  echo "Les signatures sont encore là ; pour les effacer : rm -r /etc/$NAME /var/lib/$NAME"
fi

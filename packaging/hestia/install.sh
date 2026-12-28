#!/usr/bin/env bash
# SPDX-FileCopyrightText: MailCraft contributors
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Add MailCraft to the webmail programs of a HestiaCP server, or bring it up to date.
# Roundcube and SnappyMail stay as they are: each domain changes over when you say so.
#
# Usage (as root, in the unpacked package): ./install.sh
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HOME_DIR=/opt/mailcraft-webmail
NAME=mailcraft-webmail
stop() { echo "Erreur : $*" >&2; exit 1; }

[[ $EUID -eq 0 ]] || stop "lancez ce script en root (sudo ./install.sh)."
[[ -f /etc/hestiacp/hestia.conf ]] || stop "HestiaCP n'est pas installé sur ce serveur."
# shellcheck source=/dev/null
# Its last line fails when there is no local.conf, which is the usual case.
source /etc/hestiacp/hestia.conf || true
: "${HESTIA:=/usr/local/hestia}"
BIN="$HESTIA/bin"
setting() { sed -n "s/^$1='\(.*\)'\$/\1/p" "$HESTIA/conf/hestia.conf" | head -n1; }

WEB="$(setting WEB_SYSTEM)"
PROXY="$(setting PROXY_SYSTEM)"
[[ $WEB == nginx || $PROXY == nginx ]] || stop "il faut nginx devant (le choix par défaut de HestiaCP)."
[[ $(setting IMAP_SYSTEM) == dovecot ]] || stop "il faut Dovecot."
[[ -n $(setting MAIL_SYSTEM) ]] || stop "il faut un serveur de mail (Exim)."
[[ -x $HERE/bin/$NAME && -d $HERE/site ]] || stop "paquet incomplet : lancez ce script dans le dossier décompressé."
"$HERE/bin/$NAME" --help >/dev/null 2>&1 || [[ $? -eq 1 ]] || stop "ce programme n'est pas fait pour ce processeur ($(uname -m))."
# The light package is the one without the browser app: every screen gets the phone's pages.
# With it a computer gets the app, and only a phone those pages. (`--light-first`: a computer too.)
light="" edition="version complète"
if [[ ! -f $HERE/site/index.html ]]; then light=" --light" edition="version légère"; fi
for port in 143 587; do
  (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null || stop "rien ne répond sur 127.0.0.1:$port (Dovecot : 143, Exim : 587)."
done

echo "· le programme ($edition), dans $HOME_DIR"
id -u "$NAME" >/dev/null 2>&1 || useradd --system --user-group --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin "$NAME"
rm -rf "$HOME_DIR.new"
install -d -m 755 "$HOME_DIR.new/bin"
install -m 755 "$HERE/bin/$NAME" "$HOME_DIR.new/bin/$NAME"
cp -R --no-preserve=ownership "$HERE/site" "$HOME_DIR.new/site"
install -m 755 "$HERE/uninstall.sh" "$HERE/assistant.sh" "$HOME_DIR.new/"
chmod -R u=rwX,go=rX "$HOME_DIR.new"
rm -rf "$HOME_DIR.old"
[[ ! -d $HOME_DIR ]] || mv "$HOME_DIR" "$HOME_DIR.old"
mv "$HOME_DIR.new" "$HOME_DIR"
rm -rf "$HOME_DIR.old"

echo "· le service $NAME"
install -d -m 755 /etc/$NAME /etc/$NAME/signatures
# The socket is for nginx: its group is the one nginx's workers run as.
nginx_user="$(sed -n 's/^[[:space:]]*user[[:space:]]\+\([^; ]\+\).*/\1/p' /etc/nginx/nginx.conf | head -n1)"
group="$(id -gn "${nginx_user:-www-data}")"
sed "s/@GROUP@/$group/; s/ @LIGHT@/$light/" "$HERE/$NAME.service" >"/etc/systemd/system/$NAME.service"
# The assistant, when it is on, starts the service with one option more than this version's line.
extra="/etc/systemd/system/$NAME.service.d/assistant.conf"
if [[ -f $extra ]]; then
  start="$(sed -n 's/^ExecStart=//p' "/etc/systemd/system/$NAME.service")"
  with="$(sed -n 's/^ExecStart=\/.*\( --assistant.*\)$/\1/p' "$extra")"
  sed -i "s#^ExecStart=/.*#ExecStart=$start${with:- --assistant /etc/$NAME/assistant.json}#" "$extra"
fi
systemctl daemon-reload
systemctl enable --quiet "$NAME"
systemctl restart "$NAME"
for _ in $(seq 20); do
  if curl -fsS --max-time 2 --unix-socket "/run/$NAME/web.sock" http://localhost/health >/dev/null 2>&1; then up=1; break; fi
  sleep 0.5
done
[[ ${up:-} == 1 ]] || stop "le service ne démarre pas ; voyez : journalctl -u $NAME"

echo "· les modèles de HestiaCP"
MAIL_TEMPLATES="$HESTIA/data/templates/mail"
nginx_template() { # <name> <port> <TLS port> <system>
  local kind drop=()
  # Before Hestia 1.9 nginx has no 0-RTT and no such variable.
  grep -rqs 'anti_replay' /etc/nginx/nginx.conf /etc/nginx/conf.d || drop=(-e '/anti_replay/d')
  for kind in tpl stpl; do
    sed -e "s/@PORT@/$2/; s/@SSL_PORT@/$3/; s/@SYSTEM@/$4/" "${drop[@]}" "$HERE/templates/nginx.$kind" >"$MAIL_TEMPLATES/nginx/$1.$kind"
  done
}
if [[ $PROXY == nginx ]]; then
  nginx_template default_mailcraft %proxy_port% %proxy_ssl_port% %proxy_system%
  mkdir -p "$MAIL_TEMPLATES/$WEB"
  for kind in tpl stpl; do install -m 644 "$HERE/templates/apache2.$kind" "$MAIL_TEMPLATES/$WEB/mailcraft.$kind"; done
else
  nginx_template mailcraft %web_port% %web_ssl_port% %web_system%
fi

# First in the list: HestiaCP gives a new domain the last one, which stays what it was.
now="$(setting WEBMAIL_SYSTEM)"
case ",$now," in
  *,mailcraft,*) ;;
  *) "$BIN/v-change-sys-config-value" WEBMAIL_SYSTEM "mailcraft${now:+,$now}" ;;
esac

# Domains that use it already get the templates of this version.
for conf in "$HESTIA"/data/users/*/mail.conf; do
  [[ -f $conf ]] || continue
  user="$(basename "$(dirname "$conf")")"
  while read -r domain; do
    "$BIN/v-add-mail-domain-webmail" "$user" "$domain" mailcraft yes || echo "  à revoir : $domain" >&2
  done < <(sed -n "/WEBMAIL='mailcraft'/s/^DOMAIN='\([^']*\)'.*/\1/p" "$conf")
done

cat <<F

MailCraft est installé ($edition). Aucun domaine n'a changé de webmail.

Pour l'essayer sur un domaine (avec un certificat SSL sur son webmail) :
  v-add-mail-domain-webmail UTILISATEUR DOMAINE mailcraft
ou dans HestiaCP : Mail › le domaine › Modifier › Client webmail › mailcraft.

Pour l'assistant IA (facultatif) : /opt/mailcraft-webmail/assistant.sh
Pour une signature commune à un domaine : mettez-la dans
  /etc/mailcraft-webmail/signatures/DOMAINE.html

Pour revenir à Roundcube :
  v-add-mail-domain-webmail UTILISATEUR DOMAINE roundcube
F

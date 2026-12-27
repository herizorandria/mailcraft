#!/usr/bin/env bash
# SPDX-FileCopyrightText: MailCraft contributors
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# The assistant of the phone's pages: turn it on with a provider and your key, or off.
# The key is typed here, hidden, and kept in a file only root reads; systemd hands it to the
# service. Without this script the service can't reach anything but this machine.
#
# Usage (as root): assistant.sh          asks what it needs
#                  assistant.sh page admin@example.org …
#                                        nothing set here: these addresses set it up in MailCraft
#                  assistant.sh off      turns it off and erases the key
set -euo pipefail
NAME=mailcraft-webmail
CONF=/etc/$NAME
DROP=/etc/systemd/system/$NAME.service.d
KEPT=/var/lib/$NAME/assistant
stop() { echo "Erreur : $*" >&2; exit 1; }
[[ $EUID -eq 0 ]] || stop "lancez ce script en root."
[[ -f /etc/systemd/system/$NAME.service ]] || stop "installez d'abord MailCraft (install.sh)."

restart() {
  systemctl daemon-reload
  systemctl restart "$NAME"
  for _ in $(seq 20); do
    curl -fsS --max-time 2 --unix-socket "/run/$NAME/web.sock" http://localhost/health >/dev/null 2>&1 && return 0
    sleep 0.5
  done
  return 1
}
off() {
  rm -f "$DROP/assistant.conf" "$CONF/assistant.json" "$CONF/assistant-key" "$CONF/administrators"
  rm -rf "$KEPT"
  rmdir "$DROP" 2>/dev/null || true
  restart
}

if [[ ${1:-} == off ]]; then
  off || stop "le service ne démarre pas ; voyez : journalctl -u $NAME"
  echo "L'assistant est arrêté et la clé est effacée."
  exit 0
fi
if [[ ${1:-} == page ]]; then
  shift
  [[ $# -gt 0 ]] || stop "quelles adresses règlent l'assistant ? assistant.sh page vous@votredomaine"
  for who in "$@"; do [[ $who =~ ^[^[:space:]@#]+@[A-Za-z0-9.-]+$ ]] || stop "$who n'est pas une adresse."; done
  install -d -m 755 "$CONF" "$DROP"
  printf '%s\n' "$@" >"$CONF/administrators"
  chmod 644 "$CONF/administrators"
  start="$(sed -n 's/^ExecStart=//p' "/etc/systemd/system/$NAME.service")"
  cat >"$DROP/assistant.conf" <<F
# Written by assistant.sh; "assistant.sh off" takes it away.
[Service]
ExecStart=
ExecStart=$start --assistant-settings $KEPT --administrators $CONF/administrators
# The provider is on the internet, at an address typed in MailCraft.
IPAddressDeny=
IPAddressAllow=
F
  # What was set here before goes: the page starts empty.
  rm -f "$CONF/assistant.json" "$CONF/assistant-key"
  if ! restart; then
    off || true
    stop "le service n'a pas démarré avec cette page : l'assistant est arrêté."
  fi
  echo "Connectez-vous à MailCraft avec l'une de ces adresses, puis touchez « Assistant » (ou ouvrez /m/assistant-settings)."
  exit 0
fi
[[ -z ${1:-} ]] || stop "usage : assistant.sh [page ADRESSE… | off]"
version="$(systemctl --version | sed -n '1s/^systemd \([0-9]\+\).*/\1/p')"
[[ ${version:-0} -ge 247 ]] || stop "il faut systemd 247 ou plus récent (Debian 11, Ubuntu 22.04)."

cat <<'F'
Quel fournisseur d'IA ? Les demandes de vos utilisateurs, et les mails que l'assistant
doit lire pour y répondre, lui seront envoyés. Chacun doit l'accepter avant de s'en servir.

  1  Groq           clé : https://console.groq.com/keys
  2  Google Gemini  clé : https://aistudio.google.com/apikey
  3  OpenAI         clé : https://platform.openai.com/api-keys
  4  Autre          l'URL d'un serveur compatible OpenAI (OpenRouter, Mistral, Ollama…)
F
read -rp "Votre choix [1] : " choice
# The same as the desktop app's (crates/assistant/src/config.rs; a test keeps them so).
case "${choice:-1}" in
  1) base=https://api.groq.com/openai/v1 model=openai/gpt-oss-120b voice=whisper-large-v3-turbo ;;
  2) base=https://generativelanguage.googleapis.com/v1beta/openai model=gemini-3.8-flash voice="" ;;
  3) base=https://api.openai.com/v1 model=gpt-5.6-luna voice=gpt-transcribe ;;
  4)
    read -rp "L'URL, jusqu'à /v1 (https://…/v1) : " base
    base="${base%/}"
    base="${base%/chat/completions}"
    # The key and the mail go there: over TLS, or to this machine.
    [[ $base =~ ^https://[A-Za-z0-9.-]+(:[0-9]+)?(/[A-Za-z0-9._~/-]*)?$ || $base =~ ^http://(127\.0\.0\.1|localhost)(:[0-9]+)?(/[A-Za-z0-9._~/-]*)?$ ]] ||
      stop "il faut une adresse en https:// (ou http://127.0.0.1 pour un modèle sur ce serveur)."
    read -rp "Le nom du modèle : " model
    read -rp "Le modèle qui écrit ce qu'on dicte (vide : celui du dessus) : " voice
    [[ $model =~ ^[A-Za-z0-9._:/@+-]{1,120}$ && $voice =~ ^[A-Za-z0-9._:/@+-]{0,120}$ ]] || stop "ce n'est pas un nom de modèle."
    ;;
  *) stop "répondez 1, 2, 3 ou 4." ;;
esac
read -rsp "La clé (elle ne s'affiche pas) : " key
echo
# (A model on this machine seldom wants one.)
[[ $key =~ ^[[:graph:]]{8,500}$ || ( -z $key && $base == http://* ) ]] || stop "ce n'est pas une clé."

install -d -m 755 "$CONF" "$DROP"
printf '{"base":"%s","model":"%s","voiceModel":"%s"}\n' "$base" "$model" "$voice" >"$CONF/assistant.json"
chmod 644 "$CONF/assistant.json"
rm -f "$CONF/assistant-key"
(umask 077 && printf '%s' "$key" >"$CONF/assistant-key")
unset key
start="$(sed -n 's/^ExecStart=//p' "/etc/systemd/system/$NAME.service")"
cat >"$DROP/assistant.conf" <<F
# Written by assistant.sh; "assistant.sh off" takes it away.
[Service]
ExecStart=
ExecStart=$start --assistant $CONF/assistant.json
LoadCredential=assistant-key:$CONF/assistant-key
# The provider is on the internet, at addresses that change.
IPAddressDeny=
IPAddressAllow=
F
if ! restart; then
  off || true
  stop "le service n'a pas démarré avec l'assistant : il est remis comme avant."
fi
cat <<F

L'assistant est prêt : touchez « Assistant » (sur téléphone, ou partout avec la version légère).
Chaque adresse a 150 demandes par jour au plus. Pour l'arrêter : $0 off
F

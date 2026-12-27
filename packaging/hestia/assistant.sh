#!/usr/bin/env bash
# SPDX-FileCopyrightText: MailCraft contributors
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# The assistant of the webmail: turn it on with the address, the key and the model you give, or off.
# Run again, it offers what is set, to change one thing. No service and no model is written here.
# The key is typed here, hidden, and kept in a file only root reads; systemd hands it to the
# service. Without this script the service can't reach anything but this machine.
#
# Usage (as root): assistant.sh          asks what it needs
#                  assistant.sh off      turns it off and erases the key
set -euo pipefail
NAME=mailcraft-webmail
CONF=/etc/$NAME
DROP=/etc/systemd/system/$NAME.service.d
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
  rm -f "$DROP/assistant.conf" "$CONF/assistant.json" "$CONF/assistant-key"
  rmdir "$DROP" 2>/dev/null || true
  restart
}

if [[ ${1:-} == off ]]; then
  off || stop "le service ne démarre pas ; voyez : journalctl -u $NAME"
  echo "L'assistant est arrêté et la clé est effacée."
  exit 0
fi
[[ -z ${1:-} ]] || stop "usage : assistant.sh [off]"
version="$(systemctl --version | sed -n '1s/^systemd \([0-9]\+\).*/\1/p')"
[[ ${version:-0} -ge 247 ]] || stop "il faut systemd 247 ou plus récent (Debian 11, Ubuntu 22.04)."

# What is set now is offered again: Enter keeps it. Nothing else is filled in for anybody.
was() { [[ ! -f $CONF/assistant.json ]] || sed -n "s/.*\"$1\":\"\([^\"]*\)\".*/\1/p" "$CONF/assistant.json"; }
ask() { # <question> <what is set now>: the answer in $answer
  read -rp "$1${2:+ [$2]} : " answer
  answer="${answer:-$2}"
}
# The key goes to curl on its standard input, never on a command line others can list.
call() { # <path> [body]: the answer in $reply, its status in $status
  local body=()
  [[ -z ${2:-} ]] || body=(--data-binary "$2" -H 'Content-Type: application/json')
  local quoted="${key//\\/\\\\}"
  reply="$({ [[ -z $key ]] || printf 'header = "Authorization: Bearer %s"\n' "${quoted//\"/\\\"}"; } |
    curl -sS --max-time 60 --max-filesize 5000000 -K - "${body[@]}" -w '\n%{http_code}' "$base$1" 2>&1)" || true
  status="${reply##*$'\n'}"
  reply="${reply%$'\n'*}"
}

cat <<'F'
L'assistant parle à n'importe quel service « compatible OpenAI » : le vôtre, ou celui d'un
fournisseur. Les demandes de vos utilisateurs, et les mails que l'assistant doit lire pour
y répondre, lui seront envoyés. Chacun doit l'accepter avant de s'en servir.

F
old="$(was base)"
ask "L'URL de l'API (celle qui finit souvent par /v1)" "$old"
base="${answer%/}"
base="${base%/chat/completions}"
# The key and the mail go there: over TLS, or to this machine.
[[ $base =~ ^https://[A-Za-z0-9.-]+(:[0-9]+)?(/[A-Za-z0-9._~/-]*)?$ || $base =~ ^http://(127\.0\.0\.1|localhost)(:[0-9]+)?(/[A-Za-z0-9._~/-]*)?$ ]] ||
  stop "il faut une adresse en https:// (ou http://127.0.0.1 pour un modèle sur ce serveur)."
# (A key is for one address: another one never gets it.)
keep=""
if [[ $base == "$old" && -s $CONF/assistant-key ]]; then keep=" ; Entrée : garder la clé actuelle"; fi
read -rsp "La clé API (elle ne s'affiche pas$keep) : " key
echo
if [[ -z $key && -n $keep ]]; then key="$(cat "$CONF/assistant-key")"; fi
# (A model on this machine seldom wants one.)
[[ $key =~ ^[[:graph:]]{8,500}$ || (-z $key && $base == http://*) ]] || stop "ce n'est pas une clé."

echo "· les modèles de ce service"
call /models
models=()
if [[ $status == 200 ]]; then
  mapfile -t models < <(grep -o '"id"[[:space:]]*:[[:space:]]*"[^"]*"' <<<"$reply" | sed 's/.*"\([^"]*\)"$/\1/; s#^models/##' |
    grep -E '^[A-Za-z0-9._:/@+-]{1,120}$' | sort -u | head -n 200)
fi
if ((${#models[@]})); then
  for n in "${!models[@]}"; do printf '%4d  %s\n' "$((n + 1))" "${models[n]}"; done
else
  echo "  (il n'en donne pas la liste : écrivez le nom vous-même)"
fi
name() { # a number of the list, or a name as it is
  if [[ $1 =~ ^[0-9]{1,3}$ ]] && ((10#$1 >= 1 && 10#$1 <= ${#models[@]})); then printf '%s' "${models[10#$1 - 1]}"; else printf '%s' "$1"; fi
}
same() { if [[ $base == "$old" ]]; then was "$1"; fi; }
ask "Le modèle (son numéro ou son nom)" "$(same model)"
model="$(name "$answer")"
[[ $model =~ ^[A-Za-z0-9._:/@+-]{1,120}$ ]] || stop "ce n'est pas un nom de modèle."
echo "Pour la commande vocale : le modèle de transcription, ou « - » si le modèle ci-dessus écoute lui-même."
ask "Le modèle de transcription (son numéro, son nom, ou -)" "$(same voiceModel)"
voice="$(name "${answer:--}")"
[[ $voice != - ]] || voice=""
[[ $voice =~ ^[A-Za-z0-9._:/@+-]{0,120}$ ]] || stop "ce n'est pas un nom de modèle."

echo "· un essai"
call /chat/completions "{\"model\":\"$model\",\"messages\":[{\"role\":\"user\",\"content\":\"Réponds seulement : OK\"}]}"
if [[ $status == 200 ]]; then
  echo "  $model répond."
else
  echo "  Pas de réponse utilisable (code $status) : $(tr -d '\000-\037\177' <<<"$reply" | cut -c1-300)" >&2
  read -rp "Enregistrer quand même ? [o/N] : " answer
  [[ $answer == [oO]* ]] || stop "rien n'a été changé."
fi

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

L'assistant est prêt : le bouton « Assistant » est dans le webmail, une fois reconnecté.
Chaque adresse a 150 demandes par jour au plus. Pour l'arrêter : $0 off
F

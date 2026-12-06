#!/bin/sh
# Démarre l'écran virtuel, le partage d'écran (local au conteneur), noVNC, puis l'application.
# L'application est relancée automatiquement si on ferme sa fenêtre.
set -eu

: "${VNC_MOT_DE_PASSE:?Définissez VNC_MOT_DE_PASSE (8 caractères) dans le fichier .env}"
if [ "${#VNC_MOT_DE_PASSE}" -lt 8 ]; then
  echo "VNC_MOT_DE_PASSE doit faire 8 caractères (le protocole VNC n'utilise que les 8 premiers)." >&2
  exit 1
fi

# Les dossiers partagés doivent appartenir à l'utilisateur 1000 du conteneur.
for d in /data /documents; do
  if [ ! -w "$d" ]; then
    echo "Le dossier $d n'est pas accessible en écriture." >&2
    echo "Sur la machine hôte, dans le dossier du dépôt : sudo chown -R 1000:1000 donnees documents" >&2
    exit 1
  fi
done

LARGEUR="${ECRAN_LARGEUR:-1360}"
HAUTEUR="${ECRAN_HAUTEUR:-860}"

Xvfb :1 -screen 0 "${LARGEUR}x${HAUTEUR}x24" -nolisten tcp &
sleep 1

mkdir -p "$HOME/.vnc"
x11vnc -storepasswd "$VNC_MOT_DE_PASSE" "$HOME/.vnc/passwd" >/dev/null
# -localhost : le partage d'écran n'écoute qu'à l'intérieur du conteneur ; seul noVNC y accède.
x11vnc -display :1 -rfbauth "$HOME/.vnc/passwd" -localhost -forever -shared -quiet -noxdamage &

websockify --web /usr/share/novnc 6080 localhost:5900 &

while true; do
  logiciel_gestion_location || true
  sleep 1
done

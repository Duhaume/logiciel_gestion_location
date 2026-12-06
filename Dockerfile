# Gestion des locations — utilisable depuis un navigateur.
# L'application tourne dans un écran virtuel (Xvfb) ; noVNC l'affiche dans le navigateur, en HTTP.
# Aucun écran n'est nécessaire sur la machine hôte. Voir DOCKER.md.

FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY assets ./assets
COPY src ./src
RUN cargo build --release

FROM debian:bookworm-slim
# LibreOffice sert à convertir les anciens modèles .doc et à faire les PDF des contrats.
# Mettre LIBREOFFICE=0 pour une image plus petite (modèles .docx uniquement).
ARG LIBREOFFICE=1
# zenity : fenêtres « choisir un fichier / un dossier / enregistrer sous » (il n'y a pas de portail
# xdg-desktop dans le conteneur, l'application se rabat alors sur zenity).
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates libgl1 libegl1 libgl1-mesa-dri libxkbcommon0 libxkbcommon-x11-0 \
      libx11-6 libx11-xcb1 libxcursor1 libxrandr2 libxi6 fonts-dejavu-core \
      xvfb x11vnc novnc websockify python3-websockify zenity procps \
 && if [ "$LIBREOFFICE" = "1" ]; then apt-get install -y --no-install-recommends libreoffice-writer-nogui; fi \
 && apt-get clean && rm -rf /var/lib/apt/lists/*

# http://serveur:9080/ ouvre directement l'application
RUN printf '%s\n' '<!doctype html><meta charset="utf-8"><title>Gestion des locations</title>' \
      '<meta http-equiv="refresh" content="0; url=vnc.html?autoconnect=true&resize=scale&reconnect=true">' \
      > /usr/share/novnc/index.html

RUN useradd -m -u 1000 gestion \
 && mkdir -p /data /docs /documents /historique /import \
 && chown gestion:gestion /data /documents
COPY --from=build /src/target/release/logiciel_gestion_location /usr/local/bin/logiciel_gestion_location
COPY docker/demarrage.sh /usr/local/bin/demarrage.sh
RUN chmod 755 /usr/local/bin/demarrage.sh

ENV GESTION_LOCATION_DB=/data/gestion-location.sqlite \
    GESTION_LOCATION_DOCS=/docs \
    GESTION_LOCATION_SORTIE=/documents \
    GESTION_LOCATION_HISTORIQUE=/historique \
    GESTION_LOCATION_EXCEL="/import/Logiciel 24-26.xlsm" \
    LIBGL_ALWAYS_SOFTWARE=1 \
    HOME=/home/gestion \
    DISPLAY=:1

USER gestion
VOLUME ["/data", "/documents"]
EXPOSE 6080
ENTRYPOINT ["/usr/local/bin/demarrage.sh"]

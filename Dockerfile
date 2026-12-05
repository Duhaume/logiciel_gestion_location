# Gestion des locations — devis, factures, contrats
# Image en deux étapes : compilation Rust, puis une image légère qui affiche la fenêtre
# sur l'écran de l'ordinateur (X11 / Wayland / WSLg). Voir DOCKER.md.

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
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates libgl1 libegl1 libgl1-mesa-dri libxkbcommon0 libxkbcommon-x11-0 \
      libx11-6 libx11-xcb1 libxcursor1 libxrandr2 libxi6 \
      libwayland-client0 libwayland-cursor0 libwayland-egl1 xdg-utils fonts-dejavu-core \
 && if [ "$LIBREOFFICE" = "1" ]; then apt-get install -y --no-install-recommends libreoffice-writer-nogui; fi \
 && apt-get clean

RUN useradd -m -u 1000 gestion \
 && mkdir -p /data /docs /documents /historique /import \
 && chown gestion:gestion /data /documents
COPY --from=build /src/target/release/logiciel_gestion_location /usr/local/bin/logiciel_gestion_location

ENV GESTION_LOCATION_DB=/data/gestion-location.sqlite \
    GESTION_LOCATION_DOCS=/docs \
    GESTION_LOCATION_SORTIE=/documents \
    GESTION_LOCATION_HISTORIQUE=/historique \
    GESTION_LOCATION_EXCEL="/import/Logiciel 24-26.xlsm" \
    LIBGL_ALWAYS_SOFTWARE=1 \
    HOME=/home/gestion

USER gestion
VOLUME ["/data", "/documents"]
ENTRYPOINT ["/usr/local/bin/logiciel_gestion_location"]

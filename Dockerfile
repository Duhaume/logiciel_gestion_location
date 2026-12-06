# Gestion des locations — application web (http://serveur:9080/). Voir DOCKER.md.

FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY assets ./assets
COPY src ./src
RUN cargo build --release --locked

FROM debian:bookworm-slim
# LibreOffice sert à convertir les anciens modèles .doc et à faire les PDF des contrats.
# Mettre LIBREOFFICE=0 pour une image plus petite (modèles .docx uniquement).
ARG LIBREOFFICE=1
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates fonts-dejavu-core \
 && if [ "$LIBREOFFICE" = "1" ]; then apt-get install -y --no-install-recommends libreoffice-writer-nogui; fi \
 && apt-get clean && rm -rf /var/lib/apt/lists/*

RUN useradd -m -u 1000 gestion \
 && mkdir -p /data /docs /documents /historique /import \
 && chown gestion:gestion /data /documents
COPY --from=build /src/target/release/logiciel_gestion_location /usr/local/bin/logiciel_gestion_location

ENV GESTION_LOCATION_ADRESSE=0.0.0.0:9080 \
    GESTION_LOCATION_DB=/data/gestion-location.sqlite \
    GESTION_LOCATION_DOCS=/docs \
    GESTION_LOCATION_SORTIE=/documents \
    GESTION_LOCATION_HISTORIQUE=/historique \
    GESTION_LOCATION_EXCEL="/import/Logiciel 24-26.xlsm" \
    HOME=/home/gestion

USER gestion
VOLUME ["/data", "/documents"]
EXPOSE 9080
ENTRYPOINT ["/usr/local/bin/logiciel_gestion_location"]

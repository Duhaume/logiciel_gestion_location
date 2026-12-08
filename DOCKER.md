# Gestion des locations dans Docker

L'application est un serveur web : on l'utilise **depuis un navigateur**, sur `http://<serveur>:9080/`.
Aucun écran n'est nécessaire sur la machine hôte. Un seul conteneur, sans mot de passe supplémentaire :
la connexion se fait avec les comptes de l'application.

## Installation

```sh
cd logiciel_gestion_location                  # le dossier du dépôt
mkdir -p donnees documents
sudo chown -R 1000:1000 donnees documents     # l'application tourne avec l'utilisateur 1000
docker compose up -d --build
```

Ouvrir ensuite `http://<adresse-du-serveur>:9080/`. Au premier lancement, l'application demande de créer le
compte administrateur.

* Autre port : `PORT=8080` dans un fichier `.env` (voir `.env.exemple`).
* Image déjà prête (publiée par GitHub) au lieu de la construire : `IMAGE=ghcr.io/<compte>/logiciel_gestion_location:latest`
  dans `.env`, puis `docker compose pull && docker compose up -d`.
* Image plus petite sans LibreOffice : `docker compose build --build-arg LIBREOFFICE=0`
  (les modèles devront alors être en .docx).
* Mise à jour : `git pull && docker compose up -d --build`.
* Journal : `docker compose logs -f`.

## Dossiers partagés

| Sur le serveur | Dans le conteneur | Contenu |
|---|---|---|
| `donnees/` | `/data` | la base de données (à sauvegarder) |
| `modeles/` (ou `DOSSIER_MODELES`) | `/docs` | vos modèles Word : Convention Type, Facture Accompte, Modèle factures |
| `documents/` | `/documents` | devis, factures et conventions créés, un dossier par location : `<année>/<AAAA-MM-JJ> <client> (<n° devis>)/` (aussi téléchargés depuis le navigateur) |
| dossier `HISTORIQUE` | `/historique` | anciennes conventions et factures à reprendre |
| dossier `DOSSIER_EXCEL` | `/import` | le dossier qui contient `Logiciel 24-26.xlsm` |

## Sécurité

Le trafic n'est **pas chiffré** (HTTP). À utiliser sur le réseau local ou à travers un VPN ; ne pas ouvrir le
port 9080 sur internet sans reverse proxy HTTPS devant. Voir [SECURITE.md](SECURITE.md).

## Essai sans rien enregistrer

`docker compose run --rm -e GESTION_LOCATION_DEMO=1 -p 9081:9080 gestion-location` : base en mémoire avec des
exemples, compte `demo` / `Demo#2026`, sur `http://<serveur>:9081/`.

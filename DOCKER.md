# Gestion des locations dans Docker

L'application tourne dans un écran virtuel à l'intérieur du conteneur et s'utilise **depuis un navigateur**
(noVNC), en HTTP sur le port **9080**. Aucun écran n'est nécessaire sur la machine hôte.
Caddy sert de porte d'entrée : un mot de passe devant tout, l'application, et le téléchargement des documents
créés sur `http://<serveur>:9080/fichiers/`.

## Installation

```sh
cd logiciel_gestion_location             # le dossier du dépôt
cp .env.exemple .env
docker run --rm caddy:2 caddy hash-password --plaintext 'mot de passe du navigateur'
#   → coller le résultat entre apostrophes dans .env : ACCES_MDP_HASH='$2a$14$…'
#   → choisir aussi ACCES_UTILISATEUR et VNC_MOT_DE_PASSE (8 caractères)
mkdir -p donnees documents
sudo chown -R 1000:1000 donnees documents   # l'application tourne avec l'utilisateur 1000
docker compose up -d --build
```

Ouvrir ensuite `http://<adresse-du-serveur>:9080/` : identifiant et mot de passe du navigateur, mot de passe
noVNC, puis connexion à l'application (au premier lancement : création du compte administrateur).

**Changer le mot de passe du navigateur** : refaire `caddy hash-password`, remplacer `ACCES_MDP_HASH` dans `.env`,
puis `docker compose up -d` (Caddy redémarre avec le nouveau mot de passe).

* Autre port : `PORT=8080` dans `.env`.
* Image déjà prête (publiée par GitHub) au lieu de la construire : `IMAGE=ghcr.io/<compte>/logiciel_gestion_location:latest`
  dans `.env`, puis `docker compose pull && docker compose up -d`.
* Image plus petite sans LibreOffice : `docker compose build --build-arg LIBREOFFICE=0`
  (les modèles devront alors être en .docx).
* Taille de l'écran virtuel : `ECRAN_LARGEUR` / `ECRAN_HAUTEUR` (par défaut 1360 × 860).

## Dossiers partagés

| Sur le serveur | Dans le conteneur | Contenu |
|---|---|---|
| `donnees/` | `/data` | la base de données (à sauvegarder) |
| `modeles/` (ou `DOSSIER_MODELES`) | `/docs` | vos modèles Word : Convention Type, Facture Accompte, Modèle factures |
| `documents/` | `/documents` | devis, factures et conventions créés |
| dossier `HISTORIQUE` | `/historique` | anciennes conventions et factures à reprendre |
| dossier `DOSSIER_EXCEL` | `/import` | le dossier qui contient `Logiciel 24-26.xlsm` |

Les documents créés se téléchargent sur `http://<serveur>:9080/fichiers/` (derrière le même mot de passe).
Le bouton « Ouvrir » de l'application ne fait rien dans Docker.

## Reprendre l'historique (même les années précédentes)

1. **Paramètres → Reprendre les données de l'ancien classeur → Importer** : clients, devis de 2023 à
   aujourd'hui (Suivi_Devis + feuilles 2023…2027) et factures payées.
2. **Paramètres → Reprendre l'historique des conventions et factures** : l'application parcourt le
   dossier (`/historique` dans Docker), sous-dossiers compris, et relie chaque convention ou facture
   (Word ou PDF) dont le nom ou le contenu porte un numéro `SMJB-…` au devis correspondant. Les
   documents apparaissent ensuite dans la fiche du devis. Les modèles vierges sont ignorés.

Les deux opérations peuvent être relancées : rien n'est importé deux fois.

## Sécurité

Le trafic n'est **pas chiffré** (HTTP). À utiliser sur le réseau local ou à travers un VPN ; ne pas ouvrir le
port 9080 sur internet. Voir [SECURITE.md](SECURITE.md).

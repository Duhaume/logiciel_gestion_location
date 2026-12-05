# Gestion des locations dans Docker

L'application est une fenêtre de bureau : Docker la fait tourner dans un conteneur et l'affiche sur
l'écran de l'ordinateur. Les données restent sur l'ordinateur, dans des dossiers partagés.

## Dossiers partagés

| Dans l'ordinateur | Dans le conteneur | Contenu |
|---|---|---|
| `donnees/` | `/data` | la base de données (à sauvegarder) |
| `modeles/` (ou `DOSSIER_MODELES`) | `/docs` | vos modèles Word : Convention Type, Facture Accompte, Modèle factures |
| `documents/` | `/documents` | devis, factures et conventions créés |
| dossier `HISTORIQUE` | `/historique` | anciennes conventions et factures à reprendre |
| dossier `DOSSIER_EXCEL` | `/import` | le dossier qui contient `Logiciel 24-26.xlsm` |

## Lancer (Linux)

```sh
cd logiciel_gestion_location        # le dossier du dépôt
mkdir -p donnees documents
xhost +local:            # autorise le conteneur à ouvrir une fenêtre
HISTORIQUE="/chemin/vers/anciennes conventions et factures" \
DOSSIER_EXCEL="/chemin/vers/le dossier du classeur" \
docker compose up --build
```

## Lancer (Windows)

Avec Docker Desktop et WSL 2 (WSLg affiche les fenêtres Linux) : ouvrir un terminal Ubuntu (WSL),
aller dans le dossier du dépôt et lancer les mêmes commandes (sans `xhost`).
Les dossiers Windows se trouvent sous `/mnt/c/…`, par exemple
`DOSSIER_EXCEL="/mnt/c/Users/…/Documents/classeur"`.

## Reprendre l'historique (même les années précédentes)

1. **Paramètres → Reprendre les données de l'ancien classeur → Importer** : clients, devis de 2023 à
   aujourd'hui (Suivi_Devis + feuilles 2023…2027) et factures payées.
2. **Paramètres → Reprendre l'historique des conventions et factures** : l'application parcourt le
   dossier (`/historique` dans Docker), sous-dossiers compris, et relie chaque convention ou facture
   (Word ou PDF) dont le nom ou le contenu porte un numéro `SMJB-…` au devis correspondant. Les
   documents apparaissent ensuite dans la fiche du devis. Les modèles vierges sont ignorés.

Les deux opérations peuvent être relancées : rien n'est importé deux fois.

## Remarques

* Les fichiers créés s'ouvrent avec le bouton « Ouvrir » seulement hors Docker ; dans Docker ils sont
  dans `documents/`.
* Image déjà prête (publiée par GitHub) au lieu de la construire : `IMAGE_BUREAU=ghcr.io/<compte>/logiciel_gestion_location:latest`
  dans `.env`, puis `docker compose pull && docker compose up`.
* Pour une image plus petite sans LibreOffice : `docker compose build --build-arg LIBREOFFICE=0`
  (les modèles devront alors être en .docx).

## Accès par internet

Pour utiliser l'application depuis un navigateur, à distance et protégée (HTTPS, mot de passe, comptes
utilisateurs avec droits) : voir **SECURITE.md** et `docker-compose.web.yml`.

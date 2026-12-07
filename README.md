# Gestion des locations — devis, factures et contrats

Logiciel de gestion des locations d'un lieu (salle, foyer, salle de réunion), qui remplace le classeur Excel « Logiciel 24-26.xlsm » :
clients, devis bilingues FR/DE, factures (acompte, solde, totale), conventions générées depuis vos modèles Word,
recettes par année, charges, bilan et prévisionnel, création en lot, comptes utilisateurs avec droits.

Application web écrite en Rust (axum + htmx) : on l'utilise depuis un navigateur, à plusieurs en même temps.
Base de données SQLite dans un seul fichier. Déploiement par Docker.

> Dans le navigateur, un Word (facture, contrat) se télécharge pour être modifié, puis se renvoie avec le
> bouton ↑ : le PDF est refait automatiquement.

## Fonctions

| Écran | Ce qu'on y fait |
|---|---|
| Tableau de bord | locations à venir (paiement, contrat), événements passés à payer, choses à suivre |
| Dossier clients | fiches clients |
| Devis | calcul automatique avec la grille tarifaire, tri, filtres par année, statut, PDF bilingue |
| Factures | acompte / solde / totale, en Word (modifiable) et PDF, suivi des paiements |
| Contrats | convention depuis votre modèle Word (Word + PDF), ou texte intégré en Markdown (import .md / .txt / .docx) mis en page avec la trame des factures, aperçu en direct |
| Créer en lot | contrats et factures pour plusieurs devis d'un coup |
| Recettes, Charges, Bilan | recettes par année, dépenses, résultat, prévisionnel, export CSV |
| Tarifs & motifs | grille de prix et motifs FR/DE modifiables |
| Paramètres | en-tête des documents, logos, modèles Word, import de l'ancien classeur, historique, sauvegarde téléchargeable |
| Mails | mail d'un devis dans la langue du client (FR / DE / EN, fiche client) : devis / convention / factures en pièces jointes ; envoi groupé personnalisé à plusieurs clients ; envoi direct (SMTP) ou fichier .eml ; journal ; modèles ; relance des factures en retard |
| Mise en page | trame des factures et de l'en-tête des devis (couleurs, deux logos (en haut ou en pied), titres, textes, blocs), aperçu PDF en direct |
| Comptes utilisateurs | comptes, rôles (Administrateur, Gestion, Consultation), journal des connexions |

Un devis dont l'événement est passé depuis plus d'un mois est verrouillé (on peut encore le facturer).

## Installer

### Docker (serveur sans écran)

```sh
mkdir -p donnees documents && sudo chown -R 1000:1000 donnees documents
docker compose up -d --build
```

puis `http://<serveur>:9080/` — voir [DOCKER.md](DOCKER.md). L'image est aussi publiée automatiquement sur le
registre GitHub (`ghcr.io/<compte>/logiciel_gestion_location`).

### Compiler soi-même

```sh
cargo run --release          # serveur sur http://0.0.0.0:9080/ (GESTION_LOCATION_ADRESSE pour changer)
cargo test                   # tests
GESTION_LOCATION_DEMO=1 cargo run   # démonstration : base en mémoire, compte demo / Demo#2026
```

## Premiers pas

1. Créer le compte administrateur (premier lancement).
2. **Paramètres → Établissement** : nom de l'établissement, nom du lieu loué, logos ; puis l'en-tête et le pied de page des devis et factures, les coordonnées bancaires.
3. Déposer vos modèles Word dans `modeles/` (voir [modeles/README.md](modeles/README.md)).
4. **Paramètres → Importer** : reprendre clients, devis et factures de l'ancien classeur ; puis
   **Reprendre l'historique** pour relier les anciennes conventions et factures.

## Données et confidentialité

Rien de personnel n'est dans ce dépôt : la base (`donnees/`), les documents créés (`documents/`), vos modèles Word
(`modeles/`), le classeur et le fichier `.env` sont exclus par `.gitignore`. Pensez à sauvegarder `donnees/`.

## Où configurer (variables d'environnement)

| Variable | Rôle |
|---|---|
| `GESTION_LOCATION_ADRESSE` | adresse et port d'écoute (par défaut `0.0.0.0:9080`) |
| `GESTION_LOCATION_DB` | chemin du fichier de base de données |
| `GESTION_LOCATION_DOCS` | dossier des modèles Word |
| `GESTION_LOCATION_SORTIE` | dossier où ranger devis, factures et contrats |
| `GESTION_LOCATION_HISTORIQUE` | dossier des anciennes conventions / factures |
| `GESTION_LOCATION_EXCEL` | chemin de l'ancien classeur à importer |
| `GESTION_LOCATION_SOFFICE` | chemin de LibreOffice (conversion .doc et PDF des contrats) |

## Documents du projet

* [MECHANICS.md](MECHANICS.md) — règles de calcul reprises du classeur (formules, tarifs, numérotation)
* [DOCKER.md](DOCKER.md), [SECURITE.md](SECURITE.md)
* Polices DejaVu incluses : voir `assets/LICENCE-polices-DejaVu.txt`

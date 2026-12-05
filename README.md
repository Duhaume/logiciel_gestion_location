# Gestion des locations — devis, factures et contrats

Logiciel de gestion des locations d'un lieu (salle, foyer, salle de réunion), qui remplace le classeur Excel « Logiciel 24-26.xlsm » :
clients, devis bilingues FR/DE, factures (acompte, solde, totale), conventions générées depuis vos modèles Word,
recettes par année, charges, bilan et prévisionnel, création en lot, comptes utilisateurs avec droits.

Écrit en Rust (interface egui), base de données SQLite dans un seul fichier.

## Fonctions

| Écran | Ce qu'on y fait |
|---|---|
| Tableau de bord | locations à venir (paiement, contrat), événements passés à payer, choses à suivre |
| Dossier clients | fiches clients |
| Devis | calcul automatique avec la grille tarifaire, tri, filtres par année, statut, PDF bilingue |
| Factures | acompte / solde / totale, en Word (modifiable) et PDF, suivi des paiements |
| Contrats | convention remplie depuis votre modèle Word, Word + PDF |
| Créer en lot | contrats et factures pour plusieurs devis d'un coup |
| Recettes, Charges, Bilan | recettes par année, dépenses, résultat, prévisionnel, export CSV |
| Tarifs & motifs | grille de prix et motifs FR/DE modifiables |
| Paramètres | en-tête des documents, dossiers, import de l'ancien classeur, sauvegarde |
| Comptes utilisateurs | comptes, rôles (Administrateur, Gestion, Consultation), journal des connexions |

Un devis dont l'événement est passé depuis plus d'un mois est verrouillé (on peut encore le facturer).

## Installer

### Programme prêt à l'emploi

Onglet **Releases** du dépôt : télécharger `logiciel_gestion_location-windows.zip` (ou la version Linux), décompresser,
lancer `logiciel_gestion_location.exe`. Au premier lancement, créer le compte administrateur.

### Compiler soi-même

```sh
cargo build --release        # programme : target/release/logiciel_gestion_location
cargo test                   # tests
```

### Docker

* Sur un ordinateur (fenêtre) : `docker compose up --build` — voir [DOCKER.md](DOCKER.md).
* Sur un serveur, accessible depuis un navigateur avec HTTPS et mots de passe :
  `docker compose -f docker-compose.web.yml up -d --build` — voir [SECURITE.md](SECURITE.md).

Les images sont aussi publiées automatiquement sur le registre GitHub (`ghcr.io/<compte>/logiciel_gestion_location` et
`ghcr.io/<compte>/logiciel_gestion_location_web`).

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

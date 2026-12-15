//! Base de données SQLite normalisée (une table par notion, clés étrangères, contraintes).
//! Remplace les chaînes « Code » / « Code Dates » encodées du classeur Excel.

use chrono::{Datelike, NaiveDate};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

pub type Res<T> = Result<T, String>;

fn e<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

pub const SCHEMA: &str = r#"
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS parametres (
    cle    TEXT PRIMARY KEY,
    valeur TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS clients (
    id          INTEGER PRIMARY KEY,
    nom         TEXT NOT NULL,
    contact     TEXT NOT NULL DEFAULT '',
    telephone   TEXT NOT NULL DEFAULT '',
    email       TEXT NOT NULL DEFAULT '',
    adresse     TEXT NOT NULL DEFAULT '',
    code_postal TEXT NOT NULL DEFAULT '',
    ville       TEXT NOT NULL DEFAULT '',
    pays        TEXT NOT NULL DEFAULT '',
    notes       TEXT NOT NULL DEFAULT '',
    langue      TEXT NOT NULL DEFAULT 'fr'
);
CREATE TABLE IF NOT EXISTS motifs (
    code       INTEGER PRIMARY KEY,
    libelle_fr TEXT NOT NULL,
    libelle_de TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS tarifs (
    categorie TEXT NOT NULL CHECK (categorie IN ('studio','foyer','reunion','technicien')),
    code      REAL NOT NULL,
    libelle   TEXT NOT NULL DEFAULT '',
    prix      REAL NOT NULL,
    PRIMARY KEY (categorie, code)
);
-- jours fériés, vacances scolaires et fermetures, saisis à la main pour le calendrier
CREATE TABLE IF NOT EXISTS jours_speciaux (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    genre   TEXT NOT NULL CHECK (genre IN ('ferie','vacances','fermeture')),
    libelle TEXT NOT NULL DEFAULT '',
    debut   TEXT NOT NULL,
    fin     TEXT NOT NULL
);
-- nouvelle grille de tarifs, appliquée aux locations à partir de la date « tarifs_futurs_des »
CREATE TABLE IF NOT EXISTS tarifs_futurs (
    categorie TEXT NOT NULL CHECK (categorie IN ('studio','foyer','reunion','technicien')),
    code      REAL NOT NULL,
    libelle   TEXT NOT NULL DEFAULT '',
    prix      REAL NOT NULL,
    PRIMARY KEY (categorie, code)
);
CREATE TABLE IF NOT EXISTS devis (
    id             INTEGER PRIMARY KEY,
    numero         TEXT NOT NULL UNIQUE,
    version        INTEGER NOT NULL DEFAULT 1,
    client_id      INTEGER NOT NULL REFERENCES clients(id),
    date_devis     TEXT NOT NULL,
    motif_code     INTEGER REFERENCES motifs(code),
    studio_code    REAL NOT NULL DEFAULT 0,
    foyer_code     REAL NOT NULL DEFAULT 0,
    reunion_code   REAL NOT NULL DEFAULT 0,
    surtaxe        INTEGER NOT NULL DEFAULT 0,
    remise         INTEGER NOT NULL DEFAULT 0,
    tapis          INTEGER NOT NULL DEFAULT 0,
    technicien     INTEGER NOT NULL DEFAULT 0,
    plage          INTEGER NOT NULL DEFAULT 0,
    statut         TEXT NOT NULL DEFAULT 'brouillon'
                   CHECK (statut IN ('brouillon','envoye','accepte','refuse','annule')),
    date_signature TEXT,
    total          REAL NOT NULL DEFAULT 0,
    notes          TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS devis_dates (
    id       INTEGER PRIMARY KEY,
    devis_id INTEGER NOT NULL REFERENCES devis(id) ON DELETE CASCADE,
    genre    TEXT NOT NULL CHECK (genre IN ('jour','repetition')),
    jour     TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS devis_lignes (
    id            INTEGER PRIMARY KEY,
    devis_id      INTEGER NOT NULL REFERENCES devis(id) ON DELETE CASCADE,
    libelle_fr    TEXT NOT NULL,
    libelle_de    TEXT NOT NULL DEFAULT '',
    quantite      REAL NOT NULL DEFAULT 1,
    prix_unitaire REAL NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS factures (
    id            INTEGER PRIMARY KEY,
    -- numéro du devis + « -A » acompte, « -S » solde, « -T » facture totale ; unicité : index factures_numero_genre
    numero        TEXT NOT NULL,
    devis_id      INTEGER NOT NULL REFERENCES devis(id),
    genre         TEXT NOT NULL CHECK (genre IN ('acompte','solde','totale')),
    date_facture  TEXT NOT NULL,
    echeance      TEXT NOT NULL,
    montant       REAL NOT NULL,
    statut        TEXT NOT NULL DEFAULT 'emise' CHECK (statut IN ('emise','payee','annulee')),
    date_paiement TEXT,
    notes         TEXT NOT NULL DEFAULT '',
    docx          TEXT,
    pdf           TEXT,
    -- référence interne (n° de titre TIT…), non imprimée sur la facture
    titre         TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS contrats (
    id            INTEGER PRIMARY KEY,
    devis_id      INTEGER NOT NULL REFERENCES devis(id),
    modele        TEXT NOT NULL,
    fichier       TEXT NOT NULL,
    date_creation TEXT NOT NULL,
    statut        TEXT NOT NULL DEFAULT 'genere' CHECK (statut IN ('genere','envoye','signe'))
);
CREATE TABLE IF NOT EXISTS charge_labels (
    nom TEXT PRIMARY KEY
);
CREATE TABLE IF NOT EXISTS charges (
    id       INTEGER PRIMARY KEY,
    jour     TEXT NOT NULL,
    intitule TEXT NOT NULL,
    montant  REAL NOT NULL,
    label    TEXT NOT NULL DEFAULT 'Autre'
);
CREATE TABLE IF NOT EXISTS previsions (
    id      INTEGER PRIMARY KEY,
    annee   INTEGER NOT NULL,
    libelle TEXT NOT NULL,
    montant REAL NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_devis_client ON devis(client_id);
CREATE INDEX IF NOT EXISTS idx_dates_devis ON devis_dates(devis_id);
CREATE INDEX IF NOT EXISTS idx_factures_devis ON factures(devis_id);
CREATE TABLE IF NOT EXISTS documents (
    id       INTEGER PRIMARY KEY,
    devis_id INTEGER REFERENCES devis(id),
    numero   TEXT NOT NULL DEFAULT '',
    genre    TEXT NOT NULL CHECK (genre IN ('convention','facture','devis','autre')),
    fichier  TEXT NOT NULL UNIQUE,
    jour     TEXT
);
CREATE INDEX IF NOT EXISTS idx_documents_devis ON documents(devis_id);
"#;

// ---------------------------------------------------------------- types

#[derive(Clone, Debug, Default)]
pub struct Client {
    pub id: i64,
    pub nom: String,
    pub contact: String,
    pub telephone: String,
    pub email: String,
    pub adresse: String,
    pub code_postal: String,
    pub ville: String,
    pub pays: String,
    pub notes: String,
    /// Langue des mails : « fr », « de » ou « en » (vide = inchangée à l'enregistrement, « fr » pour un nouveau client).
    pub langue: String,
}

pub const LANGUES: [(&str, &str); 3] = [("fr", "Français"), ("de", "Deutsch"), ("en", "English")];

impl Client {
    /// Langue des mails, toujours l'une de LANGUES.
    pub fn langue(&self) -> &str {
        match self.langue.as_str() {
            "de" => "de",
            "en" => "en",
            _ => "fr",
        }
    }

    pub fn adresse_complete(&self) -> String {
        // CréaDevis!B16 : adresse & " - " & CP & " " & ville
        let mut s = self.adresse.trim().to_string();
        let cpv = format!("{} {}", self.code_postal.trim(), self.ville.trim()).trim().to_string();
        if !cpv.is_empty() {
            if !s.is_empty() {
                s.push_str(" - ");
            }
            s.push_str(&cpv);
        }
        s
    }
}

#[derive(Clone, Debug, Default)]
pub struct Motif {
    pub code: i64,
    pub fr: String,
    pub de: String,
}

#[derive(Clone, Debug)]
pub struct Tarif {
    pub categorie: String,
    pub code: f64,
    pub libelle: String,
    pub prix: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Ligne {
    /// Identifiant en base (les lignes sont réécrites à chaque enregistrement du devis).
    #[allow(dead_code)]
    pub id: i64,
    pub fr: String,
    pub de: String,
    pub quantite: f64,
    pub prix_unitaire: f64,
}

#[derive(Clone, Debug)]
pub struct Devis {
    pub id: i64,
    pub numero: String,
    pub version: i64,
    pub client_id: i64,
    pub date_devis: NaiveDate,
    pub motif_code: Option<i64>,
    pub studio: f64,
    pub foyer: f64,
    pub reunion: f64,
    pub surtaxe: i64,
    pub remise: i64,
    pub tapis: bool,
    pub technicien: i64,
    pub plage: bool,
    pub statut: String,
    pub date_signature: Option<NaiveDate>,
    pub total: f64,
    pub notes: String,
    pub jours: Vec<NaiveDate>,
    pub repetitions: Vec<NaiveDate>,
    pub lignes: Vec<Ligne>,
}

impl Devis {
    pub fn nouveau(today: NaiveDate) -> Self {
        Devis {
            id: 0,
            numero: String::new(),
            version: 1,
            client_id: 0,
            date_devis: today,
            motif_code: None,
            studio: 0.0,
            foyer: 0.0,
            reunion: 0.0,
            surtaxe: 0,
            remise: 0,
            tapis: false,
            technicien: 0,
            plage: false,
            statut: "brouillon".into(),
            date_signature: None,
            total: 0.0,
            notes: String::new(),
            jours: vec![today],
            repetitions: vec![],
            lignes: vec![],
        }
    }
    pub fn premier_jour(&self) -> Option<NaiveDate> {
        self.jours.iter().min().copied()
    }
    pub fn dernier_jour(&self) -> Option<NaiveDate> {
        self.jours.iter().max().copied()
    }
    /// « Exercice » = année du 1er jour (Suivi_Devis!N).
    pub fn exercice(&self) -> i32 {
        self.premier_jour().unwrap_or(self.date_devis).year()
    }
}

#[derive(Clone, Debug)]
pub struct Facture {
    pub id: i64,
    pub numero: String,
    pub devis_id: i64,
    pub genre: String,
    pub date_facture: NaiveDate,
    pub echeance: NaiveDate,
    pub montant: f64,
    pub statut: String,
    pub date_paiement: Option<NaiveDate>,
    pub notes: String,
    /// Version Word modifiable (.docx) et version PDF archivée.
    pub docx: Option<String>,
    pub pdf: Option<String>,
    /// référence interne (n° de titre TIT…), non imprimée
    pub titre: String,
}

#[derive(Clone, Debug)]
pub struct JourSpecial {
    pub id: i64,
    /// « ferie », « vacances » ou « fermeture »
    pub genre: String,
    pub libelle: String,
    pub debut: NaiveDate,
    pub fin: NaiveDate,
}

impl JourSpecial {
    pub fn nom_genre(&self) -> &'static str {
        match self.genre.as_str() {
            "ferie" => "Jour férié",
            "vacances" => "Vacances scolaires",
            _ => "Fermeture",
        }
    }
    pub fn contient(&self, j: NaiveDate) -> bool {
        j >= self.debut && j <= self.fin
    }
}

#[derive(Clone, Debug)]
pub struct Contrat {
    pub id: i64,
    pub devis_id: i64,
    pub modele: String,
    /// Version Word modifiable (.docx).
    pub fichier: String,
    pub date_creation: NaiveDate,
    pub statut: String,
    /// Version PDF archivée.
    pub pdf: Option<String>,
    /// Version signée déposée (scan ou PDF signé), rangée à côté : « <nom du fichier>-S.<ext> ».
    pub signe: Option<String>,
}

/// Document d'archive (convention, facture… des années précédentes) relié à un devis.
#[derive(Clone, Debug)]
pub struct Document {
    pub id: i64,
    pub devis_id: Option<i64>,
    pub numero: String,
    pub genre: String,
    pub fichier: String,
    pub jour: Option<NaiveDate>,
}

#[derive(Clone, Debug)]
pub struct Charge {
    pub id: i64,
    pub jour: NaiveDate,
    pub intitule: String,
    pub montant: f64,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct Prevision {
    pub id: i64,
    pub annee: i64,
    pub libelle: String,
    pub montant: f64,
}

// ---------------------------------------------------------------- helpers

pub fn d2s(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}
pub fn s2d(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok()
}
fn s2d_or(s: String) -> NaiveDate {
    s2d(&s).unwrap_or_else(|| NaiveDate::from_ymd_opt(2000, 1, 1).unwrap())
}

/// Anciennes bases : le numéro de facture était unique. Désormais le numéro est celui du devis
/// (acompte et solde le partagent) : unicité sur (numéro, type) pour les factures non annulées.
fn migre_factures(conn: &Connection) -> Res<()> {
    let sql: String = conn.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='factures'", [], |r| r.get(0)).map_err(e)?;
    if sql.contains("NOT NULL UNIQUE") {
        let _ = conn.execute("ALTER TABLE factures ADD COLUMN docx TEXT", []);
        let _ = conn.execute("ALTER TABLE factures ADD COLUMN pdf TEXT", []);
        let _ = conn.execute("ALTER TABLE factures ADD COLUMN titre TEXT NOT NULL DEFAULT ''", []);
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             BEGIN;
             CREATE TABLE factures_nouv (
                 id            INTEGER PRIMARY KEY,
                 numero        TEXT NOT NULL,
                 devis_id      INTEGER NOT NULL REFERENCES devis(id),
                 genre         TEXT NOT NULL CHECK (genre IN ('acompte','solde','totale')),
                 date_facture  TEXT NOT NULL,
                 echeance      TEXT NOT NULL,
                 montant       REAL NOT NULL,
                 statut        TEXT NOT NULL DEFAULT 'emise' CHECK (statut IN ('emise','payee','annulee')),
                 date_paiement TEXT,
                 notes         TEXT NOT NULL DEFAULT '',
                 docx          TEXT,
                 pdf           TEXT,
                 titre         TEXT NOT NULL DEFAULT ''
             );
             INSERT INTO factures_nouv SELECT id,numero,devis_id,genre,date_facture,echeance,montant,statut,date_paiement,notes,docx,pdf,titre FROM factures;
             DROP TABLE factures;
             ALTER TABLE factures_nouv RENAME TO factures;
             COMMIT;
             PRAGMA foreign_keys = ON;",
        )
        .map_err(e)?;
    }
    conn.execute_batch("CREATE UNIQUE INDEX IF NOT EXISTS factures_numero_genre ON factures(numero, genre) WHERE statut <> 'annulee';").map_err(e)?;
    // Factures reprises de l'ancien classeur : la colonne « Payé » contenait le code du titre.
    // Il devient la référence TIT et la facture prend le numéro du devis + « -T ».
    conn.execute(
        "UPDATE factures SET titre = numero,
                numero = (SELECT d.numero FROM devis d WHERE d.id = factures.devis_id) || '-T'
         WHERE notes = 'Importée du classeur (colonne Payé)' AND titre = '' AND genre = 'totale'
           AND numero NOT LIKE '%-T'
           AND NOT EXISTS (SELECT 1 FROM factures g, devis d WHERE d.id = factures.devis_id AND g.numero = d.numero || '-T' AND g.genre = 'totale')",
        [],
    )
    .map_err(e)?;
    Ok(())
}

pub struct Db {
    pub conn: Connection,
    /// Rôle de la personne connectée ; `None` = aucun contrôle (démarrage, import interne, tests).
    pub role: Option<crate::comptes::Role>,
}

impl Db {
    pub fn open(path: &Path) -> Res<Db> {
        if let Some(p) = path.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let conn = Connection::open(path).map_err(e)?;
        Self::init(conn)
    }
    pub fn memory() -> Res<Db> {
        Self::init(Connection::open_in_memory().map_err(e)?)
    }
    fn init(conn: Connection) -> Res<Db> {
        conn.execute_batch(SCHEMA).map_err(e)?;
        migre_factures(&conn)?;
        // évolutions de la base : colonnes ajoutées aux bases déjà créées (l'erreur « colonne existante » est normale)
        for sql in [
            "ALTER TABLE contrats ADD COLUMN pdf TEXT",
            "ALTER TABLE factures ADD COLUMN docx TEXT",
            "ALTER TABLE factures ADD COLUMN pdf TEXT",
            "ALTER TABLE clients ADD COLUMN langue TEXT NOT NULL DEFAULT 'fr'",
            "ALTER TABLE factures ADD COLUMN titre TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE devis ADD COLUMN dates_initiales TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE contrats ADD COLUMN signe TEXT",
        ] {
            let _ = conn.execute(sql, []);
        }
        // Codes d'exception du classeur (confirmé par la personne) : libellés neutres « Exception »
        // sur les bases déjà créées avec les anciens libellés provisoires.
        let _ = conn.execute(
            "UPDATE tarifs SET libelle='Exception' WHERE
               (categorie='studio' AND code=8 AND libelle IN ('Technique','8 jours (Technique)')) OR
               (categorie='foyer' AND code=7 AND libelle='Forfait 7') OR
               (categorie='reunion' AND code=7 AND libelle='Forfait 7') OR
               (categorie='reunion' AND code=9 AND libelle='Soirée')",
            [],
        );
        crate::comptes::schema(&conn)?;
        crate::mails::schema(&conn)?;
        crate::ressources::schema(&conn)?;
        let db = Db { conn, role: None };
        db.seed_defaults()?;
        Ok(db)
    }

    /// Valeurs par défaut reprises de la feuille Tarifs (voir MECHANICS.md).
    fn seed_defaults(&self) -> Res<()> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM tarifs", [], |r| r.get(0))
            .map_err(e)?;
        if n == 0 {
            let studio: &[(f64, &str, f64)] = &[
                (0.0, "Aucun", 0.0),
                (1.0, "1 jour", 1200.0),
                (2.0, "2 jours", 2200.0),
                (3.0, "3 jours", 3000.0),
                (4.0, "4 jours", 3600.0),
                (5.0, "5 jours", 4100.0),
                (6.0, "6 jours", 4500.0),
                (7.0, "7 jours", 4900.0),
                (8.0, "Exception", 6100.0),
                (9.0, "Soirée", 900.0),
            ];
            let foyer: &[(f64, &str, f64)] = &[
                (0.0, "Aucun", 0.0),
                (1.0, "1 jour", 500.0),
                (2.0, "2 jours", 900.0),
                (3.0, "3 jours", 1300.0),
                (4.0, "4 jours", 1800.0),
                (5.0, "5 jours", 2000.0),
                (7.0, "Exception", 720.0),
                (9.0, "Soirée", 400.0),
            ];
            let reunion: &[(f64, &str, f64)] = &[
                (0.0, "Aucune", 0.0),
                (0.5, "Demi-journée", 125.0),
                (1.0, "1 jour", 250.0),
                (2.0, "2 jours", 500.0),
                (3.0, "3 jours", 750.0),
                (4.0, "4 jours", 1000.0),
                (5.0, "5 jours", 1100.0),
                (6.0, "6 jours", 1350.0),
                (7.0, "Exception", 75.0),
                (9.0, "Exception", 25.0),
            ];
            let tech: &[(f64, &str, f64)] = &[
                (0.0, "Aucun", 0.0),
                (1.0, "1 technicien", 240.0),
                (2.0, "2 techniciens", 480.0),
                (3.0, "3 techniciens", 720.0),
            ];
            for (cat, rows) in [("studio", studio), ("foyer", foyer), ("reunion", reunion), ("technicien", tech)] {
                for (c, l, p) in rows {
                    self.conn
                        .execute(
                            "INSERT OR IGNORE INTO tarifs(categorie,code,libelle,prix) VALUES (?1,?2,?3,?4)",
                            params![cat, c, l, p],
                        )
                        .map_err(e)?;
                }
            }
        }
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM motifs", [], |r| r.get(0))
            .map_err(e)?;
        if n == 0 {
            let motifs = [
                (101, "Représentation théâtrale", "Theateraufführung"),
                (102, "Spectacle de Danse", "Tanzaufführung"),
                (103, "Conférence", "Konferenz"),
                (104, "Concert", "Konzert"),
                (105, "Comédie", "Komödie"),
                (106, "Privatisation", "Privatisierung"),
                (107, "Projection de Film", "Filmvorführung"),
                (108, "Événement Caritatif", "Spendenaktion"),
                (109, "Répétition", "Probe"),
                (110, "Comédie Musicale", "Musical"),
                (111, "Opéra", "Oper"),
                (112, "Lecture", "Lesung"),
                (113, "Refacturation Matériel", "Materialweiterverrechnung"),
            ];
            for (c, f, d) in motifs {
                self.conn
                    .execute("INSERT OR IGNORE INTO motifs(code,libelle_fr,libelle_de) VALUES (?1,?2,?3)", params![c, f, d])
                    .map_err(e)?;
            }
        }
        for l in ["Ménage", "Entretien", "Matériel", "Salaire", "Autre"] {
            self.conn
                .execute("INSERT OR IGNORE INTO charge_labels(nom) VALUES (?1)", params![l])
                .map_err(e)?;
        }
        Ok(())
    }

    // ------------------------------------------------------------ paramètres
    /// Tous les paramètres enregistrés.
    pub fn params_tous(&self) -> Vec<(String, String)> {
        let mut st = match self.conn.prepare("SELECT cle, valeur FROM parametres") {
            Ok(st) => st,
            Err(_) => return vec![],
        };
        st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map(|v| v.flatten().collect()).unwrap_or_default()
    }
    pub fn param(&self, cle: &str) -> Option<String> {
        self.conn
            .query_row("SELECT valeur FROM parametres WHERE cle=?1", params![cle], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }
    pub fn set_param(&self, cle: &str, valeur: &str) -> Res<()> {
        self.droit_parametre(cle)?;
        self.conn
            .execute(
                "INSERT INTO parametres(cle,valeur) VALUES (?1,?2) ON CONFLICT(cle) DO UPDATE SET valeur=excluded.valeur",
                params![cle, valeur],
            )
            .map_err(e)?;
        Ok(())
    }

    // ------------------------------------------------------------ clients
    pub fn clients(&self) -> Res<Vec<Client>> {
        let mut st = self
            .conn
            .prepare("SELECT id,nom,contact,telephone,email,adresse,code_postal,ville,pays,notes,langue FROM clients ORDER BY id")
            .map_err(e)?;
        let rows = st
            .query_map([], |r| {
                Ok(Client {
                    id: r.get(0)?,
                    nom: r.get(1)?,
                    contact: r.get(2)?,
                    telephone: r.get(3)?,
                    email: r.get(4)?,
                    adresse: r.get(5)?,
                    code_postal: r.get(6)?,
                    ville: r.get(7)?,
                    pays: r.get(8)?,
                    notes: r.get(9)?,
                    langue: r.get(10)?,
                })
            })
            .map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }
    /// Nouveau numéro client : le plus grand + 1 (Dossier_Client commence à 10).
    pub fn next_client_id(&self) -> i64 {
        self.conn
            .query_row("SELECT COALESCE(MAX(id), 9) + 1 FROM clients", [], |r| r.get(0))
            .unwrap_or(10)
    }
    pub fn save_client(&self, c: &Client) -> Res<i64> {
        self.ecrire()?;
        let id = if c.id == 0 { self.next_client_id() } else { c.id };
        self.conn
            .execute(
                "INSERT INTO clients(id,nom,contact,telephone,email,adresse,code_postal,ville,pays,notes,langue)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,CASE WHEN ?11='' THEN 'fr' ELSE ?11 END)
                 ON CONFLICT(id) DO UPDATE SET nom=excluded.nom, contact=excluded.contact, telephone=excluded.telephone,
                   email=excluded.email, adresse=excluded.adresse, code_postal=excluded.code_postal, ville=excluded.ville,
                   pays=excluded.pays, notes=excluded.notes,
                   langue=CASE WHEN ?11='' THEN clients.langue ELSE ?11 END",
                params![id, c.nom.trim(), c.contact.trim(), c.telephone.trim(), c.email.trim(), c.adresse.trim(),
                        c.code_postal.trim(), c.ville.trim(), c.pays.trim().to_uppercase(), c.notes,
                        if c.langue.is_empty() { "" } else { c.langue() }],
            )
            .map_err(e)?;
        Ok(id)
    }
    pub fn delete_client(&self, id: i64) -> Res<()> {
        self.ecrire()?;
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM devis WHERE client_id=?1", params![id], |r| r.get(0))
            .map_err(e)?;
        if n > 0 {
            return Err(format!("Ce client a {n} devis : impossible de le supprimer."));
        }
        self.conn.execute("DELETE FROM clients WHERE id=?1", params![id]).map_err(e)?;
        Ok(())
    }

    // ------------------------------------------------------------ motifs & tarifs
    pub fn motifs(&self) -> Res<Vec<Motif>> {
        let mut st = self.conn.prepare("SELECT code,libelle_fr,libelle_de FROM motifs ORDER BY code").map_err(e)?;
        let rows = st
            .query_map([], |r| Ok(Motif { code: r.get(0)?, fr: r.get(1)?, de: r.get(2)? }))
            .map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }
    pub fn save_motif(&self, m: &Motif) -> Res<()> {
        self.admin()?;
        self.conn
            .execute(
                "INSERT INTO motifs(code,libelle_fr,libelle_de) VALUES (?1,?2,?3)
                 ON CONFLICT(code) DO UPDATE SET libelle_fr=excluded.libelle_fr, libelle_de=excluded.libelle_de",
                params![m.code, m.fr.trim(), m.de.trim()],
            )
            .map_err(e)?;
        Ok(())
    }
    pub fn jours_speciaux(&self) -> Res<Vec<JourSpecial>> {
        let mut st = self.conn.prepare("SELECT id,genre,libelle,debut,fin FROM jours_speciaux ORDER BY debut, fin, id").map_err(e)?;
        let rows = st
            .query_map([], |r| {
                let d = |i: usize| -> rusqlite::Result<NaiveDate> {
                    let s: String = r.get(i)?;
                    NaiveDate::parse_from_str(&s, "%Y-%m-%d").map_err(|x| rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(x)))
                };
                Ok(JourSpecial { id: r.get(0)?, genre: r.get(1)?, libelle: r.get(2)?, debut: d(3)?, fin: d(4)? })
            })
            .map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }
    pub fn ajoute_jour_special(&self, j: &JourSpecial) -> Res<i64> {
        self.ecrire()?;
        if !["ferie", "vacances", "fermeture"].contains(&j.genre.as_str()) {
            return Err("Type inconnu.".into());
        }
        if j.fin < j.debut {
            return Err("La date de fin est avant la date de début.".into());
        }
        self.conn
            .execute(
                "INSERT INTO jours_speciaux(genre,libelle,debut,fin) VALUES (?1,?2,?3,?4)",
                params![j.genre, j.libelle, j.debut.format("%Y-%m-%d").to_string(), j.fin.format("%Y-%m-%d").to_string()],
            )
            .map_err(e)?;
        Ok(self.conn.last_insert_rowid())
    }
    pub fn supprime_jour_special(&self, id: i64) -> Res<()> {
        self.ecrire()?;
        self.conn.execute("DELETE FROM jours_speciaux WHERE id=?1", params![id]).map_err(e)?;
        Ok(())
    }

    pub fn tarifs(&self) -> Res<Vec<Tarif>> {
        self.tarifs_grille(false)
    }
    pub fn tarifs_futurs(&self) -> Res<Vec<Tarif>> {
        self.tarifs_grille(true)
    }
    fn table_tarifs(futurs: bool) -> &'static str {
        if futurs { "tarifs_futurs" } else { "tarifs" }
    }
    pub fn tarifs_grille(&self, futurs: bool) -> Res<Vec<Tarif>> {
        let mut st = self
            .conn
            .prepare(&format!("SELECT categorie,code,libelle,prix FROM {} ORDER BY categorie,code", Self::table_tarifs(futurs)))
            .map_err(e)?;
        let rows = st
            .query_map([], |r| Ok(Tarif { categorie: r.get(0)?, code: r.get(1)?, libelle: r.get(2)?, prix: r.get(3)? }))
            .map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }
    pub fn save_tarif_grille(&self, t: &Tarif, futurs: bool) -> Res<()> {
        self.admin()?;
        self.conn
            .execute(
                &format!(
                    "INSERT INTO {}(categorie,code,libelle,prix) VALUES (?1,?2,?3,?4)
                     ON CONFLICT(categorie,code) DO UPDATE SET libelle=excluded.libelle, prix=excluded.prix",
                    Self::table_tarifs(futurs)
                ),
                params![t.categorie, t.code, t.libelle, t.prix],
            )
            .map_err(e)?;
        Ok(())
    }
    pub fn delete_tarif_grille(&self, cat: &str, code: f64, futurs: bool) -> Res<()> {
        self.admin()?;
        self.conn
            .execute(&format!("DELETE FROM {} WHERE categorie=?1 AND code=?2", Self::table_tarifs(futurs)), params![cat, code])
            .map_err(e)?;
        Ok(())
    }
    /// Nouvelle grille = copie de la grille actuelle (pour la modifier ensuite).
    pub fn copie_tarifs_vers_futurs(&self) -> Res<usize> {
        self.admin()?;
        self.conn.execute("DELETE FROM tarifs_futurs", []).map_err(e)?;
        self.conn.execute("INSERT INTO tarifs_futurs SELECT * FROM tarifs", []).map_err(e)
    }
    /// La nouvelle grille devient la grille actuelle (après la date de passage, pour repartir propre).
    pub fn bascule_tarifs_futurs(&self) -> Res<usize> {
        self.admin()?;
        let n: i64 = self.conn.query_row("SELECT COUNT(*) FROM tarifs_futurs", [], |r| r.get(0)).map_err(e)?;
        if n == 0 {
            return Err("La nouvelle grille est vide.".into());
        }
        self.conn.execute("DELETE FROM tarifs", []).map_err(e)?;
        let n = self.conn.execute("INSERT INTO tarifs SELECT * FROM tarifs_futurs", []).map_err(e)?;
        self.conn.execute("DELETE FROM tarifs_futurs", []).map_err(e)?;
        self.set_param("tarifs_futurs_des", "")?;
        Ok(n)
    }
    pub fn vide_tarifs_futurs(&self) -> Res<()> {
        self.admin()?;
        self.conn.execute("DELETE FROM tarifs_futurs", []).map_err(e)?;
        self.set_param("tarifs_futurs_des", "")?;
        Ok(())
    }

    // ------------------------------------------------------------ devis
    fn load_devis_row(r: &rusqlite::Row) -> rusqlite::Result<Devis> {
        Ok(Devis {
            id: r.get(0)?,
            numero: r.get(1)?,
            version: r.get(2)?,
            client_id: r.get(3)?,
            date_devis: s2d_or(r.get(4)?),
            motif_code: r.get(5)?,
            studio: r.get(6)?,
            foyer: r.get(7)?,
            reunion: r.get(8)?,
            surtaxe: r.get(9)?,
            remise: r.get(10)?,
            tapis: r.get::<_, i64>(11)? != 0,
            technicien: r.get(12)?,
            plage: r.get::<_, i64>(13)? != 0,
            statut: r.get(14)?,
            date_signature: r.get::<_, Option<String>>(15)?.and_then(|s| s2d(&s)),
            total: r.get(16)?,
            notes: r.get(17)?,
            jours: vec![],
            repetitions: vec![],
            lignes: vec![],
        })
    }
    pub fn devis_list(&self) -> Res<Vec<Devis>> {
        let mut st = self
            .conn
            .prepare(
                "SELECT id,numero,version,client_id,date_devis,motif_code,studio_code,foyer_code,reunion_code,surtaxe,remise,
                        tapis,technicien,plage,statut,date_signature,total,notes FROM devis ORDER BY date_devis DESC, id DESC",
            )
            .map_err(e)?;
        let mut list: Vec<Devis> = st
            .query_map([], Self::load_devis_row)
            .map_err(e)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(e)?;
        // dates & lignes en deux requêtes
        let mut dates = self.conn.prepare("SELECT devis_id,genre,jour FROM devis_dates ORDER BY jour").map_err(e)?;
        let drows = dates
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))
            .map_err(e)?;
        let mut idx = std::collections::HashMap::new();
        for (i, d) in list.iter().enumerate() {
            idx.insert(d.id, i);
        }
        for row in drows {
            let (id, genre, jour) = row.map_err(e)?;
            if let (Some(&i), Some(d)) = (idx.get(&id), s2d(&jour)) {
                if genre == "jour" {
                    list[i].jours.push(d)
                } else {
                    list[i].repetitions.push(d)
                }
            }
        }
        let mut lg = self
            .conn
            .prepare("SELECT devis_id,id,libelle_fr,libelle_de,quantite,prix_unitaire FROM devis_lignes ORDER BY id")
            .map_err(e)?;
        let lrows = lg
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    Ligne { id: r.get(1)?, fr: r.get(2)?, de: r.get(3)?, quantite: r.get(4)?, prix_unitaire: r.get(5)? },
                ))
            })
            .map_err(e)?;
        for row in lrows {
            let (id, l) = row.map_err(e)?;
            if let Some(&i) = idx.get(&id) {
                list[i].lignes.push(l);
            }
        }
        Ok(list)
    }
    pub fn numero_exists(&self, numero: &str, except_id: i64) -> bool {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM devis WHERE numero=?1 AND id<>?2",
                params![numero, except_id],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            > 0
    }
    pub fn save_devis(&mut self, d: &Devis) -> Res<i64> {
        self.ecrire()?;
        if d.client_id == 0 {
            return Err("Choisissez un client.".into());
        }
        if self.numero_exists(&d.numero, d.id) {
            return Err(format!("Le numéro {} existe déjà : augmentez la version.", d.numero));
        }
        let tx = self.conn.transaction().map_err(e)?;
        let sig = d.date_signature.map(d2s);
        let id = if d.id == 0 {
            tx.execute(
                "INSERT INTO devis(numero,version,client_id,date_devis,motif_code,studio_code,foyer_code,reunion_code,surtaxe,
                   remise,tapis,technicien,plage,statut,date_signature,total,notes)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
                params![d.numero, d.version, d.client_id, d2s(d.date_devis), d.motif_code, d.studio, d.foyer, d.reunion,
                        d.surtaxe, d.remise, d.tapis as i64, d.technicien, d.plage as i64, d.statut, sig, d.total, d.notes],
            )
            .map_err(e)?;
            tx.last_insert_rowid()
        } else {
            // report : un devis accepté ou déjà facturé change de dates → on garde les dates d'origine (une fois)
            let anciennes: Vec<String> = {
                let mut st = tx.prepare("SELECT jour FROM devis_dates WHERE devis_id=?1 AND genre='jour' ORDER BY jour").map_err(e)?;
                let v = st.query_map(params![d.id], |r| r.get::<_, String>(0)).map_err(e)?.collect::<Result<Vec<_>, _>>().map_err(e)?;
                v
            };
            let nouvelles: Vec<String> = d.jours.iter().map(|j| d2s(*j)).collect();
            if !anciennes.is_empty() && anciennes != nouvelles {
                let engage: i64 = tx
                    .query_row(
                        "SELECT (SELECT COUNT(*) FROM devis WHERE id=?1 AND statut='accepte') + (SELECT COUNT(*) FROM factures WHERE devis_id=?1 AND statut<>'annulee')",
                        params![d.id],
                        |r| r.get(0),
                    )
                    .map_err(e)?;
                if engage > 0 {
                    let texte = anciennes
                        .iter()
                        .filter_map(|j| NaiveDate::parse_from_str(j, "%Y-%m-%d").ok())
                        .map(crate::pricing::date_fr)
                        .collect::<Vec<_>>()
                        .join(", ");
                    tx.execute("UPDATE devis SET dates_initiales=?1 WHERE id=?2 AND dates_initiales=''", params![texte, d.id]).map_err(e)?;
                }
            }
            tx.execute(
                "UPDATE devis SET numero=?1,version=?2,client_id=?3,date_devis=?4,motif_code=?5,studio_code=?6,foyer_code=?7,
                   reunion_code=?8,surtaxe=?9,remise=?10,tapis=?11,technicien=?12,plage=?13,statut=?14,date_signature=?15,
                   total=?16,notes=?17 WHERE id=?18",
                params![d.numero, d.version, d.client_id, d2s(d.date_devis), d.motif_code, d.studio, d.foyer, d.reunion,
                        d.surtaxe, d.remise, d.tapis as i64, d.technicien, d.plage as i64, d.statut, sig, d.total, d.notes, d.id],
            )
            .map_err(e)?;
            d.id
        };
        tx.execute("DELETE FROM devis_dates WHERE devis_id=?1", params![id]).map_err(e)?;
        tx.execute("DELETE FROM devis_lignes WHERE devis_id=?1", params![id]).map_err(e)?;
        for j in &d.jours {
            tx.execute("INSERT INTO devis_dates(devis_id,genre,jour) VALUES (?1,'jour',?2)", params![id, d2s(*j)])
                .map_err(e)?;
        }
        for j in &d.repetitions {
            tx.execute("INSERT INTO devis_dates(devis_id,genre,jour) VALUES (?1,'repetition',?2)", params![id, d2s(*j)])
                .map_err(e)?;
        }
        for l in &d.lignes {
            tx.execute(
                "INSERT INTO devis_lignes(devis_id,libelle_fr,libelle_de,quantite,prix_unitaire) VALUES (?1,?2,?3,?4,?5)",
                params![id, l.fr, l.de, l.quantite, l.prix_unitaire],
            )
            .map_err(e)?;
        }
        tx.commit().map_err(e)?;
        Ok(id)
    }
    /// Change seulement le statut d'un devis (depuis la liste). « Accepté » date la signature du jour
    /// si elle manque ; les autres statuts l'effacent, comme dans la fiche du devis.
    pub fn set_devis_statut(&self, id: i64, statut: &str, aujourdhui: NaiveDate) -> Res<()> {
        self.ecrire()?;
        if !["brouillon", "envoye", "accepte", "refuse", "annule"].contains(&statut) {
            return Err(format!("Statut inconnu : {statut}"));
        }
        let n = if statut == "accepte" {
            self.conn
                .execute(
                    "UPDATE devis SET statut='accepte', date_signature=COALESCE(date_signature, ?1) WHERE id=?2",
                    params![d2s(aujourdhui), id],
                )
                .map_err(e)?
        } else {
            self.conn
                .execute("UPDATE devis SET statut=?1, date_signature=NULL WHERE id=?2", params![statut, id])
                .map_err(e)?
        };
        if n == 0 {
            return Err("Ce devis n'existe plus.".into());
        }
        Ok(())
    }

    /// Ce qui est rattaché à un devis : (factures actives, dont payées, contrats, documents d'archive).
    pub fn liens_devis(&self, id: i64) -> (i64, i64, i64, i64) {
        let n = |sql: &str| self.conn.query_row(sql, params![id], |r| r.get::<_, i64>(0)).unwrap_or(0);
        (
            n("SELECT COUNT(*) FROM factures WHERE devis_id=?1 AND statut<>'annulee'"),
            n("SELECT COUNT(*) FROM factures WHERE devis_id=?1 AND statut='payee'"),
            n("SELECT COUNT(*) FROM contrats WHERE devis_id=?1"),
            n("SELECT COUNT(*) FROM documents WHERE devis_id=?1"),
        )
    }

    /// Supprime un devis avec ses dates, lignes, contrats et (si `avec_factures`) ses factures.
    /// Les documents d'archive sont seulement détachés ; aucun fichier Word/PDF n'est effacé du disque.
    pub fn delete_devis(&mut self, id: i64, avec_factures: bool) -> Res<()> {
        self.ecrire()?;
        let (factures, _, _, _) = self.liens_devis(id);
        if factures > 0 && !avec_factures {
            return Err(format!("Ce devis a {factures} facture(s) : confirmez la suppression des factures avec le devis."));
        }
        let tx = self.conn.transaction().map_err(e)?;
        tx.execute("UPDATE documents SET devis_id=NULL WHERE devis_id=?1", params![id]).map_err(e)?;
        tx.execute("DELETE FROM contrats WHERE devis_id=?1", params![id]).map_err(e)?;
        tx.execute("DELETE FROM factures WHERE devis_id=?1", params![id]).map_err(e)?;
        tx.execute("DELETE FROM devis_dates WHERE devis_id=?1", params![id]).map_err(e)?;
        tx.execute("DELETE FROM devis_lignes WHERE devis_id=?1", params![id]).map_err(e)?;
        let n = tx.execute("DELETE FROM devis WHERE id=?1", params![id]).map_err(e)?;
        if n == 0 {
            return Err("Ce devis n'existe plus.".into());
        }
        tx.commit().map_err(e)?;
        Ok(())
    }

    // ------------------------------------------------------------ factures
    pub fn factures(&self) -> Res<Vec<Facture>> {
        let mut st = self
            .conn
            .prepare(
                "SELECT id,numero,devis_id,genre,date_facture,echeance,montant,statut,date_paiement,notes,docx,pdf,titre
                 FROM factures ORDER BY date_facture DESC, numero DESC, id DESC",
            )
            .map_err(e)?;
        let rows = st
            .query_map([], |r| {
                Ok(Facture {
                    id: r.get(0)?,
                    numero: r.get(1)?,
                    devis_id: r.get(2)?,
                    genre: r.get(3)?,
                    date_facture: s2d_or(r.get(4)?),
                    echeance: s2d_or(r.get(5)?),
                    montant: r.get(6)?,
                    statut: r.get(7)?,
                    date_paiement: r.get::<_, Option<String>>(8)?.and_then(|s| s2d(&s)),
                    notes: r.get(9)?,
                    docx: r.get(10)?,
                    pdf: r.get(11)?,
                    titre: r.get(12)?,
                })
            })
            .map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }
    /// Numéro de facture tiré du numéro du devis : acompte « -A », solde « -S », facture totale « -T ».
    /// Une deuxième facture active du même type pour ce devis prend « -2 », « -3 »…
    pub fn numero_facture_devis(&self, devis: &str, genre: &str) -> String {
        let base = match genre {
            "acompte" => format!("{devis}-A"),
            "solde" => format!("{devis}-S"),
            _ => format!("{devis}-T"),
        };
        let devis = base.as_str();
        let existe = |n: &str| {
            self.conn
                .query_row("SELECT COUNT(*) FROM factures WHERE numero=?1 AND genre=?2 AND statut<>'annulee'", params![n, genre], |r| r.get::<_, i64>(0))
                .unwrap_or(0)
                > 0
        };
        if !existe(devis) {
            return devis.to_string();
        }
        (2..).map(|i| format!("{devis}-{i}")).find(|n| !existe(n)).unwrap_or_else(|| devis.to_string())
    }
    /// Devis reportés : id → dates prévues à l'origine.
    pub fn reports(&self) -> Res<std::collections::BTreeMap<i64, String>> {
        let mut st = self.conn.prepare("SELECT id, dates_initiales FROM devis WHERE dates_initiales <> ''").map_err(e)?;
        let v = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))).map_err(e)?.collect::<Result<_, _>>().map_err(e)?;
        Ok(v)
    }
    /// Dates prévues avant un report (vide si la location n'a pas été reportée).
    pub fn dates_initiales(&self, devis_id: i64) -> String {
        self.conn.query_row("SELECT dates_initiales FROM devis WHERE id=?1", params![devis_id], |r| r.get(0)).unwrap_or_default()
    }
    /// Référence interne (n° de titre TIT…) : indication, non imprimée.
    pub fn set_facture_titre(&self, id: i64, titre: &str) -> Res<()> {
        self.ecrire()?;
        self.conn.execute("UPDATE factures SET titre=?1 WHERE id=?2", params![titre.trim(), id]).map_err(e)?;
        Ok(())
    }
    pub fn insert_facture(&self, f: &Facture) -> Res<i64> {
        self.ecrire()?;
        self.conn
            .execute(
                "INSERT INTO factures(numero,devis_id,genre,date_facture,echeance,montant,statut,date_paiement,notes,docx,pdf)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                params![f.numero, f.devis_id, f.genre, d2s(f.date_facture), d2s(f.echeance), f.montant, f.statut,
                        f.date_paiement.map(d2s), f.notes, f.docx, f.pdf],
            )
            .map_err(e)?;
        Ok(self.conn.last_insert_rowid())
    }
    pub fn set_facture_fichiers(&self, id: i64, docx: Option<&str>, pdf: Option<&str>) -> Res<()> {
        self.conn
            .execute(
                "UPDATE factures SET docx=COALESCE(?1,docx), pdf=COALESCE(?2,pdf) WHERE id=?3",
                params![docx, pdf, id],
            )
            .map_err(e)?;
        Ok(())
    }
    pub fn set_facture_statut(&self, id: i64, statut: &str, paiement: Option<NaiveDate>) -> Res<()> {
        self.ecrire()?;
        self.conn
            .execute(
                "UPDATE factures SET statut=?1, date_paiement=?2 WHERE id=?3",
                params![statut, paiement.map(d2s), id],
            )
            .map_err(e)?;
        Ok(())
    }

    // ------------------------------------------------------------ contrats
    pub fn contrats(&self) -> Res<Vec<Contrat>> {
        let mut st = self
            .conn
            .prepare("SELECT id,devis_id,modele,fichier,date_creation,statut,pdf,signe FROM contrats ORDER BY id DESC")
            .map_err(e)?;
        let rows = st
            .query_map([], |r| {
                Ok(Contrat {
                    id: r.get(0)?,
                    devis_id: r.get(1)?,
                    modele: r.get(2)?,
                    fichier: r.get(3)?,
                    date_creation: s2d_or(r.get(4)?),
                    statut: r.get(5)?,
                    pdf: r.get(6)?,
                    signe: r.get(7)?,
                })
            })
            .map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }
    pub fn insert_contrat(&self, c: &Contrat) -> Res<i64> {
        self.ecrire()?;
        self.conn
            .execute(
                "INSERT INTO contrats(devis_id,modele,fichier,date_creation,statut,pdf) VALUES (?1,?2,?3,?4,?5,?6)",
                params![c.devis_id, c.modele, c.fichier, d2s(c.date_creation), c.statut, c.pdf],
            )
            .map_err(e)?;
        Ok(self.conn.last_insert_rowid())
    }
    pub fn set_contrat_pdf(&self, id: i64, pdf: &str) -> Res<()> {
        self.conn
            .execute("UPDATE contrats SET pdf=?1 WHERE id=?2", params![pdf, id])
            .map_err(e)?;
        Ok(())
    }
    pub fn set_contrat_signe(&self, id: i64, chemin: &str) -> Res<()> {
        self.ecrire()?;
        self.conn.execute("UPDATE contrats SET signe=?1, statut='signe' WHERE id=?2", params![chemin, id]).map_err(e)?;
        Ok(())
    }
    pub fn set_contrat_statut(&self, id: i64, statut: &str) -> Res<()> {
        self.ecrire()?;
        self.conn
            .execute("UPDATE contrats SET statut=?1 WHERE id=?2", params![statut, id])
            .map_err(e)?;
        Ok(())
    }
    pub fn delete_contrat(&self, id: i64) -> Res<()> {
        self.ecrire()?;
        self.conn.execute("DELETE FROM contrats WHERE id=?1", params![id]).map_err(e)?;
        Ok(())
    }

    // ------------------------------------------------------------ documents d'archive
    pub fn documents(&self) -> Res<Vec<Document>> {
        let mut st = self
            .conn
            .prepare("SELECT id,devis_id,numero,genre,fichier,jour FROM documents ORDER BY jour DESC, id DESC")
            .map_err(e)?;
        let rows = st
            .query_map([], |r| {
                Ok(Document {
                    id: r.get(0)?,
                    devis_id: r.get(1)?,
                    numero: r.get(2)?,
                    genre: r.get(3)?,
                    fichier: r.get(4)?,
                    jour: r.get::<_, Option<String>>(5)?.and_then(|s| s2d(&s)),
                })
            })
            .map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }
    /// Ajoute un document (ignoré s'il est déjà connu). Renvoie vrai s'il est nouveau.
    pub fn insert_document(&self, d: &Document) -> Res<bool> {
        let n = self
            .conn
            .execute(
                "INSERT OR IGNORE INTO documents(devis_id,numero,genre,fichier,jour) VALUES (?1,?2,?3,?4,?5)",
                params![d.devis_id, d.numero, d.genre, d.fichier, d.jour.map(d2s)],
            )
            .map_err(e)?;
        Ok(n > 0)
    }
    pub fn devis_id_par_numero(&self, numero: &str) -> Option<i64> {
        self.conn
            .query_row("SELECT id FROM devis WHERE numero=?1", params![numero], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }

    // ------------------------------------------------------------ charges
    pub fn charges(&self) -> Res<Vec<Charge>> {
        let mut st = self
            .conn
            .prepare("SELECT id,jour,intitule,montant,label FROM charges ORDER BY jour DESC, id DESC")
            .map_err(e)?;
        let rows = st
            .query_map([], |r| {
                Ok(Charge { id: r.get(0)?, jour: s2d_or(r.get(1)?), intitule: r.get(2)?, montant: r.get(3)?, label: r.get(4)? })
            })
            .map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }
    pub fn insert_charge(&self, c: &Charge) -> Res<()> {
        self.ecrire()?;
        self.conn
            .execute(
                "INSERT INTO charges(jour,intitule,montant,label) VALUES (?1,?2,?3,?4)",
                params![d2s(c.jour), c.intitule.trim(), c.montant, c.label],
            )
            .map_err(e)?;
        Ok(())
    }
    pub fn delete_charge(&self, id: i64) -> Res<()> {
        self.ecrire()?;
        self.conn.execute("DELETE FROM charges WHERE id=?1", params![id]).map_err(e)?;
        Ok(())
    }
    pub fn charge_labels(&self) -> Res<Vec<String>> {
        let mut st = self.conn.prepare("SELECT nom FROM charge_labels ORDER BY nom").map_err(e)?;
        let rows = st.query_map([], |r| r.get(0)).map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }
    pub fn add_charge_label(&self, nom: &str) -> Res<()> {
        self.ecrire()?;
        if nom.trim().is_empty() {
            return Ok(());
        }
        self.conn
            .execute("INSERT OR IGNORE INTO charge_labels(nom) VALUES (?1)", params![nom.trim()])
            .map_err(e)?;
        Ok(())
    }

    // ------------------------------------------------------------ prévisions
    pub fn previsions(&self) -> Res<Vec<Prevision>> {
        let mut st = self
            .conn
            .prepare("SELECT id,annee,libelle,montant FROM previsions ORDER BY annee,id")
            .map_err(e)?;
        let rows = st
            .query_map([], |r| Ok(Prevision { id: r.get(0)?, annee: r.get(1)?, libelle: r.get(2)?, montant: r.get(3)? }))
            .map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }
    pub fn insert_prevision(&self, p: &Prevision) -> Res<()> {
        self.ecrire()?;
        self.conn
            .execute(
                "INSERT INTO previsions(annee,libelle,montant) VALUES (?1,?2,?3)",
                params![p.annee, p.libelle, p.montant],
            )
            .map_err(e)?;
        Ok(())
    }
    pub fn delete_prevision(&self, id: i64) -> Res<()> {
        self.ecrire()?;
        self.conn.execute("DELETE FROM previsions WHERE id=?1", params![id]).map_err(e)?;
        Ok(())
    }

    /// Copie de sauvegarde cohérente de la base (VACUUM INTO).
    pub fn backup_to(&self, dest: &Path) -> Res<()> {
        self.admin()?;
        if dest.exists() {
            std::fs::remove_file(dest).map_err(e)?;
        }
        self.conn
            .execute("VACUUM INTO ?1", params![dest.to_string_lossy().to_string()])
            .map_err(e)?;
        Ok(())
    }
}

#[cfg(test)]
mod suppression_devis {
    use super::*;

    fn devis(db: &mut Db, n: &str) -> i64 {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let mut d = Devis::nouveau(today);
        d.client_id = 10;
        d.numero = n.into();
        d.motif_code = Some(101);
        d.repetitions = vec![today];
        d.lignes.push(Ligne { id: 0, fr: "Chambre".into(), de: String::new(), quantite: 1.0, prix_unitaire: 70.0 });
        db.save_devis(&d).unwrap()
    }

    #[test]
    fn statut_depuis_la_liste() {
        let mut db = Db::memory().unwrap();
        db.save_client(&Client { id: 10, nom: "X".into(), ..Default::default() }).unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let id = devis(&mut db, "SMJB-1-9-10");
        db.set_devis_statut(id, "accepte", today).unwrap();
        let d = db.devis_list().unwrap().into_iter().find(|d| d.id == id).unwrap();
        assert_eq!(d.statut, "accepte");
        assert_eq!(d.date_signature, Some(today));
        // la date de signature existante est gardée
        db.set_devis_statut(id, "accepte", today + chrono::Duration::days(3)).unwrap();
        assert_eq!(db.devis_list().unwrap()[0].date_signature, Some(today));
        db.set_devis_statut(id, "refuse", today).unwrap();
        let d = &db.devis_list().unwrap()[0];
        assert_eq!(d.statut, "refuse");
        assert_eq!(d.date_signature, None);
        assert_eq!(d.jours.len(), 1, "le reste du devis n'est pas touché");
        assert!(db.set_devis_statut(id, "inconnu", today).is_err());
    }

    #[test]
    fn contrat_signe_enregistre() {
        let mut db = Db::memory().unwrap();
        db.save_client(&Client { id: 10, nom: "X".into(), ..Default::default() }).unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let d = devis(&mut db, "SMJB-1-1-10");
        let id = db.insert_contrat(&Contrat { id: 0, devis_id: d, modele: "m".into(), fichier: "/c.pdf".into(), date_creation: today, statut: "genere".into(), pdf: None, signe: None }).unwrap();
        db.set_contrat_signe(id, "/c-S.pdf").unwrap();
        let k = db.contrats().unwrap().into_iter().find(|k| k.id == id).unwrap();
        assert_eq!(k.signe.as_deref(), Some("/c-S.pdf"));
        assert_eq!(k.statut, "signe");
    }

    #[test]
    fn supprime_avec_documents_contrats_et_factures() {
        let mut db = Db::memory().unwrap();
        db.save_client(&Client { id: 10, nom: "X".into(), ..Default::default() }).unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();

        // devis simple
        let id = devis(&mut db, "SMJB-1-1-10");
        db.delete_devis(id, false).unwrap();

        // devis relié à un document d'archive (cause du bug : contrainte de clé étrangère)
        let id2 = devis(&mut db, "SMJB-1-2-10");
        db.insert_document(&Document { id: 0, devis_id: Some(id2), numero: "SMJB-1-2-10".into(), genre: "facture".into(), fichier: "/x.docx".into(), jour: None }).unwrap();
        db.insert_contrat(&Contrat { id: 0, devis_id: id2, modele: "m".into(), fichier: "/c.docx".into(), date_creation: today, statut: "genere".into(), pdf: None, signe: None }).unwrap();
        db.delete_devis(id2, false).unwrap();
        assert_eq!(db.documents().unwrap().len(), 1, "le document d'archive est conservé, seulement détaché");
        assert!(db.documents().unwrap()[0].devis_id.is_none());
        assert!(db.contrats().unwrap().is_empty());

        // devis avec facture : refus sans confirmation, suppression avec
        let id3 = devis(&mut db, "SMJB-1-3-10");
        db.insert_facture(&Facture { id: 0, numero: "2026000001".into(), devis_id: id3, genre: "acompte".into(), date_facture: today, echeance: today, montant: 10.0, statut: "payee".into(), date_paiement: Some(today), notes: String::new(), docx: None, pdf: None, titre: String::new() }).unwrap();
        assert_eq!(db.liens_devis(id3), (1, 1, 0, 0));
        assert!(db.delete_devis(id3, false).is_err());
        db.delete_devis(id3, true).unwrap();
        assert!(db.devis_list().unwrap().is_empty());
        assert!(db.factures().unwrap().is_empty());
    }
}

#[cfg(test)]
mod tests_migration_factures {
    #[test]
    fn ancienne_base_numero_unique() {
        let db = super::Db::memory().unwrap();
        db.conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             DROP TABLE factures;
             CREATE TABLE factures (id INTEGER PRIMARY KEY, numero TEXT NOT NULL UNIQUE, devis_id INTEGER NOT NULL REFERENCES devis(id),
               genre TEXT NOT NULL, date_facture TEXT NOT NULL, echeance TEXT NOT NULL, montant REAL NOT NULL,
               statut TEXT NOT NULL DEFAULT 'emise', date_paiement TEXT, notes TEXT NOT NULL DEFAULT '', docx TEXT, pdf TEXT);
             INSERT INTO factures(numero,devis_id,genre,date_facture,echeance,montant) VALUES ('2026000012', 1, 'acompte', '2026-01-01', '2026-02-01', 100);
             PRAGMA foreign_keys = ON;",
        ).unwrap();
        super::migre_factures(&db.conn).unwrap();
        let sql: String = db.conn.query_row("SELECT sql FROM sqlite_master WHERE name='factures'", [], |r| r.get(0)).unwrap();
        assert!(!sql.contains("UNIQUE") && sql.contains("titre"));
        let n: i64 = db.conn.query_row("SELECT COUNT(*) FROM factures WHERE numero='2026000012' AND titre=''", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        // même numéro : acompte et solde possibles, deux acomptes actifs non
        db.conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
        let ins = |g: &str| db.conn.execute("INSERT INTO factures(numero,devis_id,genre,date_facture,echeance,montant) VALUES ('X', 1, ?1, '2026-01-01', '2026-02-01', 1)", [g]);
        assert!(ins("acompte").is_ok() && ins("solde").is_ok() && ins("acompte").is_err());
        // la migration ne se refait pas
        super::migre_factures(&db.conn).unwrap();
    }

    #[test]
    fn titre_repris_de_la_colonne_paye() {
        let db = super::Db::memory().unwrap();
        db.conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO devis(id,numero,version,client_id,date_devis,statut,total) VALUES (77,'SMJB-1-45000-3',1,3,'2023-03-15','accepte',500);
             INSERT INTO factures(numero,devis_id,genre,date_facture,echeance,montant,statut,notes) VALUES ('2023000042',77,'totale','2023-04-01','2023-04-01',500,'payee','Importée du classeur (colonne Payé)');",
        ).unwrap();
        super::migre_factures(&db.conn).unwrap();
        let (n, t): (String, String) = db.conn.query_row("SELECT numero, titre FROM factures WHERE devis_id=77", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((n.as_str(), t.as_str()), ("SMJB-1-45000-3-T", "2023000042"));
        super::migre_factures(&db.conn).unwrap();
        let t2: String = db.conn.query_row("SELECT titre FROM factures WHERE devis_id=77", [], |r| r.get(0)).unwrap();
        assert_eq!(t2, "2023000042");
    }
}

#[cfg(test)]
mod tests_numero_facture {
    #[test]
    fn numero_tire_du_devis() {
        let db = super::Db::memory().unwrap();
        assert_eq!(db.numero_facture_devis("SMJB-1-46356-12", "acompte"), "SMJB-1-46356-12-A");
        assert_eq!(db.numero_facture_devis("SMJB-1-46356-12", "solde"), "SMJB-1-46356-12-S");
        assert_eq!(db.numero_facture_devis("SMJB-1-46356-12", "totale"), "SMJB-1-46356-12-T");
    }
}

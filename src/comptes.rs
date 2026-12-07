//! Comptes utilisateurs, mots de passe et autorisations.
//!
//! * Mots de passe : jamais stockés en clair, hachés avec Argon2id (sel aléatoire propre à chaque compte).
//! * Rôles : Administrateur (tout), Gestion (clients, devis, factures, contrats, charges),
//!   Consultation (lecture seule).
//! * Les droits sont vérifiés dans la base elle-même (chaque écriture), pas seulement dans l'affichage.
//! * Après 5 essais manqués en 15 minutes, le compte est bloqué 15 minutes.

use crate::db::{Db, Res};
use argon2::password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use rusqlite::{params, Connection, OptionalExtension};

pub const ESSAIS_MAX: i64 = 5;
pub const BLOCAGE_MINUTES: i64 = 15;
pub const MDP_MIN: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Admin,
    Gestion,
    Lecture,
}

impl Role {
    pub fn code(self) -> &'static str {
        match self {
            Role::Admin => "admin",
            Role::Gestion => "gestion",
            Role::Lecture => "lecture",
        }
    }
    pub fn depuis(s: &str) -> Role {
        match s {
            "admin" => Role::Admin,
            "gestion" => Role::Gestion,
            _ => Role::Lecture,
        }
    }
    pub fn libelle(self) -> &'static str {
        match self {
            Role::Admin => "Administrateur",
            Role::Gestion => "Gestion",
            Role::Lecture => "Consultation",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Role::Admin => "tout, y compris tarifs, paramètres, import, sauvegarde et comptes",
            Role::Gestion => "clients, devis, factures, contrats, création en lot, charges",
            Role::Lecture => "consultation seulement, aucune modification",
        }
    }
    pub const TOUS: [Role; 3] = [Role::Admin, Role::Gestion, Role::Lecture];
}

#[derive(Clone, Debug)]
pub struct Utilisateur {
    pub id: i64,
    pub login: String,
    pub nom: String,
    pub role: Role,
    pub actif: bool,
    pub dernier_acces: Option<String>,
}

pub fn schema(conn: &Connection) -> Res<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS utilisateurs (
            id            INTEGER PRIMARY KEY,
            login         TEXT NOT NULL UNIQUE COLLATE NOCASE,
            nom           TEXT NOT NULL DEFAULT '',
            hash          TEXT NOT NULL,
            role          TEXT NOT NULL CHECK (role IN ('admin','gestion','lecture')),
            actif         INTEGER NOT NULL DEFAULT 1,
            cree_le       TEXT NOT NULL DEFAULT (datetime('now')),
            dernier_acces TEXT
        );
        CREATE TABLE IF NOT EXISTS connexions (
            id     INTEGER PRIMARY KEY,
            login  TEXT NOT NULL COLLATE NOCASE,
            quand  TEXT NOT NULL DEFAULT (datetime('now')),
            succes INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_connexions_login ON connexions(login, quand);",
    )
    .map_err(|e| e.to_string())
}

pub fn hache(mdp: &str) -> Res<String> {
    let sel = SaltString::generate(&mut OsRng);
    Argon2::default().hash_password(mdp.as_bytes(), &sel).map(|h| h.to_string()).map_err(|e| e.to_string())
}

fn verifie_hash(mdp: &str, hash: &str) -> bool {
    PasswordHash::new(hash).map(|h| Argon2::default().verify_password(mdp.as_bytes(), &h).is_ok()).unwrap_or(false)
}

/// Règles minimales d'un mot de passe.
pub fn controle_mdp(mdp: &str) -> Res<()> {
    if mdp.chars().count() < MDP_MIN {
        return Err(format!("Le mot de passe doit faire au moins {MDP_MIN} caractères."));
    }
    let lettres = mdp.chars().any(|c| c.is_alphabetic());
    let autres = mdp.chars().any(|c| !c.is_alphabetic());
    if !(lettres && autres) {
        return Err("Le mot de passe doit mélanger lettres et chiffres (ou signes).".into());
    }
    Ok(())
}

fn controle_login(login: &str) -> Res<String> {
    let l = login.trim().to_lowercase();
    if l.len() < 3 || !l.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_') {
        return Err("Identifiant : au moins 3 caractères, lettres sans accent, chiffres, . - _".into());
    }
    Ok(l)
}

impl Db {
    // ------------------------------------------------------------ contrôles des droits
    /// Écriture refusée au rôle Consultation.
    pub fn ecrire(&self) -> Res<()> {
        if self.role == Some(Role::Lecture) {
            return Err("Votre compte est en consultation seule : modification impossible.".into());
        }
        Ok(())
    }
    /// Réservé aux administrateurs.
    pub fn admin(&self) -> Res<()> {
        match self.role {
            Some(r) if r != Role::Admin => Err("Réservé aux administrateurs.".into()),
            _ => Ok(()),
        }
    }
    /// Paramètres : les préférences d'affichage sont libres, les modèles Word demandent l'écriture,
    /// tout le reste (textes, règles, dossiers, import) est réservé aux administrateurs.
    pub fn droit_parametre(&self, cle: &str) -> Res<()> {
        match cle {
            "devis_tri" | "annees_ajoutees" => Ok(()),
            "modele_contrat" | "modele_facture" | "modele_facture_acompte" => self.ecrire(),
            _ => self.admin(),
        }
    }

    // ------------------------------------------------------------ comptes
    pub fn nb_utilisateurs(&self) -> i64 {
        self.conn.query_row("SELECT COUNT(*) FROM utilisateurs", [], |r| r.get(0)).unwrap_or(0)
    }

    pub fn utilisateurs(&self) -> Res<Vec<Utilisateur>> {
        let mut st = self
            .conn
            .prepare("SELECT id,login,nom,role,actif,dernier_acces FROM utilisateurs ORDER BY login")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([], |r| {
                Ok(Utilisateur {
                    id: r.get(0)?,
                    login: r.get(1)?,
                    nom: r.get(2)?,
                    role: Role::depuis(&r.get::<_, String>(3)?),
                    actif: r.get::<_, i64>(4)? != 0,
                    dernier_acces: r.get(5)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    /// Crée un compte. Le tout premier compte (création de l'administrateur) ne demande pas d'être connecté.
    pub fn cree_utilisateur(&self, login: &str, nom: &str, mdp: &str, role: Role) -> Res<i64> {
        let premier = self.nb_utilisateurs() == 0;
        if !premier {
            self.admin()?;
        }
        let login = controle_login(login)?;
        controle_mdp(mdp)?;
        let role = if premier { Role::Admin } else { role };
        let h = hache(mdp)?;
        self.conn
            .execute(
                "INSERT INTO utilisateurs(login,nom,hash,role) VALUES (?1,?2,?3,?4)",
                params![login, nom.trim(), h, role.code()],
            )
            .map_err(|e| {
                if e.to_string().contains("UNIQUE") {
                    format!("L'identifiant « {login} » existe déjà.")
                } else {
                    e.to_string()
                }
            })?;
        Ok(self.conn.last_insert_rowid())
    }

    fn echecs_recents(&self, login: &str) -> i64 {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM connexions WHERE login=?1 AND succes=0
                   AND quand > datetime('now', ?2)
                   AND quand > COALESCE((SELECT MAX(quand) FROM connexions WHERE login=?1 AND succes=1), '')",
                params![login, format!("-{BLOCAGE_MINUTES} minutes")],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }

    /// Vérifie identifiant et mot de passe. Le message d'échec ne dit pas lequel des deux est faux.
    pub fn connexion(&self, login: &str, mdp: &str) -> Res<Utilisateur> {
        let login = login.trim().to_lowercase();
        if login.is_empty() {
            return Err("Indiquez votre identifiant.".into());
        }
        if self.echecs_recents(&login) >= ESSAIS_MAX {
            return Err(format!("Trop d'essais manqués : compte bloqué {BLOCAGE_MINUTES} minutes."));
        }
        let ligne: Option<(i64, String, String, String, i64)> = self
            .conn
            .query_row(
                "SELECT id,hash,nom,role,actif FROM utilisateurs WHERE login=?1",
                params![login],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let ok = match &ligne {
            Some((_, h, _, _, actif)) => *actif != 0 && verifie_hash(mdp, h),
            None => {
                // même temps de calcul qu'un vrai compte, pour ne pas révéler les identifiants existants
                let _ = verifie_hash(mdp, "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$2WcU6QLhyoT0c4gJz1J4f0B0tXyBq5d0tz8m3rGqv8Y");
                false
            }
        };
        let _ = self.conn.execute("INSERT INTO connexions(login,succes) VALUES (?1,?2)", params![login, ok as i64]);
        let (id, _, nom, role, _) = match (ok, ligne) {
            (true, Some(l)) => l,
            _ => {
                let reste = ESSAIS_MAX - self.echecs_recents(&login);
                return Err(if reste > 0 {
                    format!("Identifiant ou mot de passe incorrect ({reste} essai(s) restant(s)).")
                } else {
                    format!("Trop d'essais manqués : compte bloqué {BLOCAGE_MINUTES} minutes.")
                });
            }
        };
        let _ = self.conn.execute("UPDATE utilisateurs SET dernier_acces=datetime('now') WHERE id=?1", params![id]);
        Ok(Utilisateur { id, login, nom, role: Role::depuis(&role), actif: true, dernier_acces: None })
    }

    /// Changer son propre mot de passe (l'ancien est demandé), ou celui d'un autre si administrateur.
    pub fn change_mdp(&self, id: i64, ancien: Option<&str>, nouveau: &str) -> Res<()> {
        controle_mdp(nouveau)?;
        match ancien {
            Some(a) => {
                let h: String = self
                    .conn
                    .query_row("SELECT hash FROM utilisateurs WHERE id=?1", params![id], |r| r.get(0))
                    .map_err(|e| e.to_string())?;
                if !verifie_hash(a, &h) {
                    return Err("Le mot de passe actuel est incorrect.".into());
                }
            }
            None => self.admin()?,
        }
        self.conn
            .execute("UPDATE utilisateurs SET hash=?1 WHERE id=?2", params![hache(nouveau)?, id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn admins_actifs_hors(&self, id: i64) -> i64 {
        self.conn
            .query_row("SELECT COUNT(*) FROM utilisateurs WHERE role='admin' AND actif=1 AND id<>?1", params![id], |r| r.get(0))
            .unwrap_or(0)
    }

    pub fn modifie_utilisateur(&self, id: i64, nom: &str, role: Role, actif: bool) -> Res<()> {
        self.admin()?;
        if (role != Role::Admin || !actif) && self.admins_actifs_hors(id) == 0 {
            return Err("Il doit rester au moins un administrateur actif.".into());
        }
        self.conn
            .execute(
                "UPDATE utilisateurs SET nom=?1, role=?2, actif=?3 WHERE id=?4",
                params![nom.trim(), role.code(), actif as i64, id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn supprime_utilisateur(&self, id: i64) -> Res<()> {
        self.admin()?;
        if self.admins_actifs_hors(id) == 0 {
            return Err("Il doit rester au moins un administrateur actif.".into());
        }
        self.conn.execute("DELETE FROM utilisateurs WHERE id=?1", params![id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Dernières connexions (pour l'administrateur) : (identifiant, date, réussie).
    pub fn journal_connexions(&self, n: i64) -> Vec<(String, String, bool)> {
        let Ok(mut st) = self.conn.prepare("SELECT login,quand,succes FROM connexions ORDER BY id DESC LIMIT ?1") else {
            return vec![];
        };
        st.query_map(params![n], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0)))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Client, Tarif};

    #[test]
    fn comptes_et_droits() {
        let mut db = Db::memory().unwrap();
        // premier compte = administrateur, même si un autre rôle est demandé
        let admin = db.cree_utilisateur("Directeur", "Le directeur", "secret2026", Role::Lecture).unwrap();
        assert_eq!(db.utilisateurs().unwrap()[0].role, Role::Admin);
        assert!(db.cree_utilisateur("x", "", "secret2026", Role::Gestion).is_err(), "identifiant trop court");
        assert!(db.cree_utilisateur("gestion1", "", "court", Role::Gestion).is_err(), "mot de passe trop court");
        assert!(db.cree_utilisateur("gestion1", "", "seulementdeslettres", Role::Gestion).is_err());
        let g = db.cree_utilisateur("gestion1", "Assistante", "Gestion#2026", Role::Gestion).unwrap();
        let l = db.cree_utilisateur("lecture1", "Comptable", "Lecture#2026", Role::Lecture).unwrap();
        assert!(db.cree_utilisateur("GESTION1", "", "Gestion#2026", Role::Gestion).is_err(), "identifiant unique sans casse");

        // le mot de passe n'est jamais stocké en clair
        let h: String = db.conn.query_row("SELECT hash FROM utilisateurs WHERE id=?1", [g], |r| r.get(0)).unwrap();
        assert!(h.starts_with("$argon2") && !h.contains("Gestion#2026"));

        // connexion
        assert_eq!(db.connexion("directeur", "secret2026").unwrap().role, Role::Admin);
        assert!(db.connexion("directeur", "mauvais").is_err());
        assert!(db.connexion("inconnu", "secret2026").is_err());

        // droits : consultation
        db.role = Some(db.connexion("lecture1", "Lecture#2026").unwrap().role);
        assert!(db.save_client(&Client { nom: "Y".into(), ..Default::default() }).is_err());
        assert!(db.set_param("tva", "x").is_err());
        assert!(db.set_param("devis_tri", "0:0:0:2026").is_ok(), "préférences d'affichage libres");
        assert!(db.clients().is_ok(), "la lecture reste possible");
        assert!(db.cree_utilisateur("pirate", "", "Pirate#2026", Role::Admin).is_err());

        // droits : gestion
        db.role = Some(Role::Gestion);
        assert!(db.save_client(&Client { nom: "Y".into(), ..Default::default() }).is_ok());
        assert!(db.save_tarif_grille(&Tarif { categorie: "studio".into(), code: 1.0, libelle: "x".into(), prix: 1.0 }, false).is_err());
        assert!(db.set_param("modele_contrat", "/x.docx").is_ok());
        assert!(db.set_param("iban", "x").is_err());

        // administrateur : le dernier admin ne peut pas être retiré
        db.role = Some(Role::Admin);
        assert!(db.modifie_utilisateur(admin, "Le directeur", Role::Gestion, true).is_err());
        assert!(db.supprime_utilisateur(admin).is_err());
        db.modifie_utilisateur(l, "Comptable", Role::Lecture, false).unwrap();
        assert!(db.connexion("lecture1", "Lecture#2026").is_err(), "compte désactivé");

        // changement de mot de passe : l'ancien est exigé
        assert!(db.change_mdp(g, Some("faux"), "Nouveau#2026").is_err());
        db.change_mdp(g, Some("Gestion#2026"), "Nouveau#2026").unwrap();
        assert!(db.connexion("gestion1", "Nouveau#2026").is_ok());
    }

    #[test]
    fn blocage_apres_essais_manques() {
        let db = Db::memory().unwrap();
        db.cree_utilisateur("admin", "", "Admin#2026", Role::Admin).unwrap();
        for _ in 0..ESSAIS_MAX {
            assert!(db.connexion("admin", "faux").is_err());
        }
        let e = db.connexion("admin", "Admin#2026").unwrap_err();
        assert!(e.contains("bloqué"), "{e}");
    }
}

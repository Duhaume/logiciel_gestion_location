//! Fichiers « ressources » joints aux mails : fiche technique (par langue), to-do list, plan de salle…
//! Une ressource porte un nom ; elle peut exister en plusieurs langues (fr, de, en) ou pour toutes (« »).
//! À l'envoi, la version dans la langue du client est choisie automatiquement.

use crate::db::Db;
use crate::mails::Piece;
use rusqlite::params;
use std::path::PathBuf;

type Res<T> = Result<T, String>;

#[derive(Clone, Debug)]
pub struct Ressource {
    pub id: i64,
    pub nom: String,
    /// « fr », « de », « en », ou vide pour toutes les langues
    pub langue: String,
    /// chemin du fichier sur le serveur (vide : emplacement prévu, pas encore de fichier)
    pub chemin: String,
    /// nom du fichier tel qu'il est envoyé
    pub nom_fichier: String,
    #[allow(dead_code)]
    pub ordre: i64,
}

impl Ressource {
    pub fn a_fichier(&self) -> bool {
        !self.chemin.is_empty() && std::path::Path::new(&self.chemin).is_file()
    }
}

pub fn schema(conn: &rusqlite::Connection) -> Res<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ressources_mail (
            id          INTEGER PRIMARY KEY,
            nom         TEXT NOT NULL,
            langue      TEXT NOT NULL DEFAULT '',
            chemin      TEXT NOT NULL DEFAULT '',
            nom_fichier TEXT NOT NULL DEFAULT '',
            ordre       INTEGER NOT NULL DEFAULT 0,
            UNIQUE (nom, langue)
        );",
    )
    .map_err(|e| e.to_string())?;
    // emplacements proposés au départ (une seule fois)
    let deja: i64 = conn.query_row("SELECT COUNT(*) FROM parametres WHERE cle='ressources_initialisees'", [], |r| r.get(0)).unwrap_or(0);
    if deja == 0 {
        for (i, (nom, langue)) in [("Fiche technique", "fr"), ("Fiche technique", "de"), ("Fiche technique", "en"), ("To-do list", ""), ("Sitzplan", "")].iter().enumerate() {
            conn.execute("INSERT OR IGNORE INTO ressources_mail(nom, langue, ordre) VALUES (?1, ?2, ?3)", params![nom, langue, i as i64 * 10]).map_err(|e| e.to_string())?;
        }
        conn.execute("INSERT OR REPLACE INTO parametres(cle, valeur) VALUES ('ressources_initialisees', '1')", []).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn liste(db: &Db) -> Res<Vec<Ressource>> {
    let mut st = db
        .conn
        .prepare("SELECT id, nom, langue, chemin, nom_fichier, ordre FROM ressources_mail ORDER BY ordre, nom, CASE langue WHEN '' THEN 0 WHEN 'fr' THEN 1 WHEN 'de' THEN 2 ELSE 3 END")
        .map_err(|e| e.to_string())?;
    let v = st
        .query_map([], |r| Ok(Ressource { id: r.get(0)?, nom: r.get(1)?, langue: r.get(2)?, chemin: r.get(3)?, nom_fichier: r.get(4)?, ordre: r.get(5)? }))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(v)
}

fn dossier() -> PathBuf {
    crate::metier::dossier_televersements("ressources")
}

/// Enregistre un fichier pour (nom, langue) : crée la ressource ou remplace son fichier.
pub fn enregistre(db: &Db, nom: &str, langue: &str, nom_fichier: &str, octets: &[u8]) -> Res<()> {
    db.admin()?;
    let nom = nom.trim();
    if nom.is_empty() {
        return Err("Donnez un nom à la ressource.".into());
    }
    if !["", "fr", "de", "en"].contains(&langue) {
        return Err("Langue inconnue.".into());
    }
    if octets.is_empty() {
        return Err("Choisissez un fichier.".into());
    }
    if octets.len() > crate::mails::JOINTS_MAX {
        return Err("Fichier trop lourd pour être envoyé par mail.".into());
    }
    let nom_fichier = nom_fichier.rsplit(['/', '\\']).next().unwrap_or(nom_fichier).trim();
    let nom_fichier = if nom_fichier.is_empty() { format!("{nom}.pdf") } else { nom_fichier.to_string() };
    let ancien: Option<(i64, String)> = db.conn.query_row("SELECT id, chemin FROM ressources_mail WHERE nom=?1 AND langue=?2", params![nom, langue], |r| Ok((r.get(0)?, r.get(1)?))).ok();
    let ordre: i64 = match &ancien {
        Some(_) => 0,
        None => db.conn.query_row("SELECT COALESCE(MAX(ordre), 0) + 10 FROM ressources_mail", [], |r| r.get(0)).unwrap_or(0),
    };
    let id = match &ancien {
        Some((id, _)) => *id,
        None => {
            db.conn.execute("INSERT INTO ressources_mail(nom, langue, ordre) VALUES (?1, ?2, ?3)", params![nom, langue, ordre]).map_err(|e| e.to_string())?;
            db.conn.last_insert_rowid()
        }
    };
    let d = dossier();
    std::fs::create_dir_all(&d).map_err(|e| format!("dossier des ressources : {e}"))?;
    let chemin = d.join(format!("{id}-{}", crate::metier::safe_name(&nom_fichier)));
    std::fs::write(&chemin, octets).map_err(|e| format!("fichier non enregistré : {e}"))?;
    if let Some((_, vieux)) = &ancien {
        if !vieux.is_empty() && PathBuf::from(vieux) != chemin {
            let _ = std::fs::remove_file(vieux);
        }
    }
    db.conn
        .execute("UPDATE ressources_mail SET chemin=?1, nom_fichier=?2 WHERE id=?3", params![chemin.to_string_lossy(), nom_fichier, id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Supprime une ressource (et son fichier).
pub fn supprime(db: &Db, id: i64) -> Res<()> {
    db.admin()?;
    let chemin: Option<String> = db.conn.query_row("SELECT chemin FROM ressources_mail WHERE id=?1", [id], |r| r.get(0)).ok();
    if let Some(c) = chemin.filter(|c| !c.is_empty()) {
        let _ = std::fs::remove_file(c);
    }
    db.conn.execute("DELETE FROM ressources_mail WHERE id=?1", [id]).map_err(|e| e.to_string())?;
    Ok(())
}

/// Noms des ressources qui ont au moins un fichier (dans l'ordre).
pub fn noms_disponibles(rs: &[Ressource]) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for r in rs.iter().filter(|r| r.a_fichier()) {
        if !v.contains(&r.nom) {
            v.push(r.nom.clone());
        }
    }
    v
}

/// Version d'une ressource pour une langue : la langue du client, sinon « toutes », sinon le français, sinon la première.
pub fn version<'a>(rs: &'a [Ressource], nom: &str, langue: &str) -> Option<&'a Ressource> {
    let v: Vec<&Ressource> = rs.iter().filter(|r| r.nom == nom && r.a_fichier()).collect();
    v.iter().find(|r| r.langue == langue).or_else(|| v.iter().find(|r| r.langue.is_empty())).or_else(|| v.iter().find(|r| r.langue == "fr")).or(v.first()).copied()
}

/// Langues disponibles d'une ressource, pour l'affichage (« FR · DE », « toutes langues »).
pub fn langues(rs: &[Ressource], nom: &str) -> String {
    let v: Vec<String> = rs.iter().filter(|r| r.nom == nom && r.a_fichier()).map(|r| if r.langue.is_empty() { "toutes langues".into() } else { r.langue.to_uppercase() }).collect();
    v.join(" · ")
}

/// Pièces jointes pour les ressources choisies, dans la langue donnée.
pub fn pieces(rs: &[Ressource], noms: &[String], langue: &str) -> Res<Vec<Piece>> {
    let mut v = vec![];
    for n in noms {
        let r = version(rs, n, langue).ok_or_else(|| format!("Ressource « {n} » : aucun fichier."))?;
        let octets = std::fs::read(&r.chemin).map_err(|e| format!("Ressource « {n} » illisible : {e}"))?;
        v.push(Piece { mime: crate::mails::type_mime(&r.nom_fichier), nom: r.nom_fichier.clone(), octets });
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(id: i64, nom: &str, langue: &str, fichier: bool) -> Ressource {
        Ressource { id, nom: nom.into(), langue: langue.into(), chemin: if fichier { file!().into() } else { String::new() }, nom_fichier: format!("{nom}-{langue}.pdf"), ordre: id }
    }

    #[test]
    fn version_selon_la_langue() {
        let rs = vec![r(1, "Fiche technique", "fr", true), r(2, "Fiche technique", "de", true), r(3, "Fiche technique", "en", false), r(4, "Sitzplan", "", true), r(5, "To-do list", "", false)];
        assert_eq!(version(&rs, "Fiche technique", "de").unwrap().id, 2);
        assert_eq!(version(&rs, "Fiche technique", "en").unwrap().id, 1, "pas d'anglais : français");
        assert_eq!(version(&rs, "Sitzplan", "fr").unwrap().id, 4);
        assert!(version(&rs, "To-do list", "fr").is_none());
        assert_eq!(noms_disponibles(&rs), vec!["Fiche technique", "Sitzplan"]);
        assert_eq!(langues(&rs, "Fiche technique"), "FR · DE");
    }
}

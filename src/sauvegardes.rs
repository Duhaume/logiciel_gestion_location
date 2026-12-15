//! Sauvegardes de la base sur le serveur (dossier « sauvegardes » à côté de la base) :
//! automatiques avant un import ou une restauration, et restauration d'une sauvegarde.

use crate::db::Db;
use std::path::{Path, PathBuf};

/// Nombre de sauvegardes automatiques gardées (les plus anciennes sont effacées).
const GARDEES: usize = 20;

pub fn dossier() -> PathBuf {
    crate::metier::dossier_televersements("sauvegardes")
}

pub struct Sauvegarde {
    pub nom: String,
    pub date: chrono::DateTime<chrono::Local>,
    pub taille: u64,
}

/// Sauvegardes présentes, la plus récente d'abord.
pub fn liste() -> Vec<Sauvegarde> {
    let mut v: Vec<Sauvegarde> = std::fs::read_dir(dossier())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let nom = e.file_name().to_string_lossy().to_string();
            let m = e.metadata().ok()?;
            (m.is_file() && nom.ends_with(".sqlite")).then(|| Sauvegarde { nom, date: m.modified().ok().map(Into::into).unwrap_or_else(chrono::Local::now), taille: m.len() })
        })
        .collect();
    v.sort_by(|a, b| b.date.cmp(&a.date).then(b.nom.cmp(&a.nom)));
    v
}

/// Chemin d'une sauvegarde du dossier, à partir de son seul nom (aucun chemin accepté).
pub fn chemin(nom: &str) -> Option<PathBuf> {
    let ok = !nom.is_empty() && nom.ends_with(".sqlite") && !nom.contains(['/', '\\']) && !nom.starts_with('.');
    ok.then(|| dossier().join(nom)).filter(|p| p.is_file())
}

/// Sauvegarde rapide (bouton « 💾 Sauvegarder ») : nouvelle copie « rapide-… », puis l'avant-dernière
/// sauvegarde rapide est effacée — il n'en reste qu'une, la plus récente. Les autres sauvegardes
/// (manuelles, avant import, avant restauration) ne sont pas touchées.
pub fn rapide(db: &Db) -> Result<PathBuf, String> {
    let p = automatique(db, "rapide")?;
    let nouveau = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    for s in liste().into_iter().filter(|s| s.nom.starts_with("rapide-") && s.nom != nouveau) {
        let _ = std::fs::remove_file(dossier().join(&s.nom));
    }
    Ok(p)
}

/// Copie de la base dans le dossier des sauvegardes, nommée « <motif>-AAAA-MM-JJ_HH-MM-SS.sqlite ».
pub fn automatique(db: &Db, motif: &str) -> Result<PathBuf, String> {
    let d = dossier();
    std::fs::create_dir_all(&d).map_err(|e| format!("dossier des sauvegardes : {e}"))?;
    let base = format!("{motif}-{}", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S"));
    let mut p = d.join(format!("{base}.sqlite"));
    let mut i = 2;
    while p.exists() {
        p = d.join(format!("{base}-{i}.sqlite"));
        i += 1;
    }
    db.backup_to(&p)?;
    // ménage : on garde les GARDEES plus récentes
    for s in liste().into_iter().skip(GARDEES) {
        let _ = std::fs::remove_file(d.join(&s.nom));
    }
    Ok(p)
}

/// Vérifie qu'un fichier est bien une base de ce logiciel, lisible et intacte.
pub fn verifie(p: &Path) -> Result<(), String> {
    use std::io::Read;
    let mut tete = [0u8; 16];
    std::fs::File::open(p).and_then(|mut f| f.read_exact(&mut tete)).map_err(|_| "Fichier illisible ou trop court.".to_string())?;
    if &tete != b"SQLite format 3\0" {
        return Err("Ce fichier n'est pas une sauvegarde (base SQLite attendue, fichier .sqlite).".into());
    }
    let c = rusqlite::Connection::open_with_flags(p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| e.to_string())?;
    let ok: String = c.query_row("PRAGMA quick_check", [], |r| r.get(0)).map_err(|e| format!("Sauvegarde abîmée : {e}"))?;
    if ok != "ok" {
        return Err(format!("Sauvegarde abîmée : {ok}"));
    }
    for t in ["clients", "devis", "factures", "parametres", "utilisateurs"] {
        let n: i64 = c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1", [t], |r| r.get(0)).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err(format!("Ce fichier n'est pas une sauvegarde de ce logiciel (table « {t} » absente)."));
        }
    }
    let admins: i64 = c.query_row("SELECT COUNT(*) FROM utilisateurs WHERE role='admin' AND actif=1", [], |r| r.get(0)).unwrap_or(1);
    if admins == 0 {
        return Err("Cette sauvegarde n'a aucun compte administrateur actif : elle n'est pas restaurée.".into());
    }
    Ok(())
}

/// Remplace la base par la sauvegarde `src` (après une sauvegarde automatique de la base actuelle).
/// Renvoie le nom de la sauvegarde « avant restauration ».
pub fn restaure(db: &mut Db, src: &Path, base: &Path) -> Result<String, String> {
    verifie(src)?;
    let avant = automatique(db, "avant-restauration")?;
    let role = db.role;
    // copie dans un fichier temporaire du même dossier, puis remplacement d'un coup
    let tmp = base.with_extension("restauration");
    std::fs::copy(src, &tmp).map_err(|e| format!("copie impossible : {e}"))?;
    // fermeture de la base actuelle avant de remplacer son fichier
    *db = Db::memory()?;
    let _ = std::fs::remove_file(base.with_extension("sqlite-journal"));
    let remplace = std::fs::rename(&tmp, base).map_err(|e| format!("remplacement impossible : {e}"));
    let rouvre = remplace.and_then(|_| Db::open(base));
    match rouvre {
        Ok(mut n) => {
            n.role = role;
            *db = n;
            Ok(avant.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())
        }
        Err(err) => {
            // retour à la base d'avant
            let _ = std::fs::copy(&avant, base);
            let _ = std::fs::remove_file(&tmp);
            let mut n = Db::open(base)?;
            n.role = role;
            *db = n;
            Err(format!("Restauration impossible ({err}) : la base d'avant est remise en place."))
        }
    }
}

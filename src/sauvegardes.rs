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
    remplace(db, src, base, &avant)?;
    Ok(avant.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())
}

/// Remplace le fichier de la base par `src` ; en cas d'échec, remet `secours`.
fn remplace(db: &mut Db, src: &Path, base: &Path, secours: &Path) -> Result<(), String> {
    let avant = secours;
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
            Ok(())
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

// ------------------------------------------------------------------ annulation (↶ Annuler)

/// Nombre d'actions qu'on peut défaire à la suite.
const ETAPES: usize = 30;

/// Copies prises juste avant chaque modification : « sauvegardes/annulation/<horodatage>.sqlite »
/// et, à côté, un « .txt » (qui, puis l'action).
pub fn dossier_annulation() -> PathBuf {
    dossier().join("annulation")
}

pub struct Etape {
    pub fichier: PathBuf,
    pub qui: String,
    pub action: String,
    pub quand: chrono::DateTime<chrono::Local>,
}

/// Copie de la base avant une action.
pub fn instantane(db: &Db, qui: &str, action: &str) -> Result<PathBuf, String> {
    let d = dossier_annulation();
    std::fs::create_dir_all(&d).map_err(|e| format!("dossier d'annulation : {e}"))?;
    let base = chrono::Local::now().format("%Y%m%d-%H%M%S-%f").to_string();
    let mut p = d.join(format!("{base}.sqlite"));
    let mut i = 2;
    while p.exists() {
        p = d.join(format!("{base}-{i}.sqlite"));
        i += 1;
    }
    db.backup_to(&p)?;
    let _ = std::fs::write(p.with_extension("txt"), format!("{qui}\n{action}"));
    Ok(p)
}

/// Actions qu'on peut défaire, la plus récente d'abord.
pub fn etapes() -> Vec<Etape> {
    let mut v: Vec<Etape> = std::fs::read_dir(dossier_annulation())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "sqlite") && p.is_file())
        .map(|p| {
            let txt = std::fs::read_to_string(p.with_extension("txt")).unwrap_or_default();
            let (qui, action) = txt.split_once('\n').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or_default();
            let quand = std::fs::metadata(&p).and_then(|m| m.modified()).map(Into::into).unwrap_or_else(|_| chrono::Local::now());
            Etape { fichier: p, qui, action, quand }
        })
        .collect();
    v.sort_by(|a, b| b.fichier.cmp(&a.fichier));
    v
}

pub fn oublie(p: &Path) {
    let _ = std::fs::remove_file(p);
    let _ = std::fs::remove_file(p.with_extension("txt"));
}

pub fn menage_etapes() {
    for e in etapes().into_iter().skip(ETAPES) {
        oublie(&e.fichier);
    }
}

/// Défait la dernière action : la base revient à la copie prise juste avant, qui est ensuite retirée.
pub fn annule_derniere(db: &mut Db, base: &Path) -> Result<Etape, String> {
    let e = etapes().into_iter().next().ok_or("Rien à annuler.")?;
    verifie(&e.fichier)?;
    // secours : l'état actuel, le temps du remplacement
    let secours = dossier_annulation().join("secours.tmp");
    db.backup_to(&secours)?;
    let r = remplace(db, &e.fichier, base, &secours);
    let _ = std::fs::remove_file(&secours);
    r?;
    oublie(&e.fichier);
    Ok(e)
}

//! Reprise de l'historique : parcourt un dossier (et ses sous-dossiers) de conventions, factures et devis
//! des années précédentes, reconnaît le numéro de devis (SMJB-…) et relie chaque fichier au devis importé.

use crate::db::{Db, Document};
use std::io::Read;
use std::path::Path;

#[derive(Default, Debug)]
pub struct Bilan {
    pub fichiers: usize,
    pub nouveaux: usize,
    pub relies: usize,
    pub conventions: usize,
    pub factures: usize,
    pub devis: usize,
    pub sans_numero: usize,
}

/// Premier numéro de devis « SMJB-v-ddddd-c » trouvé dans un texte.
pub fn trouve_numero(t: &str) -> Option<String> {
    let b = t.as_bytes();
    let mut i = 0;
    while let Some(p) = t[i..].find("SMJB") {
        let start = i + p;
        let mut j = start + 4;
        let mut parts: Vec<String> = vec![];
        // 3 groupes de chiffres séparés par « - » (ou espace / underscore dans un nom de fichier)
        while parts.len() < 3 && j < b.len() && (b[j] == b'-' || b[j] == b'_' || b[j] == b' ') {
            j += 1;
            let s = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j == s {
                break;
            }
            parts.push(t[s..j].to_string());
        }
        if parts.len() == 3 && parts[1].len() == 5 {
            return Some(format!("SMJB-{}-{}-{}", parts[0], parts[1], parts[2]));
        }
        i = start + 4;
    }
    None
}

fn texte_docx(path: &Path) -> String {
    let Ok(f) = std::fs::File::open(path) else { return String::new() };
    let Ok(mut z) = zip::ZipArchive::new(f) else { return String::new() };
    let Ok(mut e) = z.by_name("word/document.xml") else { return String::new() };
    let mut s = String::new();
    let _ = e.read_to_string(&mut s);
    let mut out = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    out
}

fn genre(nom: &str, texte: &str) -> &'static str {
    let n = crate::docx::norm(nom);
    if n.contains("convention") || n.contains("contrat") || n.contains("vereinbarung") {
        "convention"
    } else if n.contains("facture") || n.contains("rechnung") || n.contains("acompte") || n.contains("avis") {
        "facture"
    } else if n.contains("devis") || n.contains("angebot") {
        "devis"
    } else if texte.contains("CONVENTION DE MISE") {
        "convention"
    } else if texte.contains("AVIS DES SOMMES") || texte.contains("Facture") {
        "facture"
    } else if texte.contains("Devis / Angebot") {
        "devis"
    } else {
        "autre"
    }
}

fn parcours(dir: &Path, depth: u32, out: &mut Vec<std::path::PathBuf>) {
    if depth > 8 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name.starts_with("~$") {
            continue;
        }
        if p.is_dir() {
            parcours(&p, depth + 1, out);
        } else if let Some(ext) = p.extension().and_then(|x| x.to_str()) {
            if ["pdf", "docx", "doc", "odt"].contains(&ext.to_ascii_lowercase().as_str()) {
                out.push(p);
            }
        }
    }
}

/// `modeles` : fichiers à ignorer (les modèles Word vierges).
pub fn reprend(db: &Db, dossier: &Path, modeles: &[std::path::PathBuf]) -> Result<Bilan, String> {
    if !dossier.is_dir() {
        return Err(format!("Le dossier « {} » est introuvable.", dossier.display()));
    }
    let mut files = vec![];
    parcours(dossier, 0, &mut files);
    let mut b = Bilan { fichiers: files.len(), ..Default::default() };
    let modeles: Vec<std::path::PathBuf> = modeles.iter().filter_map(|m| m.canonicalize().ok()).collect();
    for f in files {
        if f.canonicalize().map(|c| modeles.contains(&c)).unwrap_or(false) {
            continue;
        }
        let nom = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let is_docx = nom.to_ascii_lowercase().ends_with(".docx");
        let texte = if is_docx { texte_docx(&f) } else { String::new() };
        let numero = trouve_numero(&nom).or_else(|| trouve_numero(&texte));
        let g = genre(&nom, &texte);
        // un modèle vierge n'est pas un document d'historique
        let nn = crate::docx::norm(&nom);
        if nn.contains("modele") || nn.contains("amodifier") || nn.contains("vierge") {
            continue;
        }
        let devis_id = numero.as_deref().and_then(|n| db.devis_id_par_numero(n));
        let jour = std::fs::metadata(&f)
            .and_then(|m| m.modified())
            .ok()
            .map(|t| chrono::DateTime::<chrono::Local>::from(t).date_naive());
        let doc = Document {
            id: 0,
            devis_id,
            numero: numero.clone().unwrap_or_default(),
            genre: g.into(),
            fichier: f.to_string_lossy().to_string(),
            jour,
        };
        if db.insert_document(&doc)? {
            b.nouveaux += 1;
            match g {
                "convention" => b.conventions += 1,
                "facture" => b.factures += 1,
                "devis" => b.devis += 1,
                _ => {}
            }
            if devis_id.is_some() {
                b.relies += 1;
            }
            if numero.is_none() {
                b.sans_numero += 1;
            }
        }
    }
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeros() {
        assert_eq!(trouve_numero("Convention SMJB-2-46169-13 - Verein.docx").as_deref(), Some("SMJB-2-46169-13"));
        assert_eq!(trouve_numero("Convention N°SMJB-2-46169-13").as_deref(), Some("SMJB-2-46169-13"));
        assert_eq!(trouve_numero("facture SMJB_1_45201_23.pdf").as_deref(), Some("SMJB-1-45201-23"));
        assert_eq!(trouve_numero("SALLE SMJB"), None);
    }
    #[test]
    fn dossier_docs_du_projet() {
        let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
        if !docs.is_dir() {
            return;
        }
        let db = Db::memory().unwrap();
        let modeles = vec![docs.join("Facture Accompte.doc")];
        let b = reprend(&db, &docs, &modeles).unwrap();
        println!("{b:?}");
        // le dossier docs ne contient que des modèles : rien à reprendre
        assert_eq!(b.fichiers, 3);
        assert_eq!(b.nouveaux, 0);
    }
}

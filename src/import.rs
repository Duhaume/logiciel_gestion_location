//! Import de l'ancien classeur « Logiciel 24-26.xlsm » vers la base propre.
//! Décode les chaînes « Code » et « Code Dates » des feuilles Suivi_Devis / 2023…2027.

use crate::db::{d2s, Db};
use crate::pricing::from_excel_serial;
use quick_xml::events::Event;
use quick_xml::Reader;
use rusqlite::params;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

type Sheet = HashMap<(u32, u32), String>; // (ligne, colonne) → valeur

fn read_entry(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<String> {
    let mut f = zip.by_name(name).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    Some(s)
}

fn shared_strings(xml: &str) -> Vec<String> {
    let mut r = Reader::from_str(xml);
    let mut out = vec![];
    let mut cur = String::new();
    let mut in_si = false;
    let mut in_t = false;
    let mut in_rph = false;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => match e.name().as_ref() {
                "si" => {
                    in_si = true;
                    cur.clear();
                }
                "t" => in_t = true,
                "rPh" => in_rph = true,
                _ => {}
            },
            Ok(Event::End(e)) => match e.name().as_ref() {
                "si" => {
                    in_si = false;
                    out.push(cur.clone());
                }
                "t" => in_t = false,
                "rPh" => in_rph = false,
                _ => {}
            },
            Ok(Event::Empty(e)) => {
                if e.name().as_ref() == "si" {
                    out.push(String::new());
                }
            }
            Ok(ev @ (Event::Text(_) | Event::GeneralRef(_))) => {
                if in_si && in_t && !in_rph {
                    cur.push_str(&crate::docx::texte_xml(&ev));
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

fn col_index(r: &str) -> (u32, u32) {
    let mut col = 0u32;
    let mut row = 0u32;
    for ch in r.chars() {
        if ch.is_ascii_alphabetic() {
            col = col * 26 + (ch.to_ascii_uppercase() as u32 - 'A' as u32 + 1);
        } else if let Some(d) = ch.to_digit(10) {
            row = row * 10 + d;
        }
    }
    (row, col)
}

fn parse_sheet(xml: &str, ss: &[String]) -> Sheet {
    let mut r = Reader::from_str(xml);
    let mut sheet = Sheet::new();
    let mut cell: Option<(u32, u32)> = None;
    let mut typ = String::new();
    let mut in_v = false;
    let mut in_is_t = false;
    let mut val = String::new();
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => match e.name().as_ref() {
                "c" => {
                    let mut rr = String::new();
                    typ.clear();
                    for a in e.attributes().flatten() {
                        match a.key.as_ref() {
                            "r" => rr = a.value.to_string(),
                            "t" => typ = a.value.to_string(),
                            _ => {}
                        }
                    }
                    cell = Some(col_index(&rr));
                    val.clear();
                }
                "v" => in_v = true,
                "t" => in_is_t = true,
                _ => {}
            },
            Ok(Event::End(e)) => match e.name().as_ref() {
                "c" => {
                    if let Some(k) = cell.take() {
                        let v = if typ == "s" {
                            val.trim().parse::<usize>().ok().and_then(|i| ss.get(i).cloned()).unwrap_or_default()
                        } else {
                            val.clone()
                        };
                        if !v.is_empty() {
                            sheet.insert(k, v);
                        }
                    }
                }
                "v" => in_v = false,
                "t" => in_is_t = false,
                _ => {}
            },
            Ok(ev @ (Event::Text(_) | Event::GeneralRef(_))) => {
                if cell.is_some() && (in_v || in_is_t) {
                    val.push_str(&crate::docx::texte_xml(&ev));
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    sheet
}

/// Nom de feuille → chemin XML (workbook.xml + relations).
fn sheet_paths(zip: &mut zip::ZipArchive<std::fs::File>) -> HashMap<String, String> {
    let wb = read_entry(zip, "xl/workbook.xml").unwrap_or_default();
    let rels = read_entry(zip, "xl/_rels/workbook.xml.rels").unwrap_or_default();
    let mut rid_target = HashMap::new();
    let mut r = Reader::from_str(&rels);
    loop {
        match r.read_event() {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) if e.name().as_ref() == "Relationship" => {
                let mut id = String::new();
                let mut t = String::new();
                for a in e.attributes().flatten() {
                    match a.key.as_ref() {
                        "Id" => id = a.value.to_string(),
                        "Target" => t = a.value.to_string(),
                        _ => {}
                    }
                }
                let t = t.trim_start_matches('/').to_string();
                let t = if t.starts_with("xl/") { t } else { format!("xl/{t}") };
                rid_target.insert(id, t);
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    let mut out = HashMap::new();
    let mut r = Reader::from_str(&wb);
    loop {
        match r.read_event() {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) if e.name().as_ref() == "sheet" => {
                let mut name = String::new();
                let mut rid = String::new();
                for a in e.attributes().flatten() {
                    match a.key.as_ref() {
                        "name" => name = a.normalized_value(quick_xml::XmlVersion::Implicit1_0).map(|c| c.to_string()).unwrap_or_default(),
                        "r:id" => rid = a.value.to_string(),
                        _ => {}
                    }
                }
                if let Some(t) = rid_target.get(&rid) {
                    out.insert(name.trim().to_string(), t.clone());
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

#[derive(Default, Debug)]
pub struct Bilan {
    pub clients: usize,
    pub motifs: usize,
    pub devis: usize,
    pub factures: usize,
    pub charges: usize,
    pub ignores: usize,
}

fn num(s: &str) -> Option<f64> {
    s.trim().replace(',', ".").parse::<f64>().ok()
}

/// Décode la chaîne « Code » : date+client - salle - foyer - surtaxe - remise - réunion [- entre - tapis] - motif - total
pub struct Code {
    pub studio: f64,
    pub foyer: f64,
    pub surtaxe: i64,
    pub remise: i64,
    pub reunion: f64,
    pub plage: bool,
    pub tapis: bool,
    pub motif: Option<i64>,
    pub total: f64,
}

pub fn decode_code(s: &str) -> Option<Code> {
    let p: Vec<&str> = s.trim().split('-').collect();
    if p.len() < 8 {
        return None;
    }
    let n = |i: usize| num(p[i]).unwrap_or(0.0);
    let total = num(p[p.len() - 1]).unwrap_or(0.0);
    let motif = num(p[p.len() - 2]).map(|m| m as i64).filter(|m| *m > 0);
    let (plage, tapis) = if p.len() >= 10 { (n(6) > 0.0, n(7) > 0.0) } else { (false, false) };
    Some(Code {
        studio: n(1),
        foyer: n(2),
        surtaxe: n(3) as i64,
        remise: n(4) as i64,
        reunion: n(5),
        plage,
        tapis,
        motif,
        total,
    })
}

/// « Code Dates » : dates Excel sur 5 chiffres concaténées ; 10000 = vide.
/// 7 premiers = jours, suivants = répétitions.
pub fn decode_dates(s: &str) -> (Vec<chrono::NaiveDate>, Vec<chrono::NaiveDate>) {
    let s = s.trim();
    let mut jours = vec![];
    let mut rep = vec![];
    let chars: Vec<char> = s.chars().collect();
    for (i, chunk) in chars.chunks(5).enumerate() {
        let t: String = chunk.iter().collect();
        if let Some(v) = num(&t) {
            if (v - 10000.0).abs() < 0.5 {
                continue;
            }
            if let Some(d) = from_excel_serial(v) {
                if i < 7 {
                    jours.push(d)
                } else {
                    rep.push(d)
                }
            }
        }
    }
    (jours, rep)
}

pub fn importe(db: &mut Db, path: &Path) -> Result<Bilan, String> {
    let f = std::fs::File::open(path).map_err(|e| format!("Impossible d'ouvrir le classeur : {e}"))?;
    let mut zip = zip::ZipArchive::new(f).map_err(|e| format!("Ce fichier n'est pas un classeur Excel récent : {e}"))?;
    let ss = read_entry(&mut zip, "xl/sharedStrings.xml").map(|s| shared_strings(&s)).unwrap_or_default();
    let paths = sheet_paths(&mut zip);
    let mut load = |name: &str| -> Option<Sheet> {
        let p = paths.get(name)?.clone();
        read_entry(&mut zip, &p).map(|x| parse_sheet(&x, &ss))
    };
    let mut bilan = Bilan::default();
    let mut nouveaux: Vec<i64> = vec![];
    let tx = db.conn.transaction().map_err(|e| e.to_string())?;

    // Motifs (Tarifs!A14:C30)
    if let Some(t) = load("Tarifs") {
        for row in 14..=60 {
            let (fr, code, de) = (t.get(&(row, 1)), t.get(&(row, 2)), t.get(&(row, 3)));
            if let (Some(fr), Some(code)) = (fr, code.and_then(|c| num(c))) {
                if code >= 100.0 {
                    tx.execute(
                        "INSERT OR IGNORE INTO motifs(code,libelle_fr,libelle_de) VALUES (?1,?2,?3)",
                        params![code as i64, fr.trim(), de.map(|s| s.trim()).unwrap_or("")],
                    )
                    .map_err(|e| e.to_string())?;
                    bilan.motifs += 1;
                }
            }
        }
    }

    // Clients (Dossier_Client A:I)
    let mut client_ids = std::collections::HashSet::new();
    if let Some(t) = load("Dossier_Client") {
        let max_row = t.keys().map(|k| k.0).max().unwrap_or(0);
        for row in 2..=max_row {
            let g = |c: u32| t.get(&(row, c)).map(|s| s.trim().to_string()).unwrap_or_default();
            let id = match num(&g(1)) {
                Some(v) if v > 0.0 => v as i64,
                _ => continue,
            };
            if g(2).is_empty() {
                continue;
            }
            let n = tx
                .execute(
                    "INSERT OR IGNORE INTO clients(id,nom,contact,telephone,email,adresse,code_postal,ville,pays,notes)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                    params![id, g(2), g(3), g(4), g(5), g(6), g(7), g(8), g(9).to_uppercase(), g(13)],
                )
                .map_err(|e| e.to_string())?;
            bilan.clients += n;
            client_ids.insert(id);
        }
    }

    // Devis : Suivi_Devis puis feuilles annuelles (sans doublon de numéro)
    for sheet in ["Suivi_Devis", "2027", "2026", "2025", "2024", "2023"] {
        let t = match load(sheet) {
            Some(t) => t,
            None => continue,
        };
        let max_row = t.keys().map(|k| k.0).max().unwrap_or(0);
        for row in 2..=max_row {
            let g = |c: u32| t.get(&(row, c)).map(|s| s.trim().to_string()).unwrap_or_default();
            let numero = g(1);
            if !numero.starts_with("SMJB") {
                continue;
            }
            let parts: Vec<&str> = numero.split('-').collect();
            if parts.len() < 4 {
                bilan.ignores += 1;
                continue;
            }
            let version = num(parts[1]).unwrap_or(1.0) as i64;
            let date_devis = num(parts[2]).and_then(from_excel_serial);
            let client = num(parts[3]).map(|v| v as i64);
            let code = decode_code(&g(13));
            let (client, date_devis, code) = match (client, date_devis, code) {
                (Some(c), Some(d), Some(code)) => (c, d, code),
                _ => {
                    bilan.ignores += 1;
                    continue;
                }
            };
            // client inconnu → fiche minimale
            tx.execute(
                "INSERT OR IGNORE INTO clients(id,nom) VALUES (?1,?2)",
                params![client, if g(3).is_empty() { format!("Client {client}") } else { g(3) }],
            )
            .map_err(|e| e.to_string())?;
            let motif = code.motif;
            if let Some(m) = motif {
                tx.execute("INSERT OR IGNORE INTO motifs(code,libelle_fr) VALUES (?1,?2)", params![m, format!("Motif {m}")])
                    .map_err(|e| e.to_string())?;
            }
            let accepte = num(&g(7)).map(|v| v > 0.0).unwrap_or(false);
            let statut = if accepte { "accepte" } else { "envoye" };
            let signature = num(&g(11)).and_then(from_excel_serial).map(d2s);
            let paye = g(12);
            let notes = if !paye.is_empty() && !paye.eq_ignore_ascii_case("x") {
                format!("Importé de la feuille {sheet}. Payé : {paye}")
            } else {
                format!("Importé de la feuille {sheet}.")
            };
            let n = tx
                .execute(
                    "INSERT OR IGNORE INTO devis(numero,version,client_id,date_devis,motif_code,studio_code,foyer_code,reunion_code,
                       surtaxe,remise,tapis,technicien,plage,statut,date_signature,total,notes)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,0,?12,?13,?14,?15,?16)",
                    params![numero, version, client, d2s(date_devis), motif, code.studio, code.foyer, code.reunion,
                            code.surtaxe, code.remise, code.tapis as i64, code.plage as i64, statut, signature, code.total, notes],
                )
                .map_err(|e| e.to_string())?;
            if n == 0 {
                continue; // déjà importé
            }
            bilan.devis += 1;
            let id = tx.last_insert_rowid();
            nouveaux.push(id);
            let (jours, reps) = decode_dates(&g(15));
            for j in jours {
                tx.execute("INSERT INTO devis_dates(devis_id,genre,jour) VALUES (?1,'jour',?2)", params![id, d2s(j)])
                    .map_err(|e| e.to_string())?;
            }
            for j in reps {
                tx.execute("INSERT INTO devis_dates(devis_id,genre,jour) VALUES (?1,'repetition',?2)", params![id, d2s(j)])
                    .map_err(|e| e.to_string())?;
            }
            // Le total du classeur peut contenir des lignes en plus du forfait (ex. chambre) :
            // on garde l'écart sous forme de ligne libre pour retrouver le même montant.
            // (Le recalcul exact se fait dans l'écran Devis à l'ouverture.)
            // Colonne « Payé » : code du titre (TIT) → facture totale payée, numérotée « <n° devis>-T »,
            // le code du titre gardé comme référence interne. « x » : payé, sans code.
            if accepte && !paye.is_empty() {
                let date_f = signature.clone().unwrap_or_else(|| d2s(date_devis));
                let titre = if paye.eq_ignore_ascii_case("x") { String::new() } else { paye.clone() };
                let r = tx
                    .execute(
                        "INSERT OR IGNORE INTO factures(numero,devis_id,genre,date_facture,echeance,montant,statut,date_paiement,notes,titre)
                         VALUES (?1,?2,'totale',?3,?3,?4,'payee',?3,'Importée du classeur (colonne Payé)',?5)",
                        params![format!("{numero}-T"), id, date_f, code.total, titre],
                    )
                    .map_err(|e| e.to_string())?;
                bilan.factures += r;
            }
        }
    }

    // Charges (DataCharges A:D)
    if let Some(t) = load("DataCharges") {
        let max_row = t.keys().map(|k| k.0).max().unwrap_or(0);
        for row in 2..=max_row {
            let g = |c: u32| t.get(&(row, c)).map(|s| s.trim().to_string()).unwrap_or_default();
            let (date, intitule, prix) = (g(1), g(2), g(3));
            if intitule.is_empty() {
                continue;
            }
            let jour = num(&date)
                .and_then(from_excel_serial)
                .or_else(|| chrono::NaiveDate::parse_from_str(&date, "%d/%m/%Y").ok());
            let (Some(jour), Some(m)) = (jour, num(&prix)) else { continue };
            let label = if g(4).is_empty() { "Autre".to_string() } else { g(4) };
            tx.execute("INSERT OR IGNORE INTO charge_labels(nom) VALUES (?1)", params![label]).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO charges(jour,intitule,montant,label) SELECT ?1,?2,?3,?4
                 WHERE NOT EXISTS (SELECT 1 FROM charges WHERE jour=?1 AND intitule=?2 AND montant=?3)",
                params![d2s(jour), intitule, m, label],
            )
            .map_err(|e| e.to_string())?;
            bilan.charges += 1;
        }
        for row in 2..=20 {
            if let Some(l) = t.get(&(row, 11)) {
                tx.execute("INSERT OR IGNORE INTO charge_labels(nom) VALUES (?1)", params![l.trim()]).map_err(|e| e.to_string())?;
            }
        }
    }
    tx.commit().map_err(|e| e.to_string())?;

    // Les tarifs ont changé au fil des années et le technicien n'était pas enregistré dans « Code » :
    // pour garder le montant exact du classeur, l'écart avec le barème actuel devient une ligne visible.
    if !nouveaux.is_empty() {
        let tarifs = db.tarifs()?;
        let regles = crate::pricing::Regles::default();
        let set: std::collections::HashSet<i64> = nouveaux.into_iter().collect();
        let tx = db.conn.transaction().map_err(|e| e.to_string())?;
        for d in db_devis_for(&tx, &set)? {
            let c = crate::pricing::calcule(&d, &tarifs, &regles);
            let ecart = crate::pricing::arrondi(d.total - c.total);
            if ecart.abs() >= 0.01 {
                tx.execute(
                    "INSERT INTO devis_lignes(devis_id,libelle_fr,libelle_de,quantite,prix_unitaire) VALUES (?1,?2,?3,1,?4)",
                    params![d.id, "Ajustement (barème à la date du devis)", "Anpassung (Tarif zum Angebotsdatum)", ecart],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
    }
    Ok(bilan)
}

/// Devis importés (sans dates ni lignes, suffisant pour le calcul du forfait).
fn db_devis_for(conn: &rusqlite::Connection, ids: &std::collections::HashSet<i64>) -> Result<Vec<crate::db::Devis>, String> {
    let mut st = conn
        .prepare("SELECT id,studio_code,foyer_code,reunion_code,surtaxe,remise,tapis,technicien,total,date_devis FROM devis")
        .map_err(|e| e.to_string())?;
    let rows = st
        .query_map([], |r| {
            let mut d = crate::db::Devis::nouveau(chrono::NaiveDate::from_ymd_opt(2000, 1, 1).unwrap());
            d.id = r.get(0)?;
            d.studio = r.get(1)?;
            d.foyer = r.get(2)?;
            d.reunion = r.get(3)?;
            d.surtaxe = r.get(4)?;
            d.remise = r.get(5)?;
            d.tapis = r.get::<_, i64>(6)? != 0;
            d.technicien = r.get(7)?;
            d.total = r.get(8)?;
            Ok(d)
        })
        .map_err(|e| e.to_string())?;
    let mut out = vec![];
    for r in rows {
        let d = r.map_err(|e| e.to_string())?;
        if ids.contains(&d.id) {
            out.push(d);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn codes() {
        let c = decode_code("45764-5-0-0-0-0-0-0-101-3800").unwrap();
        assert_eq!(c.studio, 5.0);
        assert_eq!(c.motif, Some(101));
        assert_eq!(c.total, 3800.0);
        let c = decode_code("45216-1-0-0-0-0-101-1200").unwrap();
        assert_eq!(c.studio, 1.0);
        assert_eq!(c.total, 1200.0);
        let c = decode_code("45224-0-0-0-0-5-1-0-106-1100").unwrap();
        assert_eq!(c.reunion, 5.0);
        assert!(c.plage);
        let (j, r) = decode_dates("45467454684546945470454714547210000454654546610000");
        assert_eq!(j.len(), 6);
        assert_eq!(r.len(), 2);
    }

    #[test]
    fn entites_xml() {
        let xml = r#"<sst><si><t>Dupont &amp; Fils</t></si><si><t>Th&#233;&#xE2;tre &lt;b&gt;</t><rPh><t>x</t></rPh></si><si/></sst>"#;
        assert_eq!(shared_strings(xml), vec!["Dupont & Fils".to_string(), "Théâtre <b>".to_string(), String::new()]);
    }
}

#[cfg(test)]
mod reel {
    //! Vérifications sur les vrais fichiers de la personne, quand ils sont présents.
    use super::*;
    use std::collections::BTreeMap;

    /// Fichiers réels, indiqués par variables d'environnement (rien de personnel dans le code) :
    /// GESTION_LOCATION_TEST_XLSM=…/Logiciel 24-26.xlsm  GESTION_LOCATION_TEST_DOCX=…/CONVENTION….docx
    fn chemin(var: &str) -> std::path::PathBuf {
        std::path::PathBuf::from(std::env::var(var).unwrap_or_default())
    }

    #[test]
    fn import_et_contrat() {
        let xlsm = chemin("GESTION_LOCATION_TEST_XLSM");
        let docx = chemin("GESTION_LOCATION_TEST_DOCX");
        if !xlsm.is_file() {
            return;
        }
        let mut db = Db::memory().unwrap();
        let b = importe(&mut db, &xlsm).unwrap();
        println!("{b:?}");
        assert!(b.clients > 50 && b.devis > 100);
        // ré-import idempotent
        let b2 = importe(&mut db, &xlsm).unwrap();
        assert_eq!(b2.devis, 0);
        let devis = db.devis_list().unwrap();
        let tarifs = db.tarifs().unwrap();
        let r = crate::pricing::Regles::default();
        let mut egal = 0;
        let mut diff = vec![];
        for d in &devis {
            let c = crate::pricing::calcule(d, &tarifs, &r);
            if (c.total - d.total).abs() < 0.01 {
                egal += 1
            } else {
                diff.push(format!("{} classeur={} recalcul={}", d.numero, d.total, c.total));
            }
        }
        println!("recalcul identique : {egal}/{} ; écarts : {:?}", devis.len(), &diff[..diff.len().min(15)]);
        assert!(diff.is_empty(), "les montants importés doivent être conservés");
        if docx.is_file() {
            let champs = crate::docx::champs_du_modele(&docx).unwrap();
            println!("champs du modèle : {champs:?}");
            let mut v = BTreeMap::new();
            v.insert("Nb_Devis".to_string(), "SMJB-1-46400-10".to_string());
            v.insert("Date_Convention".to_string(), "5 décembre 2026".to_string());
            v.insert("Associationent".to_string(), "Compagnie Test & Co".to_string());
            v.insert("Contact".to_string(), "Mme Exemple".to_string());
            let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("shots/contrat-test.docx");
            let rap = crate::docx::genere(&docx, &out, &v).unwrap();
            println!("{rap:?}");
            assert!(rap.inconnus.is_empty());
            assert_eq!(rap.remplis.values().sum::<usize>(), 9);
        }
    }
}

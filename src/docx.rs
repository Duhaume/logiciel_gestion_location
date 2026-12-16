//! Module contrat : remplit un modèle Word (.docx) avec les données d'un devis.
//! Gère les champs de fusion Word (MERGEFIELD, comme le modèle de convention d'origine :
//! Nb_Devis, Date_Convention, Associationent, Contact) et les repères {{champ}}.

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::path::Path;

/// Normalise un nom de champ : minuscules, sans accents ni ponctuation.
pub fn norm(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        let c = match ch {
            'à' | 'â' | 'ä' | 'á' | 'À' | 'Â' | 'Ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' => 'e',
            'î' | 'ï' | 'Î' => 'i',
            'ô' | 'ö' | 'Ô' | 'Ö' => 'o',
            'ù' | 'û' | 'ü' | 'Ü' => 'u',
            'ç' | 'Ç' => 'c',
            'ß' => 's',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        }
    }
    out
}

pub fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
/// Texte d'un événement quick-xml : le texte lui-même, ou l'entité (`&amp;`, `&#233;`…) résolue —
/// depuis quick-xml 0.38 les entités arrivent dans des événements séparés.
pub fn texte_xml(ev: &quick_xml::events::Event) -> String {
    use quick_xml::events::Event;
    match ev {
        Event::Text(t) => t.xml10_content().to_string(),
        Event::GeneralRef(r) => match r.resolve_char_ref() {
            Ok(Some(c)) => c.to_string(),
            _ => quick_xml::escape::resolve_predefined_entity(&r.xml10_content()).map(str::to_string).unwrap_or_default(),
        },
        _ => String::new(),
    }
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Résultat de la fusion.
#[derive(Default, Debug)]
pub struct Rapport {
    pub remplis: BTreeMap<String, usize>,
    pub inconnus: BTreeMap<String, usize>,
}

/// Liste les champs présents dans un modèle (pour l'aperçu).
pub fn champs_du_modele(path: &Path) -> Result<Vec<String>, String> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut out: Vec<String> = vec![];
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = f.name().map_err(|e| e.to_string())?.to_string();
        if !is_text_part(&name) {
            continue;
        }
        let mut s = String::new();
        f.read_to_string(&mut s).map_err(|e| e.to_string())?;
        for n in instr_names(&s) {
            if !out.contains(&n) {
                out.push(n);
            }
        }
        // repères {{...}}
        let plain = strip_tags(&s);
        let mut rest = plain.as_str();
        while let Some(a) = rest.find("{{") {
            if let Some(b) = rest[a..].find("}}") {
                let n = rest[a + 2..a + b].trim().to_string();
                if !n.is_empty() && !out.contains(&n) {
                    out.push(n);
                }
                rest = &rest[a + b + 2..];
            } else {
                break;
            }
        }
    }
    Ok(out)
}

fn is_text_part(name: &str) -> bool {
    name == "word/document.xml"
        || (name.starts_with("word/header") && name.ends_with(".xml"))
        || (name.starts_with("word/footer") && name.ends_with(".xml"))
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    xml_unescape(&out)
}

fn instr_names(s: &str) -> Vec<String> {
    let mut v = vec![];
    for part in s.split("MERGEFIELD").skip(1) {
        let n = mergefield_name(part);
        if !n.is_empty() {
            v.push(n);
        }
    }
    v
}

/// Nom après le mot MERGEFIELD (guillemets éventuels, s'arrête aux options \*).
fn mergefield_name(after: &str) -> String {
    let t = after.trim_start();
    if let Some(rest) = t.strip_prefix('"').or_else(|| t.strip_prefix("&quot;")) {
        let end = rest.find('"').or_else(|| rest.find("&quot;")).unwrap_or(rest.len());
        return rest[..end].trim().to_string();
    }
    t.split(|c: char| c.is_whitespace() || c == '<' || c == '\\').next().unwrap_or("").trim().to_string()
}

fn run_text(value: &str, rpr: &str) -> String {
    let mut s = format!("<w:r>{rpr}");
    for (i, line) in value.split('\n').enumerate() {
        if i > 0 {
            s.push_str("<w:br/>");
        }
        s.push_str(&format!("<w:t xml:space=\"preserve\">{}</w:t>", xml_escape(line)));
    }
    s.push_str("</w:r>");
    s
}

fn extract_rpr(run: &str) -> String {
    if let Some(a) = run.find("<w:rPr>") {
        if let Some(b) = run[a..].find("</w:rPr>") {
            return run[a..a + b + 8].to_string();
        }
    }
    String::new()
}

/// Positions des runs « feuilles » (<w:r>…</w:r> sans run imbriqué).
fn leaf_runs(xml: &str) -> Vec<(usize, usize)> {
    let b = xml.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    let is_open = |p: usize| -> bool {
        p + 4 < b.len() && &b[p..p + 4] == b"<w:r" && (b[p + 4] == b'>' || b[p + 4] == b' ')
    };
    while i < b.len() {
        if is_open(i) {
            // run imbriqué avant la fermeture ?
            let close = match xml[i..].find("</w:r>") {
                Some(c) => i + c,
                None => break,
            };
            let mut j = i + 4;
            let mut nested = false;
            while j < close {
                if is_open(j) {
                    nested = true;
                    break;
                }
                j += 1;
            }
            if nested {
                i += 4;
                continue;
            }
            out.push((i, close + 6));
            i = close + 6;
        } else {
            i += 1;
        }
    }
    out
}

fn fld_type(run: &str) -> Option<&'static str> {
    if run.contains("w:fldCharType=\"begin\"") {
        Some("begin")
    } else if run.contains("w:fldCharType=\"separate\"") {
        Some("separate")
    } else if run.contains("w:fldCharType=\"end\"") {
        Some("end")
    } else {
        None
    }
}

fn instr_text(run: &str) -> String {
    let mut s = String::new();
    let mut rest = run;
    while let Some(a) = rest.find("<w:instrText") {
        let after = &rest[a..];
        let gt = match after.find('>') {
            Some(g) => g,
            None => break,
        };
        let end = match after.find("</w:instrText>") {
            Some(e) => e,
            None => break,
        };
        if gt < end {
            s.push_str(&after[gt + 1..end]);
        }
        rest = &after[end + 14..];
    }
    xml_unescape(&s)
}

struct Field {
    instr: String,
    begin: Vec<(usize, usize)>,  // runs begin + instr
    result: Vec<(usize, usize)>, // runs entre separate et end
    sep: Option<(usize, usize)>,
    rpr: String,
}

/// Remplace les champs MERGEFIELD complexes et simples, puis les repères {{…}}.
pub fn fusionne_xml(xml: &str, valeurs: &HashMap<String, String>, rapport: &mut Rapport) -> String {
    let mut edits: Vec<(usize, usize, String)> = vec![];
    let runs = leaf_runs(xml);
    let mut stack: Vec<(Field, bool)> = vec![]; // (champ, en_resultat)
    for &(a, b) in &runs {
        let run = &xml[a..b];
        match fld_type(run) {
            Some("begin") => {
                stack.push((Field { instr: String::new(), begin: vec![(a, b)], result: vec![], sep: None, rpr: String::new() }, false));
            }
            Some("separate") => {
                if let Some((f, in_res)) = stack.last_mut() {
                    f.sep = Some((a, b));
                    *in_res = true;
                }
            }
            Some("end") => {
                if let Some((f, _)) = stack.pop() {
                    let instr = f.instr.trim().to_string();
                    let is_merge = instr.to_uppercase().starts_with("MERGEFIELD");
                    if is_merge {
                        let name = mergefield_name(&instr["MERGEFIELD".len()..]);
                        if let Some(v) = valeurs.get(&norm(&name)).map(|v| applique_format(v, &instr)) {
                            let v = &v;
                            *rapport.remplis.entry(name.clone()).or_default() += 1;
                            // « 05/ » tapé à la main juste avant une date complète (contournement de l'ancien
                            // publipostage) : retiré pour ne pas écrire « 05/ 04/01/2027 ».
                            if chrono::NaiveDate::parse_from_str(v.trim(), "%d/%m/%Y").is_ok() {
                                if let Some(&(start, _)) = f.begin.first() {
                                    if let Some(e) = xml[..start].rfind("</w:t>") {
                                        let cs = xml[..e].rfind('>').map(|g| g + 1).unwrap_or(e);
                                        let txt = &xml[cs..e];
                                        let t = txt.trim_end();
                                        let bytes = t.as_bytes();
                                        let n = bytes.len();
                                        let gap_ok = !xml[e..start].contains("<w:t");
                                        if gap_ok && n >= 3 && bytes[n - 1] == b'/' && bytes[n - 2].is_ascii_digit() && bytes[n - 3].is_ascii_digit() && (n == 3 || !bytes[n - 4].is_ascii_digit()) {
                                            edits.push((cs, e, t[..n - 3].to_string()));
                                        }
                                    }
                                }
                            }
                            for r in f.begin.iter().chain(f.sep.iter()) {
                                edits.push((r.0, r.1, String::new()));
                            }
                            let rpr = f.result.first().map(|r| extract_rpr(&xml[r.0..r.1])).filter(|s| !s.is_empty()).unwrap_or(f.rpr.clone());
                            let mut first = true;
                            for r in &f.result {
                                if first {
                                    edits.push((r.0, r.1, run_text(v, &rpr)));
                                    first = false;
                                } else {
                                    edits.push((r.0, r.1, String::new()));
                                }
                            }
                            if first {
                                edits.push((a, b, run_text(v, &rpr)));
                            } else {
                                edits.push((a, b, String::new()));
                            }
                        } else {
                            *rapport.inconnus.entry(name).or_default() += 1;
                        }
                    }
                }
            }
            _ => {
                if let Some((f, in_res)) = stack.last_mut() {
                    if *in_res {
                        f.result.push((a, b));
                    } else {
                        if run.contains("<w:instrText") {
                            f.instr.push_str(&instr_text(run));
                            if f.rpr.is_empty() {
                                f.rpr = extract_rpr(run);
                            }
                        }
                        f.begin.push((a, b));
                    }
                }
            }
        }
    }
    // Les champs imbriqués produisent des modifications qui se recouvrent : on garde les plus internes.
    edits.sort_by_key(|e| e.0);
    let mut out = String::with_capacity(xml.len());
    let mut pos = 0;
    for (a, b, rep) in edits {
        if a < pos {
            continue;
        }
        out.push_str(&xml[pos..a]);
        out.push_str(&rep);
        pos = b;
    }
    out.push_str(&xml[pos..]);

    let out = fusionne_fldsimple(&out, valeurs, rapport);
    fusionne_accolades(&out, valeurs, rapport)
}

fn fusionne_fldsimple(xml: &str, valeurs: &HashMap<String, String>, rapport: &mut Rapport) -> String {
    let mut out = String::new();
    let mut rest = xml;
    while let Some(a) = rest.find("<w:fldSimple") {
        out.push_str(&rest[..a]);
        let after = &rest[a..];
        let head_end = after.find('>').unwrap_or(after.len() - 1);
        let self_closing = after[..head_end].ends_with('/');
        let end = if self_closing {
            head_end + 1
        } else {
            after.find("</w:fldSimple>").map(|e| e + 14).unwrap_or(head_end + 1)
        };
        let elem = &after[..end];
        let instr = elem
            .find("w:instr=\"")
            .map(|i| {
                let s = &elem[i + 9..];
                xml_unescape(&s[..s.find('"').unwrap_or(0)])
            })
            .unwrap_or_default();
        let t = instr.trim();
        if t.to_uppercase().starts_with("MERGEFIELD") {
            let name = mergefield_name(&t["MERGEFIELD".len()..]);
            if let Some(v) = valeurs.get(&norm(&name)) {
                *rapport.remplis.entry(name).or_default() += 1;
                out.push_str(&run_text(v, &extract_rpr(elem)));
            } else {
                *rapport.inconnus.entry(name).or_default() += 1;
                out.push_str(elem);
            }
        } else {
            out.push_str(elem);
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

/// Repères {{champ}} éventuellement coupés entre plusieurs runs d'un même paragraphe.
fn fusionne_accolades(xml: &str, valeurs: &HashMap<String, String>, rapport: &mut Rapport) -> String {
    if !xml.contains("{{") && !xml.contains("{</w:t>") {
        return xml.to_string();
    }
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    loop {
        let start = rest.find("<w:p>").into_iter().chain(rest.find("<w:p ")).min();
        let a = match start {
            Some(a) => a,
            None => break,
        };
        let end = match rest[a..].find("</w:p>") {
            Some(e) => a + e + 6,
            None => break,
        };
        out.push_str(&rest[..a]);
        out.push_str(&paragraphe_accolades(&rest[a..end], valeurs, rapport));
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

fn paragraphe_accolades(p: &str, valeurs: &HashMap<String, String>, rapport: &mut Rapport) -> String {
    // nœuds <w:t>
    let mut nodes: Vec<(usize, usize, usize, usize)> = vec![]; // (debut balise, debut texte, fin texte, fin balise)
    let mut i = 0;
    while let Some(a) = p[i..].find("<w:t") {
        let a = i + a;
        let c = p.as_bytes().get(a + 4).copied().unwrap_or(b' ');
        if c != b'>' && c != b' ' {
            i = a + 4;
            continue;
        }
        let gt = match p[a..].find('>') {
            Some(g) => a + g,
            None => break,
        };
        if p[..gt].ends_with('/') {
            i = gt + 1;
            continue;
        }
        let close = match p[gt..].find("</w:t>") {
            Some(c) => gt + c,
            None => break,
        };
        nodes.push((a, gt + 1, close, close + 6));
        i = close + 6;
    }
    let full: String = nodes.iter().map(|n| xml_unescape(&p[n.1..n.2])).collect();
    if !full.contains("{{") {
        return p.to_string();
    }
    let mut replaced = String::new();
    let mut rest = full.as_str();
    let mut changed = false;
    while let Some(a) = rest.find("{{") {
        replaced.push_str(&rest[..a]);
        match rest[a..].find("}}") {
            Some(b) => {
                let name = rest[a + 2..a + b].trim();
                if let Some(v) = valeurs.get(&norm(name)) {
                    replaced.push_str(v);
                    *rapport.remplis.entry(name.to_string()).or_default() += 1;
                    changed = true;
                } else {
                    *rapport.inconnus.entry(name.to_string()).or_default() += 1;
                    replaced.push_str(&rest[a..a + b + 2]);
                }
                rest = &rest[a + b + 2..];
            }
            None => {
                replaced.push_str(&rest[a..]);
                rest = "";
            }
        }
    }
    replaced.push_str(rest);
    if !changed {
        return p.to_string();
    }
    let mut out = String::new();
    let mut pos = 0;
    for (k, n) in nodes.iter().enumerate() {
        out.push_str(&p[pos..n.0]);
        if k == 0 {
            out.push_str(&format!("<w:t xml:space=\"preserve\">{}</w:t>", xml_escape(&replaced)));
        } else {
            out.push_str("<w:t></w:t>");
        }
        pos = n.3;
    }
    out.push_str(&p[pos..]);
    out
}

/// Crée le contrat : copie le modèle en remplissant les champs.
pub fn genere(modele: &Path, sortie: &Path, valeurs: &BTreeMap<String, String>) -> Result<Rapport, String> {
    let map: HashMap<String, String> = valeurs.iter().map(|(k, v)| (norm(k), v.clone())).collect();
    let src = std::fs::File::open(modele).map_err(|e| format!("Modèle introuvable : {e}"))?;
    let mut zip = zip::ZipArchive::new(src).map_err(|e| format!("Le modèle n'est pas un fichier Word (.docx) : {e}"))?;
    if let Some(p) = sortie.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let tmp = sortie.with_extension("docx.tmp");
    let out = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let mut w = zip::ZipWriter::new(out);
    let mut rapport = Rapport::default();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = f.name().map_err(|e| e.to_string())?.to_string();
        if is_text_part(&name) {
            let mut s = String::new();
            f.read_to_string(&mut s).map_err(|e| e.to_string())?;
            let merged = fusionne_xml(&s, &map, &mut rapport);
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            w.start_file(name, opts).map_err(|e| e.to_string())?;
            w.write_all(merged.as_bytes()).map_err(|e| e.to_string())?;
        } else if name == "word/settings.xml" {
            // retire la liaison au publipostage pour que Word n'affiche pas de demande de source de données
            let mut s = String::new();
            f.read_to_string(&mut s).map_err(|e| e.to_string())?;
            if let (Some(a), Some(b)) = (s.find("<w:mailMerge>"), s.find("</w:mailMerge>")) {
                s.replace_range(a..b + "</w:mailMerge>".len(), "");
            }
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            w.start_file(name, opts).map_err(|e| e.to_string())?;
            w.write_all(s.as_bytes()).map_err(|e| e.to_string())?;
        } else {
            w.raw_copy_file(f).map_err(|e| e.to_string())?;
        }
    }
    w.finish().map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, sortie).map_err(|e| e.to_string())?;
    Ok(rapport)
}

/// Conversion PDF avec LibreOffice si présent (facultatif).
pub fn vers_pdf(docx: &Path) -> Result<std::path::PathBuf, String> {
    let dir = docx.parent().ok_or("dossier invalide")?;
    for c in soffice_candidates() {
        let r = std::process::Command::new(&c)
            .args(["--headless", "--convert-to", "pdf", "--outdir"])
            .arg(dir)
            .arg(docx)
            .output();
        if let Ok(o) = r {
            if o.status.success() {
                let pdf = docx.with_extension("pdf");
                if pdf.exists() {
                    return Ok(pdf);
                }
            }
        }
    }
    Err("LibreOffice n'a pas été trouvé : ouvrez le contrat dans Word et enregistrez-le en PDF.".into())
}

fn soffice_candidates() -> Vec<String> {
    let mut v = vec![];
    if let Ok(p) = std::env::var("GESTION_LOCATION_SOFFICE") {
        v.push(p);
    }
    if cfg!(windows) {
        v.extend([
            "soffice".to_string(),
            r"C:\Program Files\LibreOffice\program\soffice.exe".to_string(),
            r"C:\Program Files (x86)\LibreOffice\program\soffice.exe".to_string(),
        ]);
    } else {
        v.extend(["soffice".to_string(), "libreoffice".to_string(), "/Applications/LibreOffice.app/Contents/MacOS/soffice".to_string()]);
    }
    v
}

/// Les anciens modèles « .doc » (Word 97-2003) sont convertis une fois en .docx dans `cache`
/// avec LibreOffice ; un .docx est utilisé tel quel.
pub fn assure_docx(modele: &Path, cache: &Path) -> Result<std::path::PathBuf, String> {
    let ext = modele.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext == "docx" {
        return Ok(modele.to_path_buf());
    }
    if ext != "doc" && ext != "odt" && ext != "rtf" {
        return Err("Le modèle doit être un fichier Word (.docx ou .doc).".into());
    }
    let stem = modele.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let out = cache.join(format!("{stem}.docx"));
    let src_time = std::fs::metadata(modele).and_then(|m| m.modified()).ok();
    let out_time = std::fs::metadata(&out).and_then(|m| m.modified()).ok();
    if let (Some(a), Some(b)) = (src_time, out_time) {
        if b >= a {
            return Ok(out);
        }
    }
    std::fs::create_dir_all(cache).map_err(|e| e.to_string())?;
    for c in soffice_candidates() {
        let r = std::process::Command::new(&c)
            .args(["--headless", "--convert-to", "docx", "--outdir"])
            .arg(cache)
            .arg(modele)
            .output();
        if let Ok(o) = r {
            if o.status.success() && out.exists() {
                return Ok(out);
            }
        }
    }
    Err(format!(
        "Le modèle « {} » est au vieux format .doc : ouvrez-le dans Word et « Enregistrer sous » .docx (ou installez LibreOffice).",
        modele.display()
    ))
}

#[cfg(test)]
mod modeles_du_projet {
    use super::*;
    #[test]
    fn remplit_les_trois_modeles() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let docs = root.join("../docs");
        if !docs.is_dir() {
            return;
        }
        let cache = root.join("shots/convertis");
        let mut v = BTreeMap::new();
        for (k, val) in [
            ("Devis_N", "SMJB-1-46400-10"), ("Client_", "10"), ("Asso", "Compagnie Test"), ("Contact", "Claire Martin"),
            ("Adresse_", "Hauptstrasse 12"), ("Code_Postal", "1090"), ("Ville_", "Wien"), ("Pays", "AT"),
            ("Prix", "3770"), ("Acompte", "942,50"), ("Reste_à_payer", "2827,50"), ("Lieu", "Salle Exemple"),
            ("Platz", "Salle Exemple"), ("Motif1", "Concert"), ("Motif_Allemand", "Konzert"), ("Technique_", "1"),
            ("Tapis_De_Danse_", "1"), ("Today", "05/12/2026"), ("Date_", "05/12/2026"), ("Convention_", "05/12/2026"),
            ("Convention__1mois", "04/01/2027"), ("J1__1Mois", "24/01/2027"), ("Date_J", "25/12/2026"),
            ("Date_J1", "25/12/2026"), ("Date_J2", "26/12/2026"), ("Date_J3", ""), ("Date_J4", ""), ("Date_J5", ""),
            ("Date_J6", ""), ("Date_J7", ""), ("Date_Dernier_jour", "26/12/2026"), ("Répétition_1", "24/12/2026"),
            ("Répétition_2", ""), ("Répétition_3", ""),
        ] {
            v.insert(k.to_string(), val.to_string());
        }
        for nom in ["Convention Type à modifier.docx", "Facture Accompte.doc", "Modèle factures.doc"] {
            let src = docs.join(nom);
            let Ok(docx) = assure_docx(&src, &cache) else {
                println!("{nom} : LibreOffice absent, conversion ignorée");
                continue;
            };
            let out = root.join("shots").join(format!("test - {nom}.docx"));
            let r = genere(&docx, &out, &v).unwrap();
            println!("{nom}: remplis={:?} inconnus={:?}", r.remplis.values().sum::<usize>(), r.inconnus);
            assert!(r.inconnus.is_empty(), "{nom}: {:?}", r.inconnus);
        }
    }
}

/// Applique l'option de format de date Word d'un champ (\@ "dd/MM/yyyy", \@ "MM/yyyy"…) à une date jj/mm/aaaa.
pub fn applique_format(valeur: &str, instr: &str) -> String {
    let Some(p) = instr.find("\\@") else { return valeur.to_string() };
    let rest = instr[p + 2..].trim_start();
    let fmt = if let Some(r) = rest.strip_prefix('"') {
        r.split('"').next().unwrap_or("").to_string()
    } else {
        rest.split_whitespace().next().unwrap_or("").to_string()
    };
    let Ok(d) = chrono::NaiveDate::parse_from_str(valeur.trim(), "%d/%m/%Y") else { return valeur.to_string() };
    if fmt.is_empty() {
        return valeur.to_string();
    }
    use chrono::Datelike;
    const MOIS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
    let chars: Vec<char> = fmt.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let mut n = 1;
        while i + n < chars.len() && chars[i + n] == c {
            n += 1;
        }
        match (c, n) {
            ('d', 1) => out.push_str(&d.day().to_string()),
            ('d', 2) => out.push_str(&format!("{:02}", d.day())),
            ('M', 1) => out.push_str(&d.month().to_string()),
            ('M', 2) => out.push_str(&format!("{:02}", d.month())),
            ('M', _) => out.push_str(MOIS[d.month0() as usize]),
            ('y', 2) => out.push_str(&format!("{:02}", d.year() % 100)),
            ('y', _) => out.push_str(&d.year().to_string()),
            _ => {
                for _ in 0..n {
                    out.push(c);
                }
            }
        }
        i += n;
    }
    out
}

#[cfg(test)]
mod formats {
    #[test]
    fn dates() {
        assert_eq!(super::applique_format("04/01/2027", " MERGEFIELD Convention__1mois \\@ \"MM/yyyy\" "), "01/2027");
        assert_eq!(super::applique_format("04/01/2027", " MERGEFIELD X \\@ \"dd/MM/yyyy\""), "04/01/2027");
        assert_eq!(super::applique_format("Compagnie", " MERGEFIELD X \\@ \"dd\""), "Compagnie");
        assert_eq!(super::applique_format("04/01/2027", " MERGEFIELD X "), "04/01/2027");
    }
}

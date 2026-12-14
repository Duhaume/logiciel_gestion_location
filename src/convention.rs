//! Convention « intégrée » : un texte en Markdown simple, rempli avec les données du devis
//! et mis en page avec la même trame que les devis et les factures.
//!
//! Markdown reconnu : `# titre`, `## sous-titre`, `### intertitre`, paragraphes, **gras**,
//! listes `- ` / `1. `, citations `> `, tableaux `| a | b |`, ligne `---`, saut de page `\newpage`.
//! Repères : `{{Champ}}`, `{Champ}` ou `«Champ»` (les mêmes champs que les modèles Word).

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Morceau {
    pub texte: String,
    pub gras: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Bloc {
    Titre(u8, Vec<Morceau>),
    Para(Vec<Morceau>),
    /// élément de liste : (marque « • » ou « 1. », texte)
    Puce(String, Vec<Morceau>),
    Citation(Vec<Morceau>),
    /// lignes de cellules ; la première est l'en-tête si `entete`
    Tableau { lignes: Vec<Vec<Vec<Morceau>>>, entete: bool },
    Ligne,
    SautPage,
    /// changement d'alignement : « <!-- justifier --> » (vrai) ou « <!-- aligner à gauche --> » (faux)
    Justifie(bool),
    /// ligne vide supplémentaire (ligne vide en plus, « <br> » ou « \\ » seul sur sa ligne)
    Espace,
}

/// Texte en ligne : alterne normal / **gras**.
pub fn morceaux(s: &str) -> Vec<Morceau> {
    let mut v = vec![];
    for (i, part) in s.split("**").enumerate() {
        if !part.is_empty() {
            v.push(Morceau { texte: part.to_string(), gras: i % 2 == 1 });
        }
    }
    v
}

fn est_separateur_tableau(l: &str) -> bool {
    let t = l.trim().trim_matches('|');
    !t.is_empty() && t.split('|').all(|c| {
        let c = c.trim();
        !c.is_empty() && c.chars().all(|ch| ch == '-' || ch == ':')
    })
}

fn cellules(l: &str) -> Vec<Vec<Morceau>> {
    let t = l.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    t.split('|').map(|c| morceaux(c.trim())).collect()
}

/// Découpe le Markdown en blocs.
pub fn analyse(md: &str) -> Vec<Bloc> {
    let lignes: Vec<&str> = md.lines().collect();
    let mut blocs = vec![];
    let mut para: Vec<String> = vec![];
    let fin_para = |para: &mut Vec<String>, blocs: &mut Vec<Bloc>| {
        if !para.is_empty() {
            blocs.push(Bloc::Para(morceaux(&para.join(" "))));
            para.clear();
        }
    };
    let mut i = 0;
    let mut vide_avant = false;
    while i < lignes.len() {
        let brut = lignes[i];
        let l = brut.trim();
        i += 1;
        // sauter des lignes : chaque ligne vide en plus, ou « <br> » / « \ » seul sur sa ligne
        if l.is_empty() {
            if vide_avant && !blocs.is_empty() {
                blocs.push(Bloc::Espace);
            }
            fin_para(&mut para, &mut blocs);
            vide_avant = true;
            continue;
        }
        vide_avant = false;
        if l.chars().all(|c| c == '\\') || l.eq_ignore_ascii_case("<br>") || l.eq_ignore_ascii_case("<br/>") || l.eq_ignore_ascii_case("<br />") {
            fin_para(&mut para, &mut blocs);
            blocs.push(Bloc::Espace);
            continue;
        }
        // « <br> » dans une ligne : retour à la ligne
        if !l.starts_with('|') && l.to_lowercase().contains("<br") {
            let bas = l.replace("<br />", "\u{0}").replace("<br/>", "\u{0}").replace("<br>", "\u{0}").replace("<BR>", "\u{0}");
            for (k, morceau) in bas.split('\u{0}').enumerate() {
                if k > 0 {
                    fin_para(&mut para, &mut blocs);
                }
                if !morceau.trim().is_empty() {
                    para.push(morceau.trim().to_string());
                }
            }
            fin_para(&mut para, &mut blocs);
            continue;
        }
        let directive = l.to_lowercase();
        if directive == "<!-- justifier -->" || directive == "<!-- justifié -->" {
            fin_para(&mut para, &mut blocs);
            blocs.push(Bloc::Justifie(true));
            continue;
        }
        if directive == "<!-- aligner à gauche -->" || directive == "<!-- gauche -->" {
            fin_para(&mut para, &mut blocs);
            blocs.push(Bloc::Justifie(false));
            continue;
        }
        let directive = l.to_lowercase();
        if directive == "<!-- justifier -->" || directive == "<!-- justifié -->" {
            fin_para(&mut para, &mut blocs);
            blocs.push(Bloc::Justifie(true));
            continue;
        }
        if directive == "<!-- aligner à gauche -->" || directive == "<!-- gauche -->" {
            fin_para(&mut para, &mut blocs);
            blocs.push(Bloc::Justifie(false));
            continue;
        }
        if l == "\\newpage" || l == "\\pagebreak" || l.eq_ignore_ascii_case("<!-- saut de page -->") {
            fin_para(&mut para, &mut blocs);
            blocs.push(Bloc::SautPage);
            continue;
        }
        if l.chars().all(|c| c == '-' || c == '*' || c == '_') && l.len() >= 3 && !l.contains(' ') {
            fin_para(&mut para, &mut blocs);
            blocs.push(Bloc::Ligne);
            continue;
        }
        if let Some(n) = ["### ", "## ", "# "].iter().position(|p| l.starts_with(p)) {
            fin_para(&mut para, &mut blocs);
            let niveau = 3 - n as u8;
            blocs.push(Bloc::Titre(niveau, morceaux(l.trim_start_matches('#').trim())));
            continue;
        }
        if let Some(r) = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")).or_else(|| l.strip_prefix("• ")) {
            fin_para(&mut para, &mut blocs);
            blocs.push(Bloc::Puce("•".into(), morceaux(r.trim())));
            continue;
        }
        if let Some(pos) = l.find(". ") {
            if pos > 0 && pos <= 3 && l[..pos].chars().all(|c| c.is_ascii_digit()) {
                fin_para(&mut para, &mut blocs);
                blocs.push(Bloc::Puce(format!("{}.", &l[..pos]), morceaux(l[pos + 2..].trim())));
                continue;
            }
        }
        if let Some(r) = l.strip_prefix('>') {
            fin_para(&mut para, &mut blocs);
            blocs.push(Bloc::Citation(morceaux(r.trim())));
            continue;
        }
        if l.starts_with('|') {
            fin_para(&mut para, &mut blocs);
            let mut rangs = vec![cellules(l)];
            let mut entete = false;
            while i < lignes.len() && lignes[i].trim().starts_with('|') {
                let s = lignes[i].trim();
                if est_separateur_tableau(s) {
                    entete = rangs.len() == 1;
                } else {
                    rangs.push(cellules(s));
                }
                i += 1;
            }
            blocs.push(Bloc::Tableau { lignes: rangs, entete });
            continue;
        }
        // ligne terminée par deux espaces ou « \ » : retour à la ligne forcé
        if brut.ends_with("  ") || l.ends_with('\\') {
            para.push(l.trim_end_matches('\\').to_string());
            fin_para(&mut para, &mut blocs);
            continue;
        }
        para.push(l.to_string());
    }
    fin_para(&mut para, &mut blocs);
    blocs
}

/// Emplacement de l'image de signature (Paramètres → Logos) : remplacé à la mise en page.
pub const MARQUE_SIGNATURE: &str = "\u{2063}SIGNATURE\u{2063}";

/// Emplacement du tableau des lignes d'une facture.
pub const MARQUE_TABLEAU: &str = "\u{2063}TABLEAU\u{2063}";

/// Remplace les repères {{Champ}}, {Champ} et «Champ» ; les repères inconnus restent visibles.
/// {Signature_Image} devient l'emplacement de l'image de signature, {Tableau_Facture} celui du tableau d'une facture.
pub fn remplit(md: &str, valeurs: &BTreeMap<String, String>) -> String {
    let u = unifie(md).replace("{Signature_Image}", MARQUE_SIGNATURE).replace("{Tableau_Facture}", MARQUE_TABLEAU);
    crate::mails::remplace(&u, valeurs)
}

/// {{Champ}} et «Champ» → {Champ} ; les guillemets « … » d'un texte ordinaire restent tels quels.
fn unifie(md: &str) -> String {
    let s = md.replace("{{", "{").replace("}}", "}");
    let mut out = String::with_capacity(s.len());
    let mut reste = s.as_str();
    while let Some(i) = reste.find('«') {
        out.push_str(&reste[..i]);
        let apres = &reste[i + '«'.len_utf8()..];
        match apres.find('»') {
            Some(j) if j > 0 && j <= 40 && apres[..j].chars().all(|c| c.is_alphanumeric() || c == '_') => {
                out.push('{');
                out.push_str(&apres[..j]);
                out.push('}');
                reste = &apres[j + '»'.len_utf8()..];
            }
            _ => {
                out.push('«');
                reste = apres;
            }
        }
    }
    out.push_str(reste);
    out
}

/// Repères présents dans un texte (dans l'ordre, sans doublon).
pub fn reperes(md: &str) -> Vec<String> {
    let u = unifie(md).replace("{Signature_Image}", "").replace("{Tableau_Facture}", "");
    let mut v: Vec<String> = vec![];
    let mut reste = u.as_str();
    while let Some(i) = reste.find('{') {
        let apres = &reste[i + 1..];
        match apres.find('}') {
            Some(j) if j > 0 && j <= 40 && apres[..j].chars().all(|c| c.is_alphanumeric() || c == '_') => {
                if !v.iter().any(|x| x == &apres[..j]) {
                    v.push(apres[..j].to_string());
                }
                reste = &apres[j + 1..];
            }
            _ => reste = apres,
        }
    }
    v
}

/// Thèmes des champs, dans l'ordre d'affichage.
pub const THEMES: [&str; 6] = ["Client", "Location", "Dates", "Montants", "Devis et établissement", "Autres"];

/// Thème d'un champ (pour la liste des champs disponibles).
pub fn theme(champ: &str) -> &'static str {
    match champ {
        "Asso" | "Associationent" | "Client_" | "Contact" | "Adresse" | "Adresse_" | "Adresse_Complete" | "Code_Postal" | "Ville" | "Ville_" | "Pays" | "Email" | "Telephone" => "Client",
        "Lieu" | "Platz" | "Soiree" | "Soiree_DE" | "Formule" | "Formule_DE" | "Motif" | "Motif_Allemand" | "Motif1" | "Tapis" | "Tapis_De_Danse_" | "Technique_" => "Location",
        "Prix" | "Acompte" | "Reste_a_payer" | "Reste_à_payer" | "Montant_Facture" => "Montants",
        "Nb_Devis" | "Devis_N" | "Etablissement" | "Ville_Etablissement" | "Numero_Facture" | "Signature" | "Titulaire" | "Banque" | "IBAN" | "BIC" | "Mention_TVA" => "Devis et établissement",
        c if c.starts_with("Date") || c.starts_with("Validite") || c.starts_with("Echeance") || c.starts_with("Convention_") || c.starts_with("Repetition") || c.starts_with("Répétition") || c == "Today" || c == "J1__1Mois" || c == "Exercice" => "Dates",
        _ => "Autres",
    }
}

/// Modèle proposé au départ (à remplacer par votre propre texte).
pub const MODELE_DEFAUT: &str = r#"# Convention de mise à disposition
## Überlassungsvereinbarung

Entre **{Etablissement}**, ci-après « le propriétaire », et **{Asso}**, représentée par {Contact}, {Adresse_Complete}, ci-après « l'organisateur ».
Zwischen **{Etablissement}**, im Folgenden „Eigentümer“, und **{Asso}**, vertreten durch {Contact}, im Folgenden „Veranstalter“.

### 1. Objet / Gegenstand

Le propriétaire met à disposition de l'organisateur : **{Lieu}**, pour : {Motif}.
Der Eigentümer stellt dem Veranstalter **{Platz}** zur Verfügung, für: {Motif_Allemand}.

### 2. Dates / Termine

| Dates | Termine |
|---|---|
| {Dates} | {Dates_DE} |

### 3. Prix et paiement / Preis und Zahlung

- Prix total / Gesamtpreis : **{Prix} €** (devis / Angebot {Nb_Devis})
- Acompte non remboursable / nicht erstattbare Anzahlung : **{Acompte} €**, à régler à la signature / bei Unterzeichnung
- Reste à payer / Restbetrag : **{Reste_a_payer}**, à réception de la facture / nach Rechnungserhalt

### 4. Conditions / Bedingungen

1. L'organisateur respecte le règlement intérieur et les consignes de sécurité. / Der Veranstalter hält die Hausordnung und die Sicherheitsvorschriften ein.
2. Les locaux sont rendus dans l'état où ils ont été trouvés. / Die Räume werden im vorgefundenen Zustand zurückgegeben.
3. Toute annulation doit être signalée par écrit ; l'acompte reste acquis. / Jede Absage ist schriftlich mitzuteilen; die Anzahlung verfällt.

Fait à {Ville_Etablissement}, le {Date_Convention} / {Date_Convention_DE}

| Pour le propriétaire / Für den Eigentümer | Pour l'organisateur / Für den Veranstalter |
|---|---|
| {Etablissement} | {Asso} — {Contact} |
| Signature / Unterschrift : | Signature / Unterschrift : |
| {Signature_Image} |   |
"#;

/// Convertit un modèle Word (.docx) en Markdown : paragraphes, titres, gras, listes, tableaux ;
/// les champs de publipostage «Champ» deviennent {{Champ}}.
pub fn depuis_docx(chemin: &Path) -> Result<String, String> {
    let f = std::fs::File::open(chemin).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|_| "Ce fichier n'est pas un document Word .docx.".to_string())?;
    let mut xml = String::new();
    z.by_name("word/document.xml").map_err(|_| "document Word illisible".to_string())?.read_to_string(&mut xml).map_err(|e| e.to_string())?;
    depuis_xml(&xml)
}

fn depuis_xml(xml: &str) -> Result<String, String> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(xml);
    let mut out: Vec<String> = vec![];
    // paragraphe en cours
    let mut texte = String::new();
    let mut style = String::new();
    let mut liste = false;
    let mut run_gras = false;
    let mut dans_t = false;
    let mut dans_instr = false;
    let mut instr = String::new();
    // tableau en cours : lignes de cellules
    let mut tableau: Option<Vec<Vec<String>>> = None;
    let mut profondeur_tbl = 0;
    let mut cellule = String::new();
    let mut rpr_gras = false;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let nom = e.local_name();
                let nom = std::str::from_utf8(nom.as_ref()).unwrap_or("").to_string();
                let attr = |k: &str| {
                    e.attributes().flatten().find(|a| std::str::from_utf8(a.key.local_name().as_ref()).unwrap_or("") == k).map(|a| String::from_utf8_lossy(&a.value).to_string())
                };
                match nom.as_str() {
                    "tbl" => {
                        profondeur_tbl += 1;
                        if profondeur_tbl == 1 {
                            tableau = Some(vec![]);
                        }
                    }
                    "tr" if profondeur_tbl == 1 => {
                        if let Some(t) = tableau.as_mut() {
                            t.push(vec![]);
                        }
                    }
                    "tc" if profondeur_tbl == 1 => cellule.clear(),
                    "p" => {
                        texte.clear();
                        style.clear();
                        liste = false;
                    }
                    "pStyle" => style = attr("val").unwrap_or_default(),
                    "numPr" => liste = true,
                    "r" => {
                        run_gras = false;
                        rpr_gras = false;
                    }
                    "b" => {
                        let v = attr("val").unwrap_or_default();
                        rpr_gras = !(v == "0" || v == "false");
                    }
                    "t" => {
                        dans_t = true;
                        if rpr_gras && !run_gras {
                            texte.push_str("**");
                            run_gras = true;
                        }
                    }
                    "instrText" => dans_instr = true,
                    "fldSimple" => {
                        if let Some(i) = attr("instr") {
                            if let Some(n) = champ_fusion(&i) {
                                texte.push_str(&format!("{{{{{n}}}}}"));
                            }
                        }
                    }
                    "tab" => texte.push(' '),
                    "br" => texte.push(' '),
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                let s = t.unescape().map(|c| c.to_string()).unwrap_or_default();
                if dans_t {
                    texte.push_str(&s);
                } else if dans_instr {
                    instr.push_str(&s);
                }
            }
            Ok(Event::End(e)) => {
                let nom = std::str::from_utf8(e.local_name().as_ref()).unwrap_or("").to_string();
                match nom.as_str() {
                    "t" => dans_t = false,
                    "instrText" => {
                        dans_instr = false;
                        if let Some(n) = champ_fusion(&instr) {
                            texte.push_str(&format!("{{{{{n}}}}}"));
                        }
                        instr.clear();
                    }
                    "r" => {
                        if run_gras {
                            texte.push_str("**");
                            run_gras = false;
                        }
                    }
                    "p" => {
                        // le résultat affiché d'un champ complexe («Champ») double le repère : on le retire
                        let mut l = texte.replace("****", "").trim().to_string();
                        l = retire_resultats_champs(&l);
                        if profondeur_tbl >= 1 {
                            if !l.is_empty() {
                                if !cellule.is_empty() {
                                    cellule.push(' ');
                                }
                                cellule.push_str(&l);
                            }
                        } else if !l.is_empty() {
                            let s = style.to_lowercase();
                            let niveau = if s.contains("title") || s.contains("titre") && !s.contains('2') && !s.contains('3') || s.ends_with("heading1") || s == "titre1" {
                                "# "
                            } else if s.contains('2') && (s.contains("titre") || s.contains("heading")) {
                                "## "
                            } else if (s.contains("titre") || s.contains("heading")) && !s.is_empty() {
                                "### "
                            } else if liste {
                                "- "
                            } else {
                                ""
                            };
                            out.push(format!("{niveau}{}", if niveau.starts_with('#') { l.replace("**", "") } else { l }));
                            out.push(String::new());
                        }
                        texte.clear();
                    }
                    "tc" if profondeur_tbl == 1 => {
                        if let Some(t) = tableau.as_mut() {
                            if let Some(rang) = t.last_mut() {
                                rang.push(cellule.replace('|', "/"));
                            }
                        }
                    }
                    "tbl" => {
                        profondeur_tbl -= 1;
                        if profondeur_tbl == 0 {
                            if let Some(t) = tableau.take() {
                                let n = t.iter().map(|r| r.len()).max().unwrap_or(0);
                                if n > 0 {
                                    for (i, rang) in t.iter().enumerate() {
                                        let mut cs = rang.clone();
                                        cs.resize(n, String::new());
                                        out.push(format!("| {} |", cs.join(" | ")));
                                        if i == 0 {
                                            out.push(format!("|{}|", vec!["---"; n].join("|")));
                                        }
                                    }
                                    out.push(String::new());
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("document Word illisible : {e}")),
            _ => {}
        }
    }
    let md = out.join("\n").replace("\n\n\n", "\n\n");
    Ok(md.trim().to_string() + "\n")
}

fn champ_fusion(instr: &str) -> Option<String> {
    let t = instr.trim();
    let r = t.strip_prefix("MERGEFIELD").or_else(|| t.strip_prefix("mergefield"))?;
    let nom = r.trim().split_whitespace().next()?.trim_matches('"');
    (!nom.is_empty()).then(|| nom.to_string())
}

/// « {{Asso}}«Asso» » → « {{Asso}} » : Word garde la valeur affichée du champ après son code.
fn retire_resultats_champs(l: &str) -> String {
    let mut s = l.to_string();
    for n in reperes(l) {
        s = s.replace(&format!("{{{{{n}}}}}«{n}»"), &format!("{{{{{n}}}}}"));
        s = s.replace(&format!("{{{{{n}}}}}**«{n}»**"), &format!("{{{{{n}}}}}"));
    }
    s
}

/// Modèle de la convention intégrée : le texte enregistré, sinon le modèle proposé.
pub fn modele(params: &BTreeMap<String, String>) -> String {
    params.get("convention_md").filter(|m| !m.trim().is_empty()).cloned().unwrap_or_else(|| MODELE_DEFAUT.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_en_blocs() {
        let b = analyse("# Titre\n## Sous\n\nUn **mot** gras\nsuite.\n\n- a\n2. b\n> cité\n---\n\\newpage\n| A | B |\n|---|---|\n| 1 | **2** |\n");
        assert_eq!(b[0], Bloc::Titre(1, morceaux("Titre")));
        assert_eq!(b[1], Bloc::Titre(2, morceaux("Sous")));
        assert_eq!(b[2], Bloc::Para(vec![Morceau { texte: "Un ".into(), gras: false }, Morceau { texte: "mot".into(), gras: true }, Morceau { texte: " gras suite.".into(), gras: false }]));
        assert_eq!(b[3], Bloc::Puce("•".into(), morceaux("a")));
        assert_eq!(b[4], Bloc::Puce("2.".into(), morceaux("b")));
        assert_eq!(b[5], Bloc::Citation(morceaux("cité")));
        assert_eq!(b[6], Bloc::Ligne);
        assert_eq!(b[7], Bloc::SautPage);
        assert_eq!(analyse("<!-- justifier -->\nA\n<!-- aligner à gauche -->"), vec![Bloc::Justifie(true), Bloc::Para(morceaux("A")), Bloc::Justifie(false)]);
        let e = analyse("A\n\n\n\nB\n<br>\nC<br>D\n\\\\\nE");
        assert_eq!(e, vec![Bloc::Para(morceaux("A")), Bloc::Espace, Bloc::Espace, Bloc::Para(morceaux("B")), Bloc::Espace, Bloc::Para(morceaux("C")), Bloc::Para(morceaux("D")), Bloc::Espace, Bloc::Para(morceaux("E"))]);
        match &b[8] {
            Bloc::Tableau { lignes, entete } => {
                assert!(*entete);
                assert_eq!(lignes.len(), 2);
                assert_eq!(lignes[1][1], vec![Morceau { texte: "2".into(), gras: true }]);
            }
            x => panic!("{x:?}"),
        }
    }

    #[test]
    fn reperes_de_toutes_les_formes() {
        let mut v = BTreeMap::new();
        v.insert("Asso".to_string(), "Cie".to_string());
        v.insert("Prix".to_string(), "1 200 €".to_string());
        assert_eq!(remplit("{{Asso}} — {Prix} — «Asso» — {{Inconnu}}", &v), "Cie — 1 200 € — Cie — {Inconnu}");
        assert_eq!(reperes("{{Asso}} {Prix} «Asso» {pas valide} {Signature_Image}"), vec!["Asso", "Prix"]);
        assert_eq!(remplit("a {{Signature_Image}} b", &v), format!("a {MARQUE_SIGNATURE} b"));
        assert_eq!(remplit("ci-après « le propriétaire », «Asso»", &v), "ci-après « le propriétaire », Cie");
        assert!(reperes(MODELE_DEFAUT).contains(&"Acompte".to_string()));
    }

    #[test]
    fn word_vers_markdown() {
        let xml = r#"<w:document xmlns:w="w"><w:body>
<w:p><w:pPr><w:pStyle w:val="Titre1"/></w:pPr><w:r><w:t>CONVENTION</w:t></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">Entre </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>nous</w:t></w:r><w:r><w:t xml:space="preserve"> et </w:t></w:r>
<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> MERGEFIELD Asso </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>«Asso»</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>
<w:p><w:pPr><w:numPr/></w:pPr><w:r><w:t>Point</w:t></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:fldSimple w:instr=" MERGEFIELD Prix "><w:r><w:t>«Prix»</w:t></w:r></w:fldSimple></w:p></w:tc></w:tr></w:tbl>
</w:body></w:document>"#;
        let md = depuis_xml(xml).unwrap();
        assert!(md.contains("# CONVENTION"), "{md}");
        assert!(md.contains("Entre **nous** et {{Asso}}"), "{md}");
        assert!(!md.contains("«Asso»"), "{md}");
        assert!(md.contains("- Point"), "{md}");
        assert!(md.contains("| A | {{Prix}} |") && md.contains("|---|---|"), "{md}");
    }
}

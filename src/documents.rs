//! Factures et contrats : valeurs des modèles Word, création des fichiers Word / PDF.
//! Les fonctions lisent les données chargées (`Donnees`) ; les écritures dans la base sont faites à part,
//! pour ne pas bloquer la base pendant une conversion LibreOffice.

use crate::db::{Db, Devis, Facture};
use crate::docx;
use crate::metier::{safe_name, Donnees};
use crate::pricing::{self, euros};
use chrono::Datelike;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Montant comme dans les modèles Word d'origine : « 1200 », « 942,50 ».
pub fn nombre(x: f64) -> String {
    if (x - x.round()).abs() < 0.005 {
        format!("{}", x.round() as i64)
    } else {
        format!("{:.2}", x).replace('.', ",")
    }
}

/// Dossier de rangement par année : Documents/<Factures|Contrats>/<année>/
/// Bilan de la clôture de l'historique.
#[derive(Default, Debug)]
pub struct Cloture {
    pub acceptes: usize,
    pub payees: usize,
    pub creees: usize,
}

/// Clôture l'historique : tous les devis (sauf refusés / annulés) dont la location se termine
/// au plus tard `jusqu_au` (sans dates : date du devis) deviennent acceptés et entièrement payés.
/// Les factures émises sont marquées payées ; ce qui reste dû devient une facture payée
/// (totale « -T » s'il n'y avait aucune facture, sinon solde « -S »), datée du dernier jour de location.
pub fn cloture_historique(db: &Db, d: &Donnees, jusqu_au: chrono::NaiveDate) -> Result<Cloture, String> {
    let mut b = Cloture::default();
    for x in d.devis.iter().filter(|x| !matches!(x.statut.as_str(), "refuse" | "annule")) {
        let jour = x.dernier_jour().unwrap_or(x.date_devis);
        if jour > jusqu_au {
            continue;
        }
        if x.statut != "accepte" {
            db.set_devis_statut(x.id, "accepte", jour)?;
            b.acceptes += 1;
        }
        for f in d.factures.iter().filter(|f| f.devis_id == x.id && f.statut == "emise") {
            db.set_facture_statut(f.id, "payee", Some(f.date_facture.max(jour)))?;
            b.payees += 1;
        }
        let total = d.calc(x).total;
        let reste = crate::pricing::arrondi(total - d.facture_sum(x.id, None));
        if reste > 0.009 {
            let genre = if d.facture_sum(x.id, None) > 0.0 { "solde" } else { "totale" };
            db.insert_facture(&Facture {
                id: 0,
                numero: db.numero_facture_devis(&x.numero, genre),
                devis_id: x.id,
                genre: genre.into(),
                date_facture: jour,
                echeance: jour,
                montant: reste,
                statut: "payee".into(),
                date_paiement: Some(jour),
                notes: format!("Clôture de l'historique au {}", jusqu_au.format("%d/%m/%Y")),
                docx: None,
                pdf: None,
                titre: String::new(),
            })?;
            b.creees += 1;
        }
    }
    Ok(b)
}

/// Nom de fichier d'une facture (sans extension) : « Facture <n° facture> ».
/// Si une facture annulée porte déjà ce numéro (facture refaite), l'id est ajouté pour ne pas l'écraser.
pub fn nom_facture(d: &Donnees, f: &Facture) -> String {
    let doublon = d.factures.iter().any(|g| g.id != f.id && g.id < f.id && g.numero == f.numero && g.genre == f.genre);
    let suffixe = if doublon { format!(" ({})", f.id) } else { String::new() };
    format!("Facture {}{suffixe}", f.numero)
}

/// Dossier d'une location : « <documents>/<année>/<AAAA-MM-JJ> <Client> (<n° devis>) ».
/// Devis, convention et factures d'une même location sont rangés ensemble ;
/// l'année et la date sont celles du premier jour de location (sinon la date du devis).
pub fn dossier_location(d: &Donnees, x: &Devis) -> PathBuf {
    let jour = x.premier_jour().unwrap_or(x.date_devis);
    PathBuf::from(d.p("dossier_documents"))
        .join(jour.year().to_string())
        .join(format!("{} {} ({})", jour.format("%Y-%m-%d"), safe_name(&d.client_nom(x.client_id)), x.numero))
}

/// Chemin .docx utilisable d'un modèle (un .doc est converti une fois avec LibreOffice).
pub fn modele_docx(d: &Donnees, key: &str) -> Result<PathBuf, String> {
    let m = d.p(key);
    if m.trim().is_empty() {
        return Err("Aucun modèle Word choisi.".into());
    }
    let p = PathBuf::from(&m);
    if !p.exists() {
        return Err(format!("Modèle introuvable : {m}"));
    }
    docx::assure_docx(&p, &d.docs_dir("Modèles convertis"))
}

/// Valeurs des champs de fusion d'une convention.
pub fn valeurs_contrat(d: &Donnees, x: &Devis) -> BTreeMap<String, String> {
    let c = d.client(x.client_id).cloned().unwrap_or_default();
    let calc = d.calc(x);
    let m = d.motif(x.motif_code).cloned().unwrap_or_default();
    let (dates_fr, dates_de) = pricing::texte_dates(x);
    let today = d.today;
    let mut v = BTreeMap::new();
    let mut put = |k: &str, val: String| {
        v.insert(k.to_string(), val);
    };
    put("Nb_Devis", x.numero.clone());
    put("Date_Convention", pricing::date_longue_fr(today));
    put("Date_Convention_DE", pricing::date_longue_de(today));
    put("Associationent", c.nom.clone());
    put("Contact", c.contact.clone());
    put("Adresse", c.adresse.clone());
    put("Code_Postal", c.code_postal.clone());
    put("Ville", c.ville.clone());
    put("Pays", c.pays.clone());
    put("Adresse_Complete", c.adresse_complete());
    put("Email", c.email.clone());
    put("Telephone", c.telephone.clone());
    put("Prix", euros(calc.total));
    put("Acompte", euros(calc.acompte));
    put("Reste_a_payer", euros(calc.solde));
    put("Motif", m.fr.clone());
    put("Motif_Allemand", m.de.clone());
    // location en soirée (code 9) : précisé dans la convention
    let soiree = pricing::est_soiree(x);
    if soiree {
        put("Lieu", format!("{} (location en soirée)", calc.lieu_fr));
        put("Platz", format!("{} (Abendvermietung)", calc.lieu_de));
    } else {
        put("Lieu", calc.lieu_fr.clone());
        put("Platz", calc.lieu_de.clone());
    }
    put("Soiree", if soiree { "en soirée".into() } else { String::new() });
    put("Soiree_DE", if soiree { "am Abend".into() } else { String::new() });
    put("Formule", calc.titre_fr.clone());
    put("Formule_DE", calc.titre_de.clone());
    put("Dates", dates_fr);
    put("Dates_DE", dates_de);
    put("Date_Dernier_jour", x.dernier_jour().map(pricing::date_fr).unwrap_or_default());
    put("Date_Debut_Longue", x.premier_jour().map(pricing::date_longue_fr).unwrap_or_default());
    put("Date_Debut_Longue_DE", x.premier_jour().map(pricing::date_longue_de).unwrap_or_default());
    for (i, j) in x.jours.iter().enumerate() {
        put(&format!("Date_J{}", i + 1), pricing::date_fr(*j));
    }
    for (i, j) in x.repetitions.iter().enumerate() {
        put(&format!("Repetition_{}", i + 1), pricing::date_fr(*j));
    }
    put("Tapis", if x.tapis { "Tapis de danse".into() } else { String::new() });
    put("Date_Devis", pricing::date_fr(x.date_devis));
    put("Etablissement", d.etablissement());
    put("Ville_Etablissement", d.p("ville"));
    // Noms des colonnes de Suivi_Devis, tels que Word les nomme dans les modèles de publipostage
    // (Convention Type à modifier, Facture Accompte, Modèle factures).
    let conv = x.date_signature.unwrap_or(today);
    put("Devis_N", x.numero.clone());
    put("Client_", x.client_id.to_string());
    put("Asso", c.nom.clone());
    put("Adresse_", c.adresse.clone());
    put("Ville_", c.ville.clone());
    put("Prix", nombre(calc.total));
    put("Acompte", nombre(calc.acompte));
    put("Reste_à_payer", nombre(calc.solde));
    put("Motif1", m.fr.clone());
    put("Technique_", x.technicien.to_string());
    put("Tapis_De_Danse_", if x.tapis { "1".into() } else { "0".into() });
    put("Today", pricing::date_fr(today));
    put("Date_", pricing::date_fr(today));
    put("Convention_", pricing::date_fr(conv));
    put("Convention__1mois", pricing::date_fr(conv + chrono::Duration::days(d.regles.delai_paiement_jours)));
    if let Some(j1) = x.premier_jour() {
        put("Date_J", pricing::date_fr(j1));
        put("J1__1Mois", pricing::date_fr(j1 + chrono::Duration::days(d.regles.delai_paiement_jours)));
        put("Exercice", j1.year().to_string());
    }
    for i in x.jours.len()..7 {
        put(&format!("Date_J{}", i + 1), String::new());
    }
    for (i, j) in x.repetitions.iter().enumerate() {
        put(&format!("Répétition_{}", i + 1), pricing::date_fr(*j));
    }
    for i in x.repetitions.len()..3 {
        put(&format!("Répétition_{}", i + 1), String::new());
    }
    v
}

/// Valeurs d'une facture pour les modèles Word « Facture Accompte » / « Modèle factures ».
pub fn valeurs_facture(d: &Donnees, f: &Facture, x: &Devis) -> BTreeMap<String, String> {
    let mut v = valeurs_contrat(d, x);
    v.insert("Today".into(), pricing::date_fr(f.date_facture));
    v.insert("Convention_".into(), pricing::date_fr(f.date_facture));
    v.insert("Convention__1mois".into(), pricing::date_fr(f.echeance));
    v.insert("Numero_Facture".into(), f.numero.clone());
    v.insert(
        "Mention_Payee".into(),
        if f.statut == "payee" { format!("PAYÉE / BEZAHLT {}", f.date_paiement.map(pricing::date_fr).unwrap_or_default()).trim().to_string() } else { String::new() },
    );
    v.insert("Titulaire".into(), d.p("titulaire"));
    v.insert("Banque".into(), d.p("banque"));
    v.insert("IBAN".into(), d.p("iban"));
    v.insert("BIC".into(), d.p("bic"));
    if f.genre == "acompte" {
        v.insert("Acompte".into(), nombre(f.montant));
    } else {
        v.insert("Prix".into(), nombre(f.montant));
        v.insert("Reste_à_payer".into(), nombre(f.montant));
    }
    v
}

/// Montant d'une nouvelle facture d'un genre donné, ou la raison pour laquelle on ne peut pas la créer.
#[cfg(test)]
pub fn montant_facture(d: &Donnees, x: &Devis, genre: &str) -> Result<f64, String> {
    plan_facture(d, x, genre).map(|p| p.montant)
}

/// Ce que produira un clic sur « Facture d'acompte / de solde / totale ».
#[derive(Debug, Clone, PartialEq)]
pub struct PlanFacture {
    /// type réellement créé
    pub genre: String,
    pub montant: f64,
    /// acomptes émis mais pas payés, annulés et remplacés par cette facture
    pub annule: Vec<i64>,
    /// acomptes émis à marquer payés (facture créée « déjà payée »)
    pub payer: Vec<i64>,
}

/// Règles :
/// - acompte : une seule facture d'acompte ;
/// - solde ou totale **sans acompte payé** : facture totale du montant complet ; un acompte émis non payé est annulé ;
/// - solde ou totale **avec acompte payé** : facture de solde (total − acompte payé).
pub fn plan_facture(d: &Donnees, x: &Devis, genre: &str) -> Result<PlanFacture, String> {
    plan_facture_opt(d, x, genre, false)
}

/// `deja_paye` : tout est réglé (facture créée « payée ») ; un acompte émis compte alors comme payé
/// et sera marqué payé, au lieu d'être annulé.
pub fn plan_facture_opt(d: &Donnees, x: &Devis, genre: &str, deja_paye: bool) -> Result<PlanFacture, String> {
    let calc = d.calc(x);
    let acomptes: Vec<&Facture> = d.factures.iter().filter(|f| f.devis_id == x.id && f.genre == "acompte" && f.statut != "annulee").collect();
    let payer: Vec<i64> = if deja_paye { acomptes.iter().filter(|f| f.statut == "emise").map(|f| f.id).collect() } else { vec![] };
    let acompte_paye: f64 = acomptes.iter().filter(|f| f.statut == "payee" || payer.contains(&f.id)).map(|f| f.montant).sum();
    let plan = match genre {
        "acompte" => {
            if let Some(a) = acomptes.first() {
                return Err(format!("Acompte déjà facturé ({}).", euros(a.montant)));
            }
            PlanFacture { genre: "acompte".into(), montant: calc.acompte, annule: vec![], payer: vec![] }
        }
        "solde" | "totale" => {
            if acompte_paye > 0.0 {
                PlanFacture { genre: "solde".into(), montant: calc.total - acompte_paye, annule: vec![], payer }
            } else {
                let annule = acomptes.iter().filter(|f| f.statut == "emise").map(|f| f.id).collect();
                PlanFacture { genre: "totale".into(), montant: calc.total, annule, payer: vec![] }
            }
        }
        _ => return Err("Type de facture inconnu.".into()),
    };
    if plan.montant <= 0.01 {
        return Err("Rien à facturer (montant nul ou déjà facturé).".into());
    }
    // déjà facturé, sans compter les acomptes qui seront annulés
    let deja: f64 = d.factures.iter().filter(|f| f.devis_id == x.id && f.statut != "annulee" && !plan.annule.contains(&f.id)).map(|f| f.montant).sum();
    if deja + plan.montant > calc.total + 0.01 {
        return Err(format!("Déjà facturé {} sur {} : annulez une facture avant d'en créer une autre.", euros(deja), euros(calc.total)));
    }
    Ok(PlanFacture { montant: pricing::arrondi(plan.montant), ..plan })
}

/// Enregistre une nouvelle facture (sans ses fichiers). À appeler avec la base verrouillée.
pub fn enregistre_facture(db: &Db, d: &Donnees, x: &Devis, genre: &str) -> Result<Facture, String> {
    enregistre_facture_opt(db, d, x, genre, None)
}

/// `paye_le` : la facture est créée déjà payée à cette date (mention « PAYÉE » sur le document) ;
/// un acompte émis du même devis est alors marqué payé aussi.
pub fn enregistre_facture_opt(db: &Db, d: &Donnees, x: &Devis, genre: &str, paye_le: Option<chrono::NaiveDate>) -> Result<Facture, String> {
    db.ecrire()?;
    let plan = plan_facture_opt(d, x, genre, paye_le.is_some())?;
    for id in &plan.payer {
        db.set_facture_statut(*id, "payee", paye_le)?;
    }
    let montant = plan.montant;
    let genre = plan.genre.as_str();
    let mut notes = String::new();
    for id in &plan.annule {
        db.set_facture_statut(*id, "annulee", None)?;
        if let Some(a) = d.factures.iter().find(|f| f.id == *id) {
            notes = format!("Remplace l'acompte {} non payé (annulé).", a.numero);
        }
    }
    let mut f = Facture {
        id: 0,
        numero: db.numero_facture_devis(&x.numero, genre),
        devis_id: x.id,
        genre: genre.into(),
        date_facture: d.today,
        echeance: d.today + chrono::Duration::days(d.regles.delai_paiement_jours),
        montant,
        statut: if paye_le.is_some() { "payee".into() } else { "emise".into() },
        date_paiement: paye_le,
        notes,
        docx: None,
        pdf: None,
        titre: String::new(),
    };
    f.id = db.insert_facture(&f)?;
    Ok(f)
}

/// Facture au format du modèle Word (fichier .docx modifiable). `Ok(None)` : pas de modèle choisi.
pub fn export_facture_word(d: &Donnees, f: &Facture) -> Result<Option<PathBuf>, String> {
    export_facture_word_choix(d, f, None)
}

/// Un modèle Word existe-t-il pour ce type de facture ?
pub fn modele_facture_word(d: &Donnees, genre: &str) -> bool {
    !d.p(if genre == "acompte" { "modele_facture_acompte" } else { "modele_facture" }).trim().is_empty()
}

/// `word` : Some(true) = modèle Word, Some(false) = facture du logiciel, None = réglage de la Mise en page.
pub fn export_facture_word_choix(d: &Donnees, f: &Facture, word: Option<bool>) -> Result<Option<PathBuf>, String> {
    let x = d.devis_by_id(f.devis_id).ok_or("devis introuvable")?;
    let key = if f.genre == "acompte" { "modele_facture_acompte" } else { "modele_facture" };
    // « Mise en page des documents » : les factures peuvent ignorer le modèle Word (sauf choix contraire à la création)
    let veut_word = word.unwrap_or(d.p("factures_pdf_integre") != "1");
    if d.p(key).trim().is_empty() || !veut_word {
        return Ok(None);
    }
    let modele = modele_docx(d, key).map_err(|e| format!("Facture Word non créée : {e}"))?;
    let out = dossier_location(d, x).join(format!("{}.docx", nom_facture(d, f)));
    docx::genere(&modele, &out, &valeurs_facture(d, f, x)).map_err(|e| format!("Facture Word non créée : {e}"))?;
    Ok(Some(out))
}

/// PDF intégré (sans Word) d'une facture.
pub fn export_facture_pdf(d: &Donnees, f: &Facture) -> Result<PathBuf, String> {
    let x = d.devis_by_id(f.devis_id).ok_or("devis introuvable")?;
    let client = d.client(x.client_id).ok_or("client introuvable")?;
    let calc = d.calc(x);
    let deja = if f.genre == "solde" {
        d.factures.iter().filter(|y| y.devis_id == x.id && y.genre == "acompte" && y.statut != "annulee" && y.id != f.id).map(|y| y.montant).sum()
    } else {
        0.0
    };
    let out = dossier_location(d, x).join(format!("{}.pdf", nom_facture(d, f)));
    if crate::facture_md::active(d) {
        let texte = crate::convention::remplit(&crate::facture_md::modele(d), &crate::facture_md::valeurs(d, f, x));
        crate::pdf::facture_md_pdf(&out, &d.entete(), f, x, client, &calc, deja, &crate::convention::analyse(&texte))?;
    } else {
        crate::pdf::facture_pdf(&out, &d.entete(), f, x, client, d.motif(x.motif_code), &calc, deja)?;
    }
    Ok(out)
}

/// Crée (ou recrée) les fichiers d'une facture : le Word depuis le modèle, puis le PDF (converti depuis le Word,
/// ou PDF intégré si pas de modèle / pas de LibreOffice). Renvoie (Word, PDF, remarques).
pub fn fichiers_facture(d: &Donnees, f: &Facture) -> Result<(Option<PathBuf>, PathBuf, Vec<String>), String> {
    fichiers_facture_choix(d, f, None)
}

pub fn fichiers_facture_choix(d: &Donnees, f: &Facture, word: Option<bool>) -> Result<(Option<PathBuf>, PathBuf, Vec<String>), String> {
    let mut notes = vec![];
    let word = match export_facture_word_choix(d, f, word) {
        Ok(w) => w,
        Err(e) => {
            notes.push(e);
            None
        }
    };
    let pdf = match word.as_ref().map(|w| docx::vers_pdf(w)) {
        Some(Ok(p)) => p,
        _ => export_facture_pdf(d, f)?,
    };
    Ok((word, pdf, notes))
}

/// PDF à jour d'un document : s'il a été modifié dans Word depuis (fichier renvoyé), le PDF est refait.
pub fn pdf_a_jour(docx_path: Option<&str>, pdf_path: Option<&str>) -> Result<Option<PathBuf>, String> {
    // convention intégrée : le fichier est déjà le PDF
    if let Some(p) = docx_path.map(PathBuf::from).filter(|p| p.extension().map(|e| e.eq_ignore_ascii_case("pdf")).unwrap_or(false)) {
        return Ok(p.exists().then_some(p));
    }
    let pdf = pdf_path.map(PathBuf::from).filter(|p| p.exists());
    let Some(w) = docx_path.map(PathBuf::from).filter(|p| p.exists()) else { return Ok(pdf) };
    let mtime = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let perime = match &pdf {
        None => true,
        Some(p) => mtime(&w) > mtime(p),
    };
    if perime {
        return docx::vers_pdf(&w).map(Some);
    }
    Ok(pdf)
}

/// Formulaire de convention : modèle, champs trouvés dans le modèle, valeurs proposées.
pub struct PrepaContrat {
    pub modele: String,
    pub champs_modele: Vec<String>,
    pub valeurs: BTreeMap<String, String>,
    pub erreur_modele: Option<String>,
}

/// Vrai si les conventions sont faites avec le texte intégré (Markdown) plutôt qu'avec le modèle Word.
pub fn convention_integree(d: &Donnees) -> bool {
    d.p("convention_integree") == "1"
}

pub fn titre_convention(d: &Donnees) -> String {
    let t = d.p("convention_titre");
    if t.trim().is_empty() { "Convention / Vereinbarung".into() } else { t.trim().to_string() }
}

/// `texte` : convention en Markdown (vrai) ou modèle Word (faux).
pub fn prepare_contrat_mode(d: &Donnees, x: &Devis, texte: bool) -> PrepaContrat {
    if texte {
        let champs = crate::convention::reperes(&crate::convention::modele(&d.params));
        let mut valeurs = valeurs_contrat(d, x);
        for c in &champs {
            valeurs.entry(c.clone()).or_default();
        }
        return PrepaContrat { modele: "Convention intégrée (texte)".into(), champs_modele: champs, valeurs, erreur_modele: None };
    }
    let modele = d.p("modele_contrat");
    let (champs, erreur_modele) = match modele_docx(d, "modele_contrat").and_then(|p| docx::champs_du_modele(&p)) {
        Ok(c) => (c, None),
        Err(e) => (vec![], (!modele.trim().is_empty()).then_some(e)),
    };
    let mut valeurs = valeurs_contrat(d, x);
    let connus: std::collections::HashSet<String> = valeurs.keys().map(|k| docx::norm(k)).collect();
    for c in &champs {
        if !connus.contains(&docx::norm(c)) {
            valeurs.insert(c.clone(), String::new());
        }
    }
    PrepaContrat { modele, champs_modele: champs, valeurs, erreur_modele }
}

/// Résultat de la génération d'une convention.
pub struct ContratCree {
    pub word: PathBuf,
    pub pdf: Option<PathBuf>,
    pub message: String,
    pub erreur_pdf: Option<String>,
}

/// Crée la convention Word (et le PDF si demandé) depuis le modèle. L'enregistrement en base se fait à part.
pub fn genere_contrat_mode(d: &Donnees, x: &Devis, valeurs: &BTreeMap<String, String>, pdf: bool, texte: bool) -> Result<ContratCree, String> {
    if texte {
        return convention_integree_pdf(d, x, valeurs);
    }
    let modele = d.p("modele_contrat");
    if modele.trim().is_empty() {
        return Err("Choisissez d'abord le modèle Word de la convention.".into());
    }
    let out = dossier_location(d, x).join(format!("Convention {}.docx", x.numero));
    let src = docx::assure_docx(Path::new(&modele), &d.docs_dir("Modèles convertis"))?;
    let rap = docx::genere(&src, &out, valeurs)?;
    let mut message = format!("Convention créée ({} champ(s) remplis)", rap.remplis.values().sum::<usize>());
    if !rap.inconnus.is_empty() {
        message.push_str(&format!(" — sans valeur : {}", rap.inconnus.keys().cloned().collect::<Vec<_>>().join(", ")));
    }
    let (pdf, erreur_pdf) = if pdf {
        match docx::vers_pdf(&out) {
            Ok(p) => (Some(p), None),
            Err(e) => (None, Some(e)),
        }
    } else {
        (None, None)
    };
    Ok(ContratCree { word: out, pdf, message, erreur_pdf })
}

/// Convention intégrée : texte Markdown rempli puis mis en page avec la trame, directement en PDF.
pub fn convention_integree_pdf(d: &Donnees, x: &Devis, valeurs: &BTreeMap<String, String>) -> Result<ContratCree, String> {
    let client = d.client(x.client_id).ok_or("client introuvable")?;
    let texte = crate::convention::remplit(&crate::convention::modele(&d.params), valeurs);
    let manquants = crate::convention::reperes(&texte);
    let out = dossier_location(d, x).join(format!("Convention {}.pdf", x.numero));
    crate::pdf::convention_pdf(
        &out,
        &d.entete(),
        &titre_convention(d),
        &x.numero,
        d.today,
        client,
        &crate::convention::analyse(&texte),
        d.p("convention_adresses") == "1",
    )?;
    let mut message = "Convention créée en PDF".to_string();
    if !manquants.is_empty() {
        message.push_str(&format!(" — repères inconnus : {}", manquants.join(", ")));
    }
    Ok(ContratCree { word: out.clone(), pdf: Some(out), message, erreur_pdf: None })
}

/// Vrai si l'octet de tête est celui d'un fichier Word .docx (archive zip).
pub fn ressemble_docx(octets: &[u8]) -> bool {
    octets.starts_with(b"PK\x03\x04")
}

/// Vrai si le fichier ressemble à un ancien Word .doc (format OLE).
pub fn ressemble_doc(octets: &[u8]) -> bool {
    octets.starts_with(&[0xD0, 0xCF, 0x11, 0xE0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Client;

    fn donnees() -> (Db, Donnees, Devis) {
        let mut db = Db::memory().unwrap();
        db.save_client(&Client { nom: "Cie Test".into(), ..Default::default() }).unwrap();
        let today = chrono::Local::now().date_naive();
        let mut x = Devis::nouveau(today);
        x.client_id = 10;
        x.motif_code = Some(101);
        x.studio = 1.0;
        x.numero = pricing::numero_devis(1, today, 10);
        x.jours = vec![today + chrono::Duration::days(20)];
        let d = Donnees::charge(&db).unwrap();
        x.total = d.calc(&x).total;
        x.id = db.save_devis(&x).unwrap();
        let d = Donnees::charge(&db).unwrap();
        (db, d, x)
    }

    #[test]
    fn facture_en_texte() {
        let (mut db, _, x) = donnees();
        db.role = Some(crate::comptes::Role::Admin);
        db.set_param("facture_md_active", "1").unwrap();
        db.set_param("facture_md", "Facture {Numero_Facture} — échéance {Echeance}\n\n{Tableau_Facture}\n\nIBAN : {IBAN}\n").unwrap();
        let d = Donnees::charge(&db).unwrap();
        let f = enregistre_facture(&db, &d, &x, "acompte").unwrap();
        let d = Donnees::charge(&db).unwrap();
        let p = export_facture_pdf(&d, &f).unwrap();
        let b = std::fs::read(&p).unwrap();
        assert!(b.starts_with(b"%PDF"));
        let v = crate::facture_md::valeurs(&d, &f, &x);
        assert_eq!(v["Numero_Facture"], f.numero);
        assert!(v["Montant_Facture"].contains('€') && v.contains_key("Echeance_DE"));
        let t = crate::convention::remplit(&crate::facture_md::modele(&d), &v);
        assert!(t.contains(crate::convention::MARQUE_TABLEAU) && !t.contains("{Tableau_Facture}"));
    }

    #[test]
    fn cloture_de_l_historique() {
        let (mut db, d, x) = donnees();
        db.role = Some(crate::comptes::Role::Admin);
        let fin = x.dernier_jour().unwrap();
        // un acompte émis, puis clôture : avant la location rien ne bouge, après tout est payé
        let total = d.calc(&x).total;
        db.insert_facture(&Facture { id: 0, numero: format!("{}-A", x.numero), devis_id: x.id, genre: "acompte".into(), date_facture: x.date_devis, echeance: x.date_devis, montant: 100.0, statut: "emise".into(), date_paiement: None, notes: String::new(), docx: None, pdf: None, titre: String::new() }).unwrap();
        let d = Donnees::charge(&db).unwrap();
        let b = cloture_historique(&db, &d, fin - chrono::Duration::days(1)).unwrap();
        assert_eq!((b.acceptes, b.payees, b.creees), (0, 0, 0));
        let b = cloture_historique(&db, &d, fin).unwrap();
        assert_eq!((b.acceptes, b.payees, b.creees), (1, 1, 1));
        let d = Donnees::charge(&db).unwrap();
        assert_eq!(d.devis_by_id(x.id).unwrap().statut, "accepte");
        let fs: Vec<_> = d.factures.iter().filter(|f| f.devis_id == x.id).collect();
        assert!(fs.iter().all(|f| f.statut == "payee"));
        let solde = fs.iter().find(|f| f.genre == "solde").unwrap();
        assert_eq!(solde.numero, format!("{}-S", x.numero));
        assert!((d.paye_sum(x.id) - total).abs() < 0.01);
        // une deuxième clôture ne change plus rien
        let b = cloture_historique(&db, &d, fin).unwrap();
        assert_eq!((b.acceptes, b.payees, b.creees), (0, 0, 0));
    }

    #[test]
    fn deux_grilles_de_tarifs() {
        let (mut db, d, x) = donnees();
        let avant = d.calc(&x).total;
        db.role = Some(crate::comptes::Role::Admin);
        db.copie_tarifs_vers_futurs().unwrap();
        let t = db.tarifs_futurs().unwrap().into_iter().find(|t| t.categorie == "studio" && t.code == 1.0).unwrap();
        db.save_tarif_grille(&crate::db::Tarif { prix: t.prix + 200.0, ..t }, true).unwrap();
        // date de passage après la location : tarifs actuels
        db.set_param("tarifs_futurs_des", &(x.jours[0] + chrono::Duration::days(1)).format("%Y-%m-%d").to_string()).unwrap();
        let d = Donnees::charge(&db).unwrap();
        assert!(!d.nouveaux_tarifs(&x));
        assert_eq!(d.calc(&x).total, avant);
        // le jour de la location : nouveaux tarifs
        db.set_param("tarifs_futurs_des", &x.jours[0].format("%Y-%m-%d").to_string()).unwrap();
        let d = Donnees::charge(&db).unwrap();
        assert!(d.nouveaux_tarifs(&x));
        assert_eq!(d.calc(&x).total, avant + 200.0);
        // bascule : la nouvelle grille devient la grille actuelle
        db.bascule_tarifs_futurs().unwrap();
        let d = Donnees::charge(&db).unwrap();
        assert!(d.tarifs_futurs.is_empty() && d.tarifs_des.is_none());
        assert_eq!(d.calc(&x).total, avant + 200.0);
    }

    #[test]
    fn convention_en_soiree() {
        let (_db, d, mut x) = donnees();
        let v = valeurs_contrat(&d, &x);
        assert!(!v["Lieu"].contains("soirée") && v["Soiree"].is_empty());
        x.studio = 9.0;
        let v = valeurs_contrat(&d, &x);
        assert!(v["Lieu"].ends_with("(location en soirée)"), "{}", v["Lieu"]);
        assert!(v["Platz"].ends_with("(Abendvermietung)"));
        assert_eq!(v["Soiree"], "en soirée");
    }

    #[test]
    fn montants_des_factures() {
        let (db, d, x) = donnees();
        assert_eq!(montant_facture(&d, &x, "acompte").unwrap(), 300.0);
        let f = enregistre_facture(&db, &d, &x, "acompte").unwrap();
        assert_eq!(f.montant, 300.0);
        let d = Donnees::charge(&db).unwrap();
        assert!(montant_facture(&d, &x, "acompte").unwrap_err().contains("déjà facturé"));
        // acompte émis mais pas payé : « solde » et « totale » donnent une facture totale qui remplace l'acompte
        let p = plan_facture(&d, &x, "solde").unwrap();
        assert_eq!((p.genre.as_str(), p.montant, p.annule.clone()), ("totale", 1200.0, vec![f.id]));
        assert_eq!(plan_facture(&d, &x, "totale").unwrap(), p);
        // acompte payé : « solde » et « totale » donnent le solde
        db.set_facture_statut(f.id, "payee", Some(x.date_devis)).unwrap();
        let d = Donnees::charge(&db).unwrap();
        let p = plan_facture(&d, &x, "totale").unwrap();
        assert_eq!((p.genre.as_str(), p.montant), ("solde", 900.0));
        let s = enregistre_facture(&db, &d, &x, "solde").unwrap();
        assert_eq!(s.numero, format!("{}-S", x.numero));
        let d = Donnees::charge(&db).unwrap();
        assert!(montant_facture(&d, &x, "solde").is_err(), "tout est facturé");
    }

    #[test]
    fn solde_cree_deja_paye() {
        let (db, d, x) = donnees();
        let a = enregistre_facture(&db, &d, &x, "acompte").unwrap();
        let d = Donnees::charge(&db).unwrap();
        // tout est réglé : solde (pas totale), acompte marqué payé, mention payée
        let jour = x.date_devis;
        let s = enregistre_facture_opt(&db, &d, &x, "solde", Some(jour)).unwrap();
        assert_eq!((s.genre.as_str(), s.montant, s.statut.as_str(), s.date_paiement), ("solde", 900.0, "payee", Some(jour)));
        let d = Donnees::charge(&db).unwrap();
        assert_eq!(d.factures.iter().find(|f| f.id == a.id).unwrap().statut, "payee");
        assert!(valeurs_facture(&d, &s, &x)["Mention_Payee"].starts_with("PAYÉE"));
    }

    #[test]
    fn totale_remplace_l_acompte_non_paye() {
        let (db, d, x) = donnees();
        let a = enregistre_facture(&db, &d, &x, "acompte").unwrap();
        let d = Donnees::charge(&db).unwrap();
        let t = enregistre_facture(&db, &d, &x, "solde").unwrap();
        assert_eq!((t.genre.as_str(), t.montant), ("totale", 1200.0));
        assert_eq!(t.numero, format!("{}-T", x.numero));
        assert!(t.notes.contains(&a.numero));
        let d = Donnees::charge(&db).unwrap();
        assert_eq!(d.factures.iter().find(|f| f.id == a.id).unwrap().statut, "annulee");
        assert!(montant_facture(&d, &x, "totale").is_err(), "tout est facturé");
    }

    #[test]
    fn facture_pdf_sans_modele() {
        let (db, d, x) = donnees();
        let f = enregistre_facture(&db, &d, &x, "totale").unwrap();
        let mut d = Donnees::charge(&db).unwrap();
        let dir = std::env::temp_dir().join(format!("gl-docs-{}", std::process::id()));
        d.params.insert("dossier_documents".into(), dir.to_string_lossy().to_string());
        d.params.insert("modele_facture".into(), String::new());
        let (word, pdf, _) = fichiers_facture(&d, &f).unwrap();
        assert!(word.is_none());
        assert!(pdf.exists());
        // rangée dans le dossier de la location : <année>/<date> <client> (<n° devis>)/Facture <n°>.pdf
        let jour = x.premier_jour().unwrap_or(x.date_devis);
        let attendu = dir.join(jour.format("%Y").to_string()).join(format!("{} {} ({})", jour.format("%Y-%m-%d"), safe_name(&d.client_nom(x.client_id)), x.numero)).join(format!("Facture {}.pdf", f.numero));
        assert_eq!(pdf, attendu, "facture totale : Facture <n° devis>.pdf");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn nombres_des_modeles() {
        assert_eq!(nombre(1200.0), "1200");
        assert_eq!(nombre(942.5), "942,50");
    }
}

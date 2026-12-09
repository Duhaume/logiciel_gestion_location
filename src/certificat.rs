//! Certificat administratif (report ou annulation d'une location, ou autre situation) :
//! texte Markdown rempli avec les données du devis, mis en page avec la trame des factures.

use crate::db::{Db, Devis, Document};
use crate::documents;
use crate::metier::Donnees;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const TYPES: [(&str, &str); 3] = [("report", "Report"), ("annulation", "Annulation"), ("autre", "Autre")];

pub fn type_valide(t: &str) -> &'static str {
    TYPES.iter().find(|(k, _)| *k == t).map(|(k, _)| *k).unwrap_or("autre")
}

pub const REPORT: &str = r#"Je soussigné(e), ordonnateur de **{Etablissement}**, certifie que la mise à disposition de **{Lieu}** à **{Asso}**, représentée par {Contact}, objet du devis n° {Nb_Devis}, initialement prévue le(s) **{Dates_Initiales}**, est reportée au(x) **{Dates}**.

Les sommes déjà encaissées ({Montant_Encaisse} €) restent acquises et sont reportées sur la nouvelle date.

Facture(s) annulée(s) : {Factures_Annulees}.

Motif du report :

Fait à {Ville_Etablissement}, le {Date_Certificat}

| | L'ordonnateur |
|---|---|
| | {Signature_Image} |
| | ______________________ |
"#;

pub const ANNULATION: &str = r#"Je soussigné(e), ordonnateur de **{Etablissement}**, certifie que la mise à disposition de **{Lieu}** à **{Asso}**, représentée par {Contact}, objet du devis n° {Nb_Devis}, prévue le(s) **{Dates}**, est annulée.

Conformément à la convention, l'acompte encaissé ({Montant_Encaisse} €) reste acquis à l'établissement et n'est pas remboursé.

Facture(s) annulée(s) : {Factures_Annulees}.

Motif de l'annulation :

Fait à {Ville_Etablissement}, le {Date_Certificat}

| | L'ordonnateur |
|---|---|
| | {Signature_Image} |
| | ______________________ |
"#;

pub const AUTRE: &str = r#"Je soussigné(e), ordonnateur de **{Etablissement}**, certifie que, concernant la mise à disposition de **{Lieu}** à **{Asso}** (devis n° {Nb_Devis}, le(s) {Dates}) :

…

Fait à {Ville_Etablissement}, le {Date_Certificat}

| | L'ordonnateur |
|---|---|
| | {Signature_Image} |
| | ______________________ |
"#;

/// Modèle d'un type : celui enregistré dans les paramètres, sinon le texte proposé.
pub fn modele(d: &Donnees, t: &str) -> String {
    let enregistre = d.p(&format!("certificat_{}_md", type_valide(t)));
    if !enregistre.trim().is_empty() {
        return enregistre;
    }
    match type_valide(t) {
        "report" => REPORT,
        "annulation" => ANNULATION,
        _ => AUTRE,
    }
    .to_string()
}

/// Champs du certificat : ceux de la convention, plus dates d'origine, factures annulées et sommes encaissées.
pub fn valeurs(db: &Db, d: &Donnees, x: &Devis) -> BTreeMap<String, String> {
    let mut v = documents::valeurs_contrat(d, x);
    let initiales = db.dates_initiales(x.id);
    v.insert("Dates_Initiales".into(), if initiales.is_empty() { v.get("Dates").cloned().unwrap_or_default() } else { initiales });
    let annulees: Vec<String> = d
        .factures
        .iter()
        .filter(|f| f.devis_id == x.id && f.statut == "annulee")
        .map(|f| format!("n° {} ({}, {} €{})", f.numero, crate::metier::genre_facture(&f.genre).to_lowercase(), nombre(f.montant), if f.titre.is_empty() { String::new() } else { format!(", titre {}", f.titre) }))
        .collect();
    v.insert("Factures_Annulees".into(), if annulees.is_empty() { "aucune".into() } else { annulees.join(" ; ") });
    v.insert("Montant_Encaisse".into(), nombre(d.paye_sum(x.id)));
    v.insert("Acompte_Paye".into(), nombre(d.factures.iter().filter(|f| f.devis_id == x.id && f.genre == "acompte" && f.statut == "payee").map(|f| f.montant).sum()));
    v.insert("Date_Certificat".into(), crate::pricing::date_fr(d.today));
    v
}

fn nombre(x: f64) -> String {
    crate::web::euros(x).replace('€', "").trim().to_string()
}

/// Crée le PDF du certificat dans le dossier de la location et le rattache au devis.
pub fn cree(db: &Db, d: &Donnees, x: &Devis, texte_md: &str) -> Result<PathBuf, String> {
    let client = d.client(x.client_id).ok_or("client introuvable")?;
    let texte = crate::convention::remplit(texte_md, &valeurs(db, d, x));
    let dossier = documents::dossier_location(d, x);
    let base = format!("Certificat administratif {} {}", x.numero, d.today.format("%Y-%m-%d"));
    let mut out = dossier.join(format!("{base}.pdf"));
    let mut i = 2;
    while out.exists() {
        out = dossier.join(format!("{base} ({i}).pdf"));
        i += 1;
    }
    crate::pdf::convention_pdf(&out, &d.entete(), "Certificat administratif", &x.numero, d.today, client, &crate::convention::analyse(&texte), false)?;
    db.insert_document(&Document { id: 0, devis_id: Some(x.id), numero: x.numero.clone(), genre: "autre".into(), fichier: out.to_string_lossy().to_string(), jour: Some(d.today) })?;
    Ok(out)
}

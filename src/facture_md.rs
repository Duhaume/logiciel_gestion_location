//! Facture en texte (Markdown) : même principe que la convention intégrée. Le texte est rempli avec les
//! données de la facture et mis en page avec la trame ; {Tableau_Facture} place le tableau des lignes et le montant à payer.

use crate::db::{Devis, Facture};
use crate::documents;
use crate::metier::Donnees;
use crate::pricing;
use std::collections::BTreeMap;

pub const MODELE_DEFAUT: &str = r#"**Date / Datum :** {Date_Facture}  
**Devis / Angebot :** {Nb_Devis}  
**Échéance / Fällig am :** {Echeance} / {Echeance_DE}  
**Objet / Betreff :** {Formule} — {Motif}  
**Dates / Datum :** {Dates}

{Tableau_Facture}

### Règlement / Zahlung

Merci de régler **{Montant_Facture}** avant le {Echeance} par virement, en indiquant le n° {Numero_Facture}.
Bitte überweisen Sie **{Montant_Facture}** bis {Echeance_DE} unter Angabe der Nummer {Numero_Facture}.

Titulaire / Kontoinhaber : {Titulaire}  
Banque / Bank : {Banque}  
IBAN : {IBAN} · BIC : {BIC}

{Mention_TVA}
"#;

/// Le texte est-il utilisé pour les factures du logiciel ?
pub fn active(d: &Donnees) -> bool {
    d.p("facture_md_active") == "1"
}

pub fn modele(d: &Donnees) -> String {
    let m = d.p("facture_md");
    if m.trim().is_empty() { MODELE_DEFAUT.to_string() } else { m }
}

/// Champs d'une facture : ceux du modèle Word des factures, plus échéance, montants, banque…
pub fn valeurs(d: &Donnees, f: &Facture, x: &Devis) -> BTreeMap<String, String> {
    let mut v = documents::valeurs_facture(d, f, x);
    v.insert("Type_Facture".into(), crate::metier::genre_facture(&f.genre).to_string());
    v.insert("Date_Facture".into(), pricing::date_fr(f.date_facture));
    v.insert("Echeance".into(), pricing::date_fr(f.echeance));
    v.insert("Echeance_DE".into(), pricing::date_de(f.echeance));
    v.insert("Montant_Facture".into(), pricing::euros(f.montant));
    v.insert("Total_Devis".into(), pricing::euros(d.calc(x).total));
    v.insert("Titulaire".into(), d.p("titulaire"));
    v.insert("Banque".into(), d.p("banque"));
    v.insert("IBAN".into(), d.p("iban"));
    v.insert("BIC".into(), d.p("bic"));
    v.insert("Mention_TVA".into(), d.p("tva"));
    v
}

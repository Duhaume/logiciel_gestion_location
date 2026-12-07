//! Calcul du devis — règles reprises de la feuille CréaDevis (voir MECHANICS.md).

use crate::db::{Devis, Tarif};
use chrono::{Datelike, NaiveDate};

/// Paramètres de calcul modifiables (valeurs d'origine : Tarifs / CréaDevis).
#[derive(Clone, Debug)]
pub struct Regles {
    pub prix_tapis: f64,          // Tarifs!I2 = 200
    pub surtaxe_unite: f64,       // CréaDevis!D9 = C9*100
    pub remise_unite: f64,        // CréaDevis!D13 = C13*100
    pub acompte_pct: f64,         // Suivi_Devis!I = Prix/4 → 25 %
    pub validite_mois: u32,       // « Devis Valide 3 mois »
    pub delai_paiement_jours: i64, // Suivi_Devis!BA = Convention + 30
    /// Nom du lieu loué, utilisé dans les intitulés (« Location … », « Foyer … ») — Paramètres.
    pub nom_lieu: String,
}

/// Nom du lieu tant qu'il n'est pas réglé dans Paramètres.
pub const NOM_LIEU_DEFAUT: &str = "Salle";

impl Default for Regles {
    fn default() -> Self {
        Regles {
            prix_tapis: 200.0,
            surtaxe_unite: 100.0,
            remise_unite: 100.0,
            acompte_pct: 25.0,
            validite_mois: 3,
            delai_paiement_jours: 30,
            nom_lieu: NOM_LIEU_DEFAUT.into(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct LigneCalc {
    pub fr: String,
    pub de: String,
    pub detail: String,
    pub montant: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Calcul {
    pub lignes: Vec<LigneCalc>,
    pub forfait: f64, // SUM(D7:D12) - D13
    pub extras: f64,
    pub total: f64,
    pub acompte: f64,
    pub solde: f64,
    pub titre_fr: String,
    pub titre_de: String,
    pub lieu_fr: String,
    pub lieu_de: String,
}

pub fn prix_tarif(tarifs: &[Tarif], cat: &str, code: f64) -> f64 {
    tarifs
        .iter()
        .find(|t| t.categorie == cat && (t.code - code).abs() < 1e-6)
        .map(|t| t.prix)
        .unwrap_or(0.0)
}

pub fn libelle_tarif(tarifs: &[Tarif], cat: &str, code: f64) -> String {
    tarifs
        .iter()
        .find(|t| t.categorie == cat && (t.code - code).abs() < 1e-6)
        .map(|t| t.libelle.clone())
        .unwrap_or_default()
}

/// Intitulé de la ligne principale (CréaDevis!T15 / T16), avec le nom du lieu réglé dans Paramètres.
pub fn titre(d: &Devis, nom: &str) -> (String, String) {
    let n = nom.trim();
    if d.studio > 0.0 {
        if (d.studio - 9.0).abs() < 1e-6 {
            (format!("Location Soirée {n}"), format!("{n} Abend Vermietung"))
        } else {
            (format!("Location {n}"), format!("{n} Vermietung"))
        }
    } else if d.foyer > 0.0 {
        (format!("Location Foyer {n}"), format!("{n} Foyer Vermietung"))
    } else if d.reunion > 0.0 {
        (format!("Location Salle de réunion {n}"), format!("{n} Besprechungsraum Vermietung"))
    } else {
        (format!("Location {n}"), format!("{n} Vermietung"))
    }
}

/// Vrai pour une location de la salle principale en soirée (code 9).
pub fn est_soiree(d: &Devis) -> bool {
    (d.studio - 9.0).abs() < 1e-6
}

/// Lieu / Platz (Suivi_Devis!AP / AQ), avec le nom du lieu réglé dans Paramètres.
pub fn lieu(d: &Devis, nom: &str) -> (String, String) {
    let n = nom.trim();
    let reu = d.reunion > 0.0;
    if d.studio > 0.0 {
        if reu {
            (format!("{n} + Salle de réunion"), format!("{n} + Besprechungsraum"))
        } else {
            (n.to_string(), n.to_string())
        }
    } else if d.foyer > 0.0 {
        if reu {
            (format!("Foyer {n} + Salle de réunion"), format!("{n} Foyer + Besprechungsraum"))
        } else {
            (format!("Foyer {n}"), format!("{n} Foyer"))
        }
    } else {
        (format!("Salle de réunion {n}"), format!("{n} Besprechungsraum"))
    }
}

pub fn calcule(d: &Devis, tarifs: &[Tarif], r: &Regles) -> Calcul {
    let mut c = Calcul::default();
    fn push_l(v: &mut Vec<LigneCalc>, fr: &str, de: &str, detail: String, m: f64) {
        v.push(LigneCalc { fr: fr.into(), de: de.into(), detail, montant: m });
    }
    macro_rules! push {
        ($($a:expr),*) => { push_l(&mut c.lignes, $($a),*) };
    }
    if d.studio > 0.0 {
        let p = prix_tarif(tarifs, "studio", d.studio);
        push!("Salle principale", "Hauptsaal", libelle_tarif(tarifs, "studio", d.studio), p);
    }
    if d.foyer > 0.0 {
        let p = prix_tarif(tarifs, "foyer", d.foyer);
        push!("Foyer", "Foyer", libelle_tarif(tarifs, "foyer", d.foyer), p);
    }
    if d.surtaxe > 0 {
        push!("Surtaxe", "Zuschlag", format!("{} × {}", d.surtaxe, euros(r.surtaxe_unite)), d.surtaxe as f64 * r.surtaxe_unite);
    }
    if d.reunion > 0.0 {
        let p = prix_tarif(tarifs, "reunion", d.reunion);
        push!("Salle de réunion", "Besprechungsraum", libelle_tarif(tarifs, "reunion", d.reunion), p);
    }
    if d.tapis {
        push!("Tapis de danse", "Tanzteppich", "installation incluse".into(), r.prix_tapis);
    }
    if d.technicien > 0 {
        let p = prix_tarif(tarifs, "technicien", d.technicien as f64);
        push!("Technicien", "Techniker", libelle_tarif(tarifs, "technicien", d.technicien as f64), p);
    }
    let brut: f64 = c.lignes.iter().map(|l| l.montant).sum();
    let remise = d.remise as f64 * r.remise_unite;
    if d.remise > 0 {
        push!("Remise", "Rabatt", format!("{} × {}", d.remise, euros(r.remise_unite)), -remise);
    }
    c.forfait = brut - remise;
    for l in &d.lignes {
        let m = l.quantite * l.prix_unitaire;
        c.extras += m;
        c.lignes.push(LigneCalc {
            fr: l.fr.clone(),
            de: l.de.clone(),
            detail: format!("{} × {}", fmt_qte(l.quantite), euros(l.prix_unitaire)),
            montant: m,
        });
    }
    c.total = c.forfait + c.extras;
    c.acompte = arrondi(c.total * r.acompte_pct / 100.0);
    c.solde = c.total - c.acompte;
    let (tf, td) = titre(d, &r.nom_lieu);
    c.titre_fr = tf;
    c.titre_de = td;
    let (lf, ld) = lieu(d, &r.nom_lieu);
    c.lieu_fr = lf;
    c.lieu_de = ld;
    c
}

pub fn arrondi(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn fmt_qte(q: f64) -> String {
    if (q - q.round()).abs() < 1e-9 {
        format!("{}", q as i64)
    } else {
        format!("{q}")
    }
}

/// Numéro Excel : date de série (jours depuis 1899-12-30).
pub fn excel_serial(d: NaiveDate) -> i64 {
    (d - NaiveDate::from_ymd_opt(1899, 12, 30).unwrap()).num_days()
}
pub fn from_excel_serial(n: f64) -> Option<NaiveDate> {
    if !(1.0..2_958_465.0).contains(&n) {
        return None;
    }
    NaiveDate::from_ymd_opt(1899, 12, 30).and_then(|b| b.checked_add_signed(chrono::Duration::days(n.floor() as i64)))
}

/// CréaDevis!B1 = "SMJB" & TEXT(version,"-0-") & TEXT(date,"0") & TEXT(client,"-0").
pub fn numero_devis(version: i64, date: NaiveDate, client: i64) -> String {
    format!("SMJB-{}-{}-{}", version, excel_serial(date), client)
}

pub fn euros(x: f64) -> String {
    let neg = x < 0.0;
    let cents = (x.abs() * 100.0).round() as i64;
    let ent = cents / 100;
    let dec = cents % 100;
    let s = ent.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('\u{a0}');
        }
        out.push(ch);
    }
    if dec != 0 {
        out = format!("{out},{dec:02}");
    }
    format!("{}{}\u{a0}€", if neg { "-" } else { "" }, out)
}

pub fn date_fr(d: NaiveDate) -> String {
    d.format("%d/%m/%Y").to_string()
}
pub fn date_de(d: NaiveDate) -> String {
    d.format("%d.%m.%Y").to_string()
}
pub fn date_longue_fr(d: NaiveDate) -> String {
    const M: [&str; 12] = [
        "janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre",
    ];
    let j = if d.day() == 1 { "1er".to_string() } else { d.day().to_string() };
    format!("{} {} {}", j, M[d.month0() as usize], d.year())
}
pub fn date_longue_de(d: NaiveDate) -> String {
    const M: [&str; 12] = [
        "Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember",
    ];
    format!("{}. {} {}", d.day(), M[d.month0() as usize], d.year())
}

pub fn add_months(d: NaiveDate, m: u32) -> NaiveDate {
    d.checked_add_months(chrono::Months::new(m)).unwrap_or(d)
}

/// Texte des dates du devis (CréaDevis!T21:X27) : liste, ou « Entre … et … » si plage.
pub fn texte_dates(d: &Devis) -> (String, String) {
    let mut jours = d.jours.clone();
    jours.sort();
    if jours.is_empty() {
        return (String::new(), String::new());
    }
    let (mut fr, mut de) = if d.plage && jours.len() >= 2 {
        (
            format!("Entre le {} et le {}", date_fr(jours[0]), date_fr(*jours.last().unwrap())),
            format!("Zwischen {} und {}", date_de(jours[0]), date_de(*jours.last().unwrap())),
        )
    } else {
        (
            jours.iter().map(|j| date_fr(*j)).collect::<Vec<_>>().join(", "),
            jours.iter().map(|j| date_de(*j)).collect::<Vec<_>>().join(", "),
        )
    };
    let mut rep = d.repetitions.clone();
    rep.sort();
    if !rep.is_empty() {
        fr.push_str(&format!(" — et répétition le {}", rep.iter().map(|j| date_fr(*j)).collect::<Vec<_>>().join(", ")));
        de.push_str(&format!(" — und Probe am {}", rep.iter().map(|j| date_de(*j)).collect::<Vec<_>>().join(", ")));
    }
    (fr, de)
}

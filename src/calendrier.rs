//! Calendrier des locations : jours occupés (location à la journée ou en soirée dès 16 h,
//! répétitions), doubles réservations, et flux iCalendar (.ics) pour s'abonner depuis un agenda.

use crate::db::Devis;
use crate::metier::Donnees;
use crate::pricing;
use chrono::NaiveDate;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Espace {
    Salle,
    Foyer,
    Reunion,
}

impl Espace {
    pub fn nom(self) -> &'static str {
        match self {
            Espace::Salle => "Salle",
            Espace::Foyer => "Foyer",
            Espace::Reunion => "Réunion",
        }
    }
}

/// Un jour occupé par un devis.
#[derive(Clone, Debug)]
pub struct Occupation {
    pub jour: NaiveDate,
    pub devis_id: i64,
    pub numero: String,
    pub client: String,
    pub statut: String,
    pub espaces: Vec<Espace>,
    /// location de la salle en soirée (code 9) : à partir de 16 h
    pub soiree: bool,
    pub repetition: bool,
    /// dernier jour de location du devis (pour l'état « en règle »)
    pub fin: NaiveDate,
}

impl Occupation {
    /// Devis accepté : réservation ferme. Brouillon / envoyé : option.
    pub fn ferme(&self) -> bool {
        self.statut == "accepte"
    }
    pub fn libelle_espaces(&self) -> String {
        let mut v: Vec<String> = self.espaces.iter().map(|e| e.nom().to_string()).collect();
        if self.repetition {
            v.insert(0, "Répétition".into());
        }
        if self.soiree {
            if let Some(s) = v.iter_mut().find(|s| s.as_str() == "Salle") {
                *s = "Salle dès 16 h".into();
            }
        }
        v.join(" · ")
    }
}

/// Avancement administratif d'une location : `None` = pas encore fait, `Some(false)` = fait mais pas
/// finalisé (contrat généré / facture à encaisser), `Some(true)` = finalisé (contrat signé / facture payée).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Suivi {
    pub contrat: Option<bool>,
    pub acompte: Option<bool>,
    pub facture: Option<bool>,
}

impl Suivi {
    /// Location « en règle » :
    /// - jusqu'au dernier jour de location : contrat signé et acompte payé (ou facture déjà payée) ;
    /// - après : contrat signé et facture (solde ou totale) payée, sans acompte en attente.
    pub fn en_regle(&self, dernier_jour: NaiveDate, aujourdhui: NaiveDate) -> bool {
        if self.contrat != Some(true) {
            return false;
        }
        if aujourdhui <= dernier_jour {
            self.acompte == Some(true) || self.facture == Some(true)
        } else {
            self.facture == Some(true) && self.acompte != Some(false)
        }
    }
}

pub fn suivi(d: &Donnees, devis_id: i64) -> Suivi {
    let contrat = d.contrats.iter().filter(|k| k.devis_id == devis_id).map(|k| k.statut == "signe").reduce(|a, b| a || b);
    let fact = |genres: &[&str]| d.factures.iter().filter(|f| f.devis_id == devis_id && f.statut != "annulee" && genres.contains(&f.genre.as_str())).map(|f| f.statut == "payee").reduce(|a, b| a && b);
    Suivi { contrat, acompte: fact(&["acompte"]), facture: fact(&["solde", "totale"]) }
}

/// Le devis compte-t-il dans le calendrier ? (refusés et annulés : non)
pub fn actif(x: &Devis) -> bool {
    matches!(x.statut.as_str(), "brouillon" | "envoye" | "accepte")
}

fn espaces(x: &Devis) -> Vec<Espace> {
    let mut v = vec![];
    if x.studio > 0.0 {
        v.push(Espace::Salle);
    }
    if x.foyer > 0.0 {
        v.push(Espace::Foyer);
    }
    if x.reunion > 0.0 {
        v.push(Espace::Reunion);
    }
    v
}

/// Jours occupés par un devis : jours de location, puis répétitions (dans la salle).
pub fn occupations_devis(d: &Donnees, x: &Devis) -> Vec<Occupation> {
    let client = d.client_nom(x.client_id);
    let esp = espaces(x);
    let soiree = pricing::est_soiree(x);
    let fin = x.dernier_jour().unwrap_or(x.date_devis);
    let mut v: Vec<Occupation> = x
        .jours
        .iter()
        .map(|&jour| Occupation { jour, devis_id: x.id, numero: x.numero.clone(), client: client.clone(), statut: x.statut.clone(), espaces: esp.clone(), soiree, repetition: false, fin })
        .collect();
    for &jour in &x.repetitions {
        if !x.jours.contains(&jour) {
            v.push(Occupation { jour, devis_id: x.id, numero: x.numero.clone(), client: client.clone(), statut: x.statut.clone(), espaces: vec![Espace::Salle], soiree: false, repetition: true, fin });
        }
    }
    v
}

/// Toutes les occupations des devis actifs entre deux dates (incluses), triées par jour.
pub fn occupations(d: &Donnees, du: NaiveDate, au: NaiveDate) -> Vec<Occupation> {
    let mut v: Vec<Occupation> = d.devis.iter().filter(|x| actif(x)).flat_map(|x| occupations_devis(d, x)).filter(|o| o.jour >= du && o.jour <= au).collect();
    v.sort_by(|a, b| a.jour.cmp(&b.jour).then(b.ferme().cmp(&a.ferme())).then(a.client.cmp(&b.client)));
    v
}

/// Suite de jours consécutifs d'un même devis (location de plusieurs jours d'affilée) :
/// un seul événement dans le calendrier.
#[derive(Clone, Debug)]
pub struct Periode {
    /// première occupation de la suite (client, espaces, statut…)
    pub occ: Occupation,
    pub debut: NaiveDate,
    pub fin: NaiveDate,
}

/// Regroupe les jours consécutifs d'un même devis (même nature : location ou répétition, soirée ou non).
pub fn periodes(occ: &[Occupation]) -> Vec<Periode> {
    let mut v: Vec<&Occupation> = occ.iter().collect();
    v.sort_by(|a, b| (a.devis_id, a.repetition, a.soiree, a.jour).cmp(&(b.devis_id, b.repetition, b.soiree, b.jour)));
    let mut out: Vec<Periode> = vec![];
    for o in v {
        match out.last_mut() {
            Some(p) if p.occ.devis_id == o.devis_id && p.occ.repetition == o.repetition && p.occ.soiree == o.soiree && p.fin.succ_opt() == Some(o.jour) => p.fin = o.jour,
            _ => out.push(Periode { occ: o.clone(), debut: o.jour, fin: o.jour }),
        }
    }
    out.sort_by(|a, b| a.debut.cmp(&b.debut).then(b.fin.cmp(&a.fin)).then(a.occ.client.cmp(&b.occ.client)));
    out
}

/// Deux occupations se gênent : même jour, un espace en commun.
/// (Une location à la journée occupe aussi la soirée ; deux soirées se gênent.)
pub fn se_genent(a: &Occupation, b: &Occupation) -> bool {
    a.jour == b.jour && a.devis_id != b.devis_id && a.espaces.iter().any(|e| b.espaces.contains(e))
}

/// Doubles réservations d'un devis (tel qu'il est saisi) avec les autres devis actifs.
pub fn conflits(d: &Donnees, x: &Devis) -> Vec<Occupation> {
    if !actif(x) {
        return vec![];
    }
    let miennes = occupations_devis(d, x);
    let mut v: Vec<Occupation> = d
        .devis
        .iter()
        .filter(|y| y.id != x.id && actif(y))
        .flat_map(|y| occupations_devis(d, y))
        .filter(|o| miennes.iter().any(|m| se_genent(m, o)))
        .collect();
    v.sort_by(|a, b| a.jour.cmp(&b.jour).then(a.client.cmp(&b.client)));
    v
}

// ------------------------------------------------------------------ iCalendar

fn echappe(s: &str) -> String {
    s.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace('\n', "\\n").replace('\r', "")
}

/// Lignes de 75 octets au plus (RFC 5545), coupées sans casser un caractère.
fn plie(ligne: &str, out: &mut String) {
    let mut n = 0;
    for ch in ligne.chars() {
        let l = ch.len_utf8();
        if n + l > 75 {
            out.push_str("\r\n ");
            n = 1;
        }
        out.push(ch);
        n += l;
    }
    out.push_str("\r\n");
}

/// Flux .ics des locations (devis actifs ; les options apparaissent « provisoires »).
pub fn ics(d: &Donnees, nom: &str, lien_devis: impl Fn(i64) -> String) -> String {
    let maintenant = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let mut lignes: Vec<String> = vec![
        "BEGIN:VCALENDAR".into(),
        "VERSION:2.0".into(),
        "PRODID:-//gestion-location//calendrier//FR".into(),
        "CALSCALE:GREGORIAN".into(),
        "METHOD:PUBLISH".into(),
        format!("X-WR-CALNAME:{}", echappe(nom)),
        "X-WR-TIMEZONE:Europe/Vienna".into(),
        "BEGIN:VTIMEZONE".into(),
        "TZID:Europe/Vienna".into(),
        "BEGIN:STANDARD".into(),
        "DTSTART:19701025T030000".into(),
        "RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU".into(),
        "TZOFFSETFROM:+0200".into(),
        "TZOFFSETTO:+0100".into(),
        "TZNAME:CET".into(),
        "END:STANDARD".into(),
        "BEGIN:DAYLIGHT".into(),
        "DTSTART:19700329T020000".into(),
        "RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU".into(),
        "TZOFFSETFROM:+0100".into(),
        "TZOFFSETTO:+0200".into(),
        "TZNAME:CEST".into(),
        "END:DAYLIGHT".into(),
        "END:VTIMEZONE".into(),
    ];
    for x in d.devis.iter().filter(|x| actif(x)) {
        let motif = d.motif_fr(x.motif_code);
        for p in periodes(&occupations_devis(d, x)) {
            let o = &p.occ;
            let mut titre = format!("{} — {}", o.client, o.libelle_espaces());
            if !o.ferme() {
                titre = format!("(option) {titre}");
            }
            let mut desc = format!("Devis {} ({})", o.numero, crate::metier::statut_devis(&o.statut).0);
            if !motif.is_empty() {
                desc.push_str(&format!("\n{motif}"));
            }
            let url = lien_devis(o.devis_id);
            // soirées : un événement par soir (16 h – minuit) ; sinon un seul événement « journée entière » pour la suite de jours
            let tranches: Vec<(NaiveDate, NaiveDate)> = if o.soiree && !o.repetition {
                p.debut.iter_days().take_while(|j| *j <= p.fin).map(|j| (j, j)).collect()
            } else {
                vec![(p.debut, p.fin)]
            };
            for (du, au) in tranches {
                lignes.push("BEGIN:VEVENT".into());
                lignes.push(format!("UID:devis-{}-{}{}@gestion-location", o.devis_id, du.format("%Y%m%d"), if o.repetition { "-rep" } else { "" }));
                lignes.push(format!("DTSTAMP:{maintenant}"));
                if o.soiree && !o.repetition {
                    lignes.push(format!("DTSTART;TZID=Europe/Vienna:{}T160000", du.format("%Y%m%d")));
                    lignes.push(format!("DTEND;TZID=Europe/Vienna:{}T235900", du.format("%Y%m%d")));
                } else {
                    lignes.push(format!("DTSTART;VALUE=DATE:{}", du.format("%Y%m%d")));
                    lignes.push(format!("DTEND;VALUE=DATE:{}", (au + chrono::Duration::days(1)).format("%Y%m%d")));
                    lignes.push("TRANSP:TRANSPARENT".into());
                }
                lignes.push(format!("SUMMARY:{}", echappe(&titre)));
                lignes.push(format!("DESCRIPTION:{}", echappe(&desc)));
                lignes.push(format!("STATUS:{}", if o.ferme() { "CONFIRMED" } else { "TENTATIVE" }));
                if !url.is_empty() {
                    lignes.push(format!("URL:{url}"));
                }
                lignes.push("END:VEVENT".into());
            }
        }
    }
    lignes.push("END:VCALENDAR".into());
    let mut out = String::new();
    for l in &lignes {
        plie(l, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn o(jour: u32, id: i64, esp: Vec<Espace>) -> Occupation {
        Occupation { jour: NaiveDate::from_ymd_opt(2027, 3, jour).unwrap(), devis_id: id, numero: String::new(), client: String::new(), statut: "accepte".into(), espaces: esp, soiree: false, repetition: false, fin: NaiveDate::from_ymd_opt(2027, 3, jour).unwrap() }
    }

    #[test]
    fn chevauchements() {
        assert!(se_genent(&o(1, 1, vec![Espace::Salle]), &o(1, 2, vec![Espace::Salle, Espace::Foyer])));
        assert!(!se_genent(&o(1, 1, vec![Espace::Salle]), &o(1, 2, vec![Espace::Foyer])));
        assert!(!se_genent(&o(1, 1, vec![Espace::Salle]), &o(2, 2, vec![Espace::Salle])));
        assert!(!se_genent(&o(1, 1, vec![Espace::Salle]), &o(1, 1, vec![Espace::Salle])));
    }

    #[test]
    fn en_regle_avant_et_apres_la_location() {
        let fin = NaiveDate::from_ymd_opt(2027, 3, 10).unwrap();
        let avant = NaiveDate::from_ymd_opt(2027, 3, 1).unwrap();
        let apres = NaiveDate::from_ymd_opt(2027, 3, 11).unwrap();
        let s = Suivi { contrat: Some(true), acompte: Some(true), facture: None };
        assert!(s.en_regle(fin, avant) && s.en_regle(fin, fin) && !s.en_regle(fin, apres));
        let s = Suivi { contrat: Some(true), acompte: Some(true), facture: Some(false) };
        assert!(s.en_regle(fin, avant) && !s.en_regle(fin, apres));
        let s = Suivi { contrat: Some(true), acompte: Some(true), facture: Some(true) };
        assert!(s.en_regle(fin, apres));
        let s = Suivi { contrat: Some(false), acompte: Some(true), facture: Some(true) };
        assert!(!s.en_regle(fin, avant) && !s.en_regle(fin, apres));
        let s = Suivi { contrat: Some(true), acompte: Some(false), facture: None };
        assert!(!s.en_regle(fin, avant));
    }

    #[test]
    fn jours_consecutifs_regroupes() {
        let mut v = vec![o(1, 1, vec![Espace::Salle]), o(2, 1, vec![Espace::Salle]), o(3, 1, vec![Espace::Salle]), o(5, 1, vec![Espace::Salle]), o(2, 2, vec![Espace::Foyer])];
        v[3].repetition = false;
        let mut r = o(4, 1, vec![Espace::Salle]);
        r.repetition = true;
        v.push(r);
        let p = periodes(&v);
        let d = |j| NaiveDate::from_ymd_opt(2027, 3, j).unwrap();
        let resume: Vec<(i64, NaiveDate, NaiveDate, bool)> = p.iter().map(|p| (p.occ.devis_id, p.debut, p.fin, p.occ.repetition)).collect();
        assert_eq!(resume, vec![(1, d(1), d(3), false), (2, d(2), d(2), false), (1, d(4), d(4), true), (1, d(5), d(5), false)]);
    }

    #[test]
    fn lignes_pliees() {
        let mut s = String::new();
        plie(&format!("SUMMARY:{}", "é".repeat(60)), &mut s);
        assert!(s.split("\r\n").all(|l| l.len() <= 75));
        assert_eq!(s.replace("\r\n ", ""), format!("SUMMARY:{}\r\n", "é".repeat(60)));
        assert_eq!(echappe("a,b;c\nd"), "a\\,b\\;c\\nd");
    }
}

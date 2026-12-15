//! Règles de l'application indépendantes de l'affichage : réglages, chemins, données chargées,
//! calculs dérivés (sommes facturées, verrouillage…). Repris de l'ancienne interface de bureau.

use crate::comptes::Role;
use crate::db::{Charge, Client, Contrat, Db, Devis, Document, Facture, Motif, Prevision, Tarif};
use crate::docx;
use crate::pdf::Entete;
use crate::pricing::{self, Regles};
use chrono::{Datelike, Local, NaiveDate};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const PARAM_DEFAUTS: &[(&str, &str)] = &[
    ("etab_nom", "Mon établissement"),
    ("nom_lieu", pricing::NOM_LIEU_DEFAUT),
    ("logo", ""),
    ("logo2", ""),
    ("signature", ""),
    ("signature_hauteur", "16"),
    ("ville", "Vienne"),
    // En-tête et pied de page : valeurs à compléter dans Paramètres (rien de personnel dans le code publié)
    ("expediteur", "Votre organisation\nVotre nom\nvotre.adresse@exemple.org"),
    ("pied", "Votre établissement — adresse — téléphone (à compléter dans Paramètres)"),
    (
        "conditions",
        "Le forfait n'inclut pas de matériel supplémentaire à celui inclus à la fiche technique en annexe. // Die Pauschale beinhaltet keine zusätzliche Ausrüstung, die über die im Datenblatt im Anhang enthaltenen hinausgeht.\nLe forfait inclut le nettoyage. // In der Pauschale sind die Reinigungsdienste inkludiert.",
    ),
    ("tva", "Établissement non assujetti à la TVA. // Nicht umsatzsteuerpflichtig."),
    ("iban", ""),
    ("bic", ""),
    ("banque", ""),
    ("titulaire", ""),
    ("prix_tapis", "200"),
    ("surtaxe_unite", "100"),
    ("remise_unite", "100"),
    ("acompte_pct", "25"),
    ("validite_mois", "3"),
    ("delai_paiement", "30"),
    ("modele_contrat", ""),
    ("modele_facture", ""),
    ("modele_facture_acompte", ""),
    ("dossier_historique", ""),
    ("dossier_documents", ""),
    ("source_excel", ""),
];

pub const STATUTS_DEVIS: [&str; 5] = ["brouillon", "envoye", "accepte", "refuse", "annule"];

/// Libellé et classe CSS d'un statut de devis.
pub fn statut_devis(s: &str) -> (&'static str, &'static str) {
    match s {
        "brouillon" => ("Brouillon", "gris"),
        "envoye" => ("Envoyé", "orange"),
        "accepte" => ("Accepté", "vert"),
        "refuse" => ("Refusé", "rouge"),
        "annule" => ("Annulé", "gris"),
        _ => ("?", "gris"),
    }
}

/// Libellé et classe CSS d'un statut de facture.
pub fn statut_facture(s: &str) -> (&'static str, &'static str) {
    match s {
        "emise" => ("À encaisser", "orange"),
        "payee" => ("Payée", "vert"),
        "annulee" => ("Annulée", "gris"),
        _ => ("?", "gris"),
    }
}

pub fn genre_facture(s: &str) -> &'static str {
    match s {
        "acompte" => "Acompte",
        "solde" => "Solde",
        _ => "Totale",
    }
}

pub fn statut_contrat(s: &str) -> (&'static str, &'static str) {
    match s {
        "signe" => ("Signé", "vert"),
        "envoye" => ("Envoyé", "orange"),
        _ => ("Généré", "gris"),
    }
}

/// Dossier des fichiers envoyés depuis le navigateur (modèles Word, logos) : à côté de la base.
pub fn dossier_televersements(sous: &str) -> PathBuf {
    db_path().parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from(".")).join(sous)
}

/// Base de données : variable GESTION_LOCATION_DB (Docker : /data/gestion-location.sqlite), sinon ./donnees/.
pub fn db_path() -> PathBuf {
    match std::env::var("GESTION_LOCATION_DB") {
        Ok(p) if !p.trim().is_empty() => PathBuf::from(p),
        _ => PathBuf::from("donnees").join("gestion-location.sqlite"),
    }
}

/// Dossier « docs » des modèles Word : GESTION_LOCATION_DOCS (Docker : /docs), sinon ./docs ou ./modeles.
pub fn dossier_modeles() -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = vec![];
    if let Ok(p) = std::env::var("GESTION_LOCATION_DOCS") {
        c.push(PathBuf::from(p));
    }
    c.push(PathBuf::from("docs"));
    c.push(PathBuf::from("modeles"));
    c.into_iter().find(|p| p.is_dir()).and_then(|p| p.canonicalize().ok())
}

fn trouve_modele(dir: &Path, mots: &[&str], exclure: &[&str]) -> Option<String> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    v.sort();
    v.into_iter()
        .find(|p| {
            let n = docx::norm(&p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default());
            let ext_ok = p.extension().and_then(|e| e.to_str()).map(|e| ["docx", "doc"].contains(&e.to_ascii_lowercase().as_str())).unwrap_or(false);
            ext_ok && mots.iter().all(|m| n.contains(m)) && !exclure.iter().any(|m| n.contains(m))
        })
        .map(|p| p.to_string_lossy().to_string())
}

/// Réglages : valeurs enregistrées, sinon valeurs par défaut, modèles Word et dossiers trouvés automatiquement.
pub fn charge_params(db: &Db) -> BTreeMap<String, String> {
    let mut params = BTreeMap::new();
    let docs = dossier_modeles();
    for (k, v) in PARAM_DEFAUTS {
        let mut val = db.param(k).unwrap_or_else(|| v.to_string());
        if k.starts_with("modele_") && (val.is_empty() || !Path::new(&val).exists()) {
            let trouve = docs.as_ref().and_then(|d| match *k {
                "modele_contrat" => trouve_modele(d, &["convention"], &[]),
                "modele_facture_acompte" => trouve_modele(d, &["facture", "acompte"], &[]).or_else(|| trouve_modele(d, &["facture", "accompte"], &[])),
                "modele_facture" => trouve_modele(d, &["facture"], &["acompte", "accompte"]),
                _ => None,
            });
            if let Some(t) = trouve {
                val = t;
            }
        }
        if *k == "dossier_documents" && val.is_empty() {
            val = match std::env::var("GESTION_LOCATION_SORTIE") {
                Ok(p) if !p.trim().is_empty() => p,
                _ => "documents".into(),
            };
        }
        if *k == "source_excel" && !Path::new(&val).exists() {
            if let Ok(p) = std::env::var("GESTION_LOCATION_EXCEL") {
                val = p;
            }
        }
        if *k == "dossier_historique" && val.is_empty() {
            if let Ok(p) = std::env::var("GESTION_LOCATION_HISTORIQUE") {
                val = p;
            } else if let Some(d) = &docs {
                val = d.to_string_lossy().to_string();
            }
        }
        params.insert(k.to_string(), val);
    }
    for k in ["verrou_minutes", "devis_tri", "annees_ajoutees", "factures_pdf_integre", "convention_md", "convention_integree", "convention_titre", "convention_adresses", "tarifs_futurs_des", "calendrier_jeton", "cloture_historique", "facture_md", "facture_md_active"].into_iter()
        .chain(crate::pdf::TRAME_CLES.iter().map(|t| t.0))
        .chain(crate::mails::CLES_MAIL.iter().map(|t| t.0))
        .chain([crate::mails::CLE_MDP])
    {
        if let Some(v) = db.param(k) {
            params.insert(k.into(), v);
        }
    }
    // tous les autres paramètres enregistrés (modèles de certificat, etc.)
    for (k, v) in db.params_tous() {
        params.entry(k).or_insert(v);
    }
    params
}

pub fn regles(params: &BTreeMap<String, String>) -> Regles {
    let f = |k: &str, d: f64| params.get(k).and_then(|v| v.replace(',', ".").trim().parse::<f64>().ok()).unwrap_or(d);
    let nom = params.get("nom_lieu").map(|s| s.trim().to_string()).unwrap_or_default();
    Regles {
        prix_tapis: f("prix_tapis", 200.0),
        surtaxe_unite: f("surtaxe_unite", 100.0),
        remise_unite: f("remise_unite", 100.0),
        acompte_pct: f("acompte_pct", 25.0),
        validite_mois: f("validite_mois", 3.0) as u32,
        delai_paiement_jours: f("delai_paiement", 30.0) as i64,
        nom_lieu: if nom.is_empty() { pricing::NOM_LIEU_DEFAUT.to_string() } else { nom },
    }
}

/// Toutes les données utiles à une page, lues dans la base au moment de la requête.
pub struct Donnees {
    pub today: NaiveDate,
    pub params: BTreeMap<String, String>,
    pub regles: Regles,
    pub clients: Vec<Client>,
    pub motifs: Vec<Motif>,
    pub tarifs: Vec<Tarif>,
    /// nouvelle grille, appliquée aux locations à partir de `tarifs_des`
    pub tarifs_futurs: Vec<Tarif>,
    pub tarifs_des: Option<NaiveDate>,
    /// fichiers ressources pour les mails (fiche technique, plan…)
    pub ressources: Vec<crate::ressources::Ressource>,
    /// devis reportés : id → dates prévues à l'origine
    pub reports: std::collections::BTreeMap<i64, String>,
    pub devis: Vec<Devis>,
    pub factures: Vec<Facture>,
    pub contrats: Vec<Contrat>,
    pub documents: Vec<Document>,
    pub charges: Vec<Charge>,
    pub labels: Vec<String>,
    pub previsions: Vec<Prevision>,
    pub envois: Vec<crate::mails::Envoi>,
}

impl Donnees {
    pub fn charge(db: &Db) -> Result<Donnees, String> {
        let params = charge_params(db);
        let regles = regles(&params);
        Ok(Donnees {
            today: Local::now().date_naive(),
            regles,
            clients: db.clients()?,
            motifs: db.motifs()?,
            tarifs: db.tarifs()?,
            tarifs_futurs: db.tarifs_futurs()?,
            ressources: crate::ressources::liste(db)?,
            reports: db.reports()?,
            tarifs_des: NaiveDate::parse_from_str(params.get("tarifs_futurs_des").map(|s| s.as_str()).unwrap_or(""), "%Y-%m-%d").ok(),
            devis: db.devis_list()?,
            factures: db.factures()?,
            contrats: db.contrats()?,
            documents: db.documents()?,
            charges: db.charges()?,
            labels: db.charge_labels()?,
            previsions: db.previsions()?,
            envois: db.envois(None)?,
            params,
        })
    }

    pub fn p(&self, k: &str) -> String {
        self.params.get(k).cloned().unwrap_or_default()
    }

    /// Nom de l'établissement (barre latérale, connexion, PDF).
    pub fn etablissement(&self) -> String {
        etablissement(&self.params)
    }

    /// Chemin d'un logo réglé dans Paramètres, s'il existe encore.
    pub fn logo_chemin(&self, cle: &str) -> Option<PathBuf> {
        logo_chemin(&self.params, cle)
    }

    pub fn entete(&self) -> Entete {
        let lines = |k: &str| self.p(k).lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect::<Vec<_>>();
        Entete {
            etablissement: self.etablissement(),
            logo: self.logo_chemin("logo"),
            logo2: self.logo_chemin("logo2"),
            signature: self.logo_chemin("signature"),
            signature_hauteur: lit_nombre(&self.p("signature_hauteur")).map(|h| h as f32).filter(|h| *h >= 8.0 && *h <= 60.0).unwrap_or(16.0),
            expediteur: lines("expediteur"),
            pied: lines("pied"),
            conditions: lines("conditions"),
            mention_tva: self.p("tva"),
            iban: self.p("iban"),
            bic: self.p("bic"),
            banque: self.p("banque"),
            titulaire: self.p("titulaire"),
            ville: self.p("ville"),
            trame: crate::pdf::Trame::depuis(|k| self.params.get(k).cloned()),
        }
    }

    pub fn docs_dir(&self, sub: &str) -> PathBuf {
        PathBuf::from(self.p("dossier_documents")).join(sub)
    }

    pub fn client(&self, id: i64) -> Option<&Client> {
        self.clients.iter().find(|c| c.id == id)
    }
    pub fn client_nom(&self, id: i64) -> String {
        self.client(id).map(|c| c.nom.clone()).unwrap_or_else(|| format!("Client {id}"))
    }
    pub fn motif(&self, code: Option<i64>) -> Option<&Motif> {
        code.and_then(|c| self.motifs.iter().find(|m| m.code == c))
    }
    pub fn motif_fr(&self, code: Option<i64>) -> String {
        self.motif(code).map(|m| m.fr.clone()).unwrap_or_default()
    }
    pub fn devis_by_id(&self, id: i64) -> Option<&Devis> {
        self.devis.iter().find(|d| d.id == id)
    }
    /// Vrai si la location tombe sous la nouvelle grille (date de la location, sinon du devis).
    pub fn nouveaux_tarifs(&self, d: &Devis) -> bool {
        match self.tarifs_des {
            Some(des) if !self.tarifs_futurs.is_empty() => d.premier_jour().unwrap_or(d.date_devis) >= des,
            _ => false,
        }
    }
    /// Grille de tarifs qui s'applique à ce devis.
    pub fn tarifs_pour(&self, d: &Devis) -> &[Tarif] {
        if self.nouveaux_tarifs(d) { &self.tarifs_futurs } else { &self.tarifs }
    }
    pub fn calc(&self, d: &Devis) -> pricing::Calcul {
        pricing::calcule(d, self.tarifs_pour(d), &self.regles)
    }
    pub fn facture_sum(&self, devis_id: i64, genre: Option<&str>) -> f64 {
        self.factures
            .iter()
            .filter(|f| f.devis_id == devis_id && f.statut != "annulee" && genre.map(|g| f.genre == g).unwrap_or(true))
            .map(|f| f.montant)
            .sum()
    }
    pub fn paye_sum(&self, devis_id: i64) -> f64 {
        self.factures.iter().filter(|f| f.devis_id == devis_id && f.statut == "payee").map(|f| f.montant).sum()
    }

    /// Un devis enregistré dont l'événement est passé depuis plus d'un mois ne peut plus être modifié.
    pub fn verrouille(&self, d: &Devis) -> bool {
        d.id != 0 && est_verrouille(d, self.today)
    }

    pub fn annees_ajoutees(&self) -> Vec<i32> {
        self.p("annees_ajoutees").split(',').filter_map(|x| x.trim().parse().ok()).filter(|a| (1990..=2200).contains(a)).collect()
    }

    /// Années proposées : celles des devis, plus l'année précédente, l'année en cours, la suivante et celles créées.
    pub fn annees(&self) -> Vec<i32> {
        let mut v: Vec<i32> = self.devis.iter().map(|d| d.exercice()).chain(self.charges.iter().map(|c| c.jour.year())).collect();
        v.push(self.today.year() - 1);
        v.push(self.today.year());
        v.push(self.today.year() + 1);
        v.extend(self.annees_ajoutees());
        v.sort();
        v.dedup();
        v
    }

    /// Paiement d'une location : libellé et classe (Payé, Acompte payé, Facturé non payé, Non facturé).
    pub fn etat_paiement(&self, d: &Devis) -> (String, &'static str) {
        let paye = self.paye_sum(d.id);
        let facture = self.facture_sum(d.id, None);
        if d.total > 0.0 && paye + 0.01 >= d.total {
            ("Payé".into(), "vert")
        } else if paye > 0.0 {
            (format!("{} payé · reste {}", pricing::euros(paye), pricing::euros(d.total - paye)), "orange")
        } else if facture > 0.0 {
            ("Facturé, non payé".into(), "orange")
        } else {
            ("Non facturé".into(), "rouge")
        }
    }

    /// Contrat d'une location : Signé, Envoyé, Fait ou Non fait.
    pub fn etat_contrat(&self, d: &Devis) -> (&'static str, &'static str) {
        let cs: Vec<&Contrat> = self.contrats.iter().filter(|c| c.devis_id == d.id).collect();
        if cs.iter().any(|c| c.statut == "signe") {
            ("Signé", "vert")
        } else if cs.iter().any(|c| c.statut == "envoye") {
            ("Envoyé", "orange")
        } else if !cs.is_empty() {
            ("Fait", "vert")
        } else {
            ("Non fait", "rouge")
        }
    }
}

pub fn etablissement(params: &BTreeMap<String, String>) -> String {
    let n = params.get("etab_nom").map(|s| s.trim().to_string()).unwrap_or_default();
    if n.is_empty() { "Mon établissement".into() } else { n }
}

pub fn logo_chemin(params: &BTreeMap<String, String>, cle: &str) -> Option<PathBuf> {
    let v = params.get(cle).cloned().unwrap_or_default();
    let p = PathBuf::from(&v);
    (!v.is_empty() && p.is_file()).then_some(p)
}

pub fn verrou_minutes(params: &BTreeMap<String, String>) -> u64 {
    params.get("verrou_minutes").and_then(|v| v.trim().parse().ok()).unwrap_or(30)
}

/// Crée l'année qui suit la dernière proposée et la mémorise.
pub fn ajoute_annee(db: &Db, d: &Donnees) -> Result<i32, String> {
    let a = d.annees().into_iter().max().unwrap_or(d.today.year()) + 1;
    let mut v = d.annees_ajoutees();
    if !v.contains(&a) {
        v.push(a);
    }
    v.sort();
    db.set_param("annees_ajoutees", &v.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(","))?;
    Ok(a)
}

pub fn safe_name(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == ' ' || c == '_' { c } else { '_' })
        .collect::<String>()
        .trim()
        .chars()
        .take(60)
        .collect()
}

/// Lit une date tapée à la main : 05/12/2026, 5/12/26, 05.12.2026, 05-12-2026, 05122026 ou 2026-12-05.
pub fn lit_date(s: &str) -> Option<NaiveDate> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(d) = NaiveDate::parse_from_str(t, "%Y-%m-%d") {
        return Some(d);
    }
    let parts: Vec<&str> = t.split(|c: char| c == '/' || c == '.' || c == '-' || c == ' ').filter(|p| !p.is_empty()).collect();
    let (j, m, a) = if parts.len() == 3 {
        (parts[0].parse::<u32>().ok()?, parts[1].parse::<u32>().ok()?, parts[2].parse::<i32>().ok()?)
    } else if parts.len() == 1 && t.chars().all(|c| c.is_ascii_digit()) && (t.len() == 8 || t.len() == 6) {
        (t[0..2].parse().ok()?, t[2..4].parse().ok()?, t[4..].parse().ok()?)
    } else {
        return None;
    };
    let a = if a < 100 { 2000 + a } else { a };
    if !(2000..=2100).contains(&a) {
        return None;
    }
    NaiveDate::from_ymd_opt(a, m, j)
}

/// Nombre tapé à la main (virgule ou point décimal, espaces ignorés).
pub fn lit_nombre(s: &str) -> Option<f64> {
    let t: String = s.chars().filter(|c| !c.is_whitespace() && *c != '\u{a0}' && *c != '€').collect();
    if t.is_empty() {
        return None;
    }
    t.replace(',', ".").parse::<f64>().ok().filter(|x| x.is_finite())
}

/// Vrai si le dernier jour de l'événement (ou la date du devis sans jour) est passé depuis plus d'un mois.
pub fn est_verrouille(d: &Devis, aujourdhui: NaiveDate) -> bool {
    let fin = d.dernier_jour().unwrap_or(d.date_devis);
    pricing::add_months(fin, 1) < aujourdhui
}

/// Mot de passe provisoire aléatoire (12 caractères sans signes ambigus, avec chiffres).
pub fn mot_de_passe_provisoire() -> String {
    use argon2::password_hash::rand_core::{OsRng, RngCore};
    const LETTRES: &[u8] = b"abcdefghjkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ";
    const CHIFFRES: &[u8] = b"23456789";
    let mut s = String::new();
    for i in 0..12 {
        let n = OsRng.next_u32() as usize;
        let jeu = if i % 4 == 3 { CHIFFRES } else { LETTRES };
        s.push(jeu[n % jeu.len()] as char);
    }
    s
}

/// Pages réservées selon le rôle.
/// Page (au sens de `page_permise`) dont dépend une adresse, pour bloquer aussi les accès directs.
pub fn page_du_chemin(chemin: &str) -> Option<&'static str> {
    let sous = |p: &str| chemin == p || chemin.starts_with(&format!("{p}/")) || chemin.starts_with(&format!("{p}?"));
    if sous("/contrats") {
        Some("contrats")
    } else if sous("/mails") || sous("/mailing") || (chemin.starts_with("/devis/") && chemin.ends_with("/mail")) {
        Some("mails")
    } else if sous("/recettes") {
        Some("recettes")
    } else if sous("/charges") {
        Some("charges")
    } else if sous("/bilan") || sous("/previsions") {
        Some("bilan")
    } else if sous("/lots") {
        Some("lots")
    } else if sous("/champs") {
        Some("champs")
    } else {
        None
    }
}

pub fn page_permise(role: Role, page: &str) -> bool {
    match page {
        "parametres" | "comptes" | "mise-en-page" => role == Role::Admin,
        // comptes de consultation : ni contrats, ni mails, ni finances (recettes, charges, bilan)
        "lots" | "contrats" | "mails" | "recettes" | "charges" | "bilan" | "champs" => role != Role::Lecture,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verrouillage_un_mois_apres_l_evenement() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let mut d = Devis::nouveau(NaiveDate::from_ymd_opt(2026, 9, 1).unwrap());
        d.id = 1;
        d.jours = vec![NaiveDate::from_ymd_opt(2026, 11, 5).unwrap()];
        assert!(!est_verrouille(&d, today), "pile un mois : encore modifiable");
        d.jours = vec![NaiveDate::from_ymd_opt(2026, 11, 4).unwrap()];
        assert!(est_verrouille(&d, today), "plus d'un mois : verrouillé");
        d.jours.push(NaiveDate::from_ymd_opt(2026, 11, 20).unwrap());
        assert!(!est_verrouille(&d, today), "c'est le dernier jour qui compte");
    }

    #[test]
    fn dates_tapees_a_la_main() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        for s in ["05/12/2026", "5/12/2026", "5/12/26", "05.12.2026", "05-12-2026", "05122026", "051226", "2026-12-05", " 05/12/2026 "] {
            assert_eq!(lit_date(s), Some(d), "{s}");
        }
        for s in ["", "32/12/2026", "05/13/2026", "05/12/1927", "abc", "05/12"] {
            assert_eq!(lit_date(s), None, "{s}");
        }
    }

    #[test]
    fn nombres_tapes_a_la_main() {
        assert_eq!(lit_nombre("1 200,50 €"), Some(1200.5));
        assert_eq!(lit_nombre("70"), Some(70.0));
        assert_eq!(lit_nombre("-3.5"), Some(-3.5));
        assert_eq!(lit_nombre(""), None);
        assert_eq!(lit_nombre("abc"), None);
    }

    #[test]
    fn droits_des_pages_et_mot_de_passe_provisoire() {
        assert!(page_permise(Role::Admin, "comptes"));
        assert!(!page_permise(Role::Gestion, "comptes") && !page_permise(Role::Gestion, "parametres") && page_permise(Role::Gestion, "lots"));
        assert!(!page_permise(Role::Lecture, "lots"));
        for p in ["contrats", "mails", "recettes", "charges", "bilan"] {
            assert!(!page_permise(Role::Lecture, p) && page_permise(Role::Gestion, p));
        }
        assert!(page_permise(Role::Lecture, "devis") && page_permise(Role::Lecture, "factures") && page_permise(Role::Lecture, "calendrier"));
        assert_eq!(page_du_chemin("/contrats/3/pdf"), Some("contrats"));
        assert_eq!(page_du_chemin("/devis/3/mail"), Some("mails"));
        assert_eq!(page_du_chemin("/mails/groupe"), Some("mails"));
        assert_eq!(page_du_chemin("/previsions/2/supprimer"), Some("bilan"));
        assert_eq!(page_du_chemin("/devis/3"), None);
        assert_eq!(page_du_chemin("/contratsx"), None);
        let p = mot_de_passe_provisoire();
        assert!(crate::comptes::controle_mdp(&p).is_ok(), "{p}");
    }

    #[test]
    fn annees_proposees_et_creees() {
        let db = Db::memory().unwrap();
        let d = Donnees::charge(&db).unwrap();
        let y = d.today.year();
        let a = d.annees();
        assert!(a.contains(&(y - 1)) && a.contains(&y) && a.contains(&(y + 1)));
        assert_eq!(ajoute_annee(&db, &d).unwrap(), y + 2);
        let d = Donnees::charge(&db).unwrap();
        assert_eq!(ajoute_annee(&db, &d).unwrap(), y + 3);
        let d = Donnees::charge(&db).unwrap();
        assert!(d.annees().contains(&(y + 3)));
    }
}

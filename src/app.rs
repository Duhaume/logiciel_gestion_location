//! Interface : tableau de bord, clients, devis, factures, contrats, recettes, charges, bilan, tarifs, paramètres.

use crate::db::{Charge, Client, Contrat, Db, Devis, Document, Facture, Ligne, Motif, Prevision, Tarif};
use crate::egui::{self, Color32, RichText};
use crate::pdf::Entete;
use crate::pricing::{self, euros, Regles};
use crate::comptes::{Role, Utilisateur};
use crate::{docx, historique, import, pdf};
use chrono::{Datelike, Local, NaiveDate};
use egui_extras::{Column, DatePickerButton, TableBuilder};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const ACCENT: Color32 = Color32::from_rgb(140, 31, 41);
const VERT: Color32 = Color32::from_rgb(30, 120, 60);
const ORANGE: Color32 = Color32::from_rgb(190, 110, 20);
const GRIS: Color32 = Color32::from_rgb(110, 110, 110);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Tableau,
    Clients,
    Devis,
    Factures,
    Contrats,
    Lots,
    Recettes,
    Charges,
    Bilan,
    Tarifs,
    Parametres,
    Comptes,
}

const PAGES: [(Page, &str, &str); 12] = [
    (Page::Tableau, "🏠", "Tableau de bord"),
    (Page::Clients, "👥", "Dossier clients"),
    (Page::Devis, "📝", "Devis"),
    (Page::Factures, "💶", "Factures"),
    (Page::Contrats, "📄", "Contrats"),
    (Page::Lots, "📦", "Créer en lot"),
    (Page::Recettes, "📈", "Recettes par année"),
    (Page::Charges, "📋", "Charges"),
    (Page::Bilan, "📊", "Bilan & prévisionnel"),
    (Page::Tarifs, "🏷", "Tarifs & motifs"),
    (Page::Parametres, "⚙", "Paramètres"),
    (Page::Comptes, "🔐", "Comptes utilisateurs"),
];

fn statut_devis_txt(s: &str) -> (&'static str, Color32) {
    match s {
        "brouillon" => ("Brouillon", GRIS),
        "envoye" => ("Envoyé", ORANGE),
        "accepte" => ("Accepté", VERT),
        "refuse" => ("Refusé", ACCENT),
        "annule" => ("Annulé", GRIS),
        _ => ("?", GRIS),
    }
}
fn statut_facture_txt(s: &str) -> (&'static str, Color32) {
    match s {
        "emise" => ("À encaisser", ORANGE),
        "payee" => ("Payée", VERT),
        "annulee" => ("Annulée", GRIS),
        _ => ("?", GRIS),
    }
}
fn genre_facture_txt(s: &str) -> &'static str {
    match s {
        "acompte" => "Acompte",
        "solde" => "Solde",
        _ => "Totale",
    }
}

struct Shot {
    path: PathBuf,
    frames: u32,
    requested: bool,
}

/// Création de contrats / factures pour plusieurs devis à la suite.
struct Lot {
    /// 0 tous, 1 à venir, 2 année en cours, 3 année choisie
    periode: u8,
    annee: i32,
    seulement_acceptes: bool,
    sans_contrat: bool,
    sans_facture: bool,
    coches: std::collections::BTreeSet<i64>,
    contrat: bool,
    /// "", "acompte", "solde" ou "totale"
    facture: String,
    pdf: bool,
    file: std::collections::VecDeque<i64>,
    total: usize,
    /// (n° devis, client, réussi, message)
    journal: Vec<(String, String, bool, String)>,
}

impl Lot {
    fn nouveau(annee: i32) -> Self {
        Lot {
            periode: 1,
            annee,
            seulement_acceptes: true,
            sans_contrat: false,
            sans_facture: false,
            coches: Default::default(),
            contrat: true,
            facture: "acompte".into(),
            pdf: true,
            file: Default::default(),
            total: 0,
            journal: vec![],
        }
    }
    fn en_cours(&self) -> bool {
        !self.file.is_empty()
    }
}

struct ContratForm {
    devis_id: i64,
    modele: String,
    champs_modele: Vec<String>,
    valeurs: BTreeMap<String, String>,
    pdf: bool,
}

pub struct App {
    db: Db,
    page: Page,
    today: NaiveDate,
    clients: Vec<Client>,
    motifs: Vec<Motif>,
    tarifs: Vec<Tarif>,
    devis: Vec<Devis>,
    factures: Vec<Facture>,
    contrats: Vec<Contrat>,
    charges: Vec<Charge>,
    labels: Vec<String>,
    previsions: Vec<Prevision>,
    documents: Vec<Document>,
    regles: Regles,
    msg: Option<(String, bool)>,
    shot: Option<Shot>,
    demo: bool,
    client_search: String,
    client_edit: Option<Client>,
    devis_search: String,
    devis_statut: String,
    /// Tri de la liste des devis : 0 date du devis, 1 date de location (1er jour), 2 montant, 3 client.
    devis_tri: u8,
    devis_tri_croissant: bool,
    /// Période : 0 tous, 1 à venir (location pas encore passée), 2 une année (devis_annee : précédentes, en cours ou suivantes).
    devis_periode: u8,
    /// Année affichée quand la période vaut 2.
    devis_annee: i32,
    /// Années créées à l'avance par la personne (ex. 2029), mémorisées.
    annees_ajoutees: Vec<i32>,
    devis_edit: Option<Devis>,
    devis_client_filter: String,
    facture_filtre: String,
    contrat_form: Option<ContratForm>,
    lot: Lot,
    annee: i32,
    charge_new: Charge,
    new_label: String,
    prev_new: Prevision,
    motif_new: Motif,
    tarif_new: Tarif,
    params: BTreeMap<String, String>,
    confirm: Option<(String, Action)>,
    // ---- sécurité
    /// Personne connectée ; `None` = écran de connexion.
    session: Option<Utilisateur>,
    connexion: FormCompte,
    derniere_activite: std::time::Instant,
    mon_compte: Option<FormCompte>,
    nouveau_compte: FormCompte,
    comptes: Vec<Utilisateur>,
    /// Logo chargé pour l'affichage : (chemin, texture).
    logo_cache: Option<(String, Option<egui::TextureHandle>)>,
}

#[derive(Clone)]
enum Action {
    DeleteClient(i64),
    /// (id du devis, supprimer aussi ses factures)
    DeleteDevis(i64, bool),
    DeleteCharge(i64),
    AnnulerFacture(i64),
    DeleteContrat(i64),
    Import(PathBuf),
    Historique(PathBuf),
    SupprimeCompte(i64),
}

/// Champs des formulaires de connexion / création de compte / changement de mot de passe.
#[derive(Default, Clone)]
struct FormCompte {
    login: String,
    nom: String,
    mdp: String,
    mdp2: String,
    ancien: String,
    role: Option<Role>,
    erreur: String,
}

const PARAM_DEFAUTS: &[(&str, &str)] = &[
    ("etab_nom", "Mon établissement"),
    ("nom_lieu", pricing::NOM_LIEU_DEFAUT),
    ("logo", ""),
    ("logo2", ""),
    ("ville", "Vienne"),
    // En-tête et pied de page : valeurs à compléter dans Paramètres (rien de personnel dans le code publié)
    ("expediteur", EXPEDITEUR_A_COMPLETER),
    ("pied", "Votre établissement — adresse — téléphone (à compléter dans Paramètres)"),
    (
        "conditions",
        "Le forfait n'inclut pas de matériel supplémentaire à celui inclus à la fiche technique en annexe. // Die Pauschale beinhaltet keine zusätzliche Ausrüstung, die über die im Datenblatt im Anhang enthaltenen hinausgeht.\nLe forfait inclut le nettoyage. // In der Pauschale sind die Reinigungsdienste inkludiert.",
    ),
    ("tva", "Établissement non assujetti à la TVA. // Nicht umsatzsteuerpflichtig."),
    ("iban", ""),
    ("bic", ""),
    ("banque", ""),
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

const EXPEDITEUR_A_COMPLETER: &str = "Votre organisation\nVotre nom\nvotre.adresse@exemple.org";

const REGLES_KEYS: [&str; 6] = ["prix_tapis", "surtaxe_unite", "remise_unite", "acompte_pct", "validite_mois", "delai_paiement"];
const TEXTE_KEYS: [&str; 10] = ["etab_nom", "nom_lieu", "ville", "expediteur", "conditions", "tva", "pied", "banque", "iban", "bic"];

/// Base de données : variable GESTION_LOCATION_DB (Docker : /data/gestion-location.sqlite), sinon dossier de l'utilisateur.
pub fn db_path() -> PathBuf {
    if let Ok(p) = std::env::var("GESTION_LOCATION_DB") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("GestionLocation").join("gestion-location.sqlite")
}

/// Premier lancement sous ce nom : si une base de ce logiciel existe déjà ailleurs dans le dossier de données de
/// l'utilisateur (ancienne version), elle est copiée ici pour ne rien perdre. On la reconnaît à son contenu
/// (tables devis, tarifs et factures), pas à son nom. L'original n'est pas modifié.
fn reprend_ancienne_base(cible: &Path) -> Option<PathBuf> {
    if cible.exists() || std::env::var("GESTION_LOCATION_DB").is_ok() {
        return None;
    }
    let racine = dirs::data_dir()?;
    let mut candidats: Vec<(std::time::SystemTime, PathBuf)> = vec![];
    for dossier in std::fs::read_dir(&racine).ok()?.flatten() {
        let Ok(entrees) = std::fs::read_dir(dossier.path()) else { continue };
        for f in entrees.flatten() {
            let p = f.path();
            if p.extension().and_then(|e| e.to_str()) != Some("sqlite") {
                continue;
            }
            let Ok(c) = rusqlite::Connection::open_with_flags(&p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) else { continue };
            let n: i64 = c
                .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('devis','tarifs','factures','devis_dates')", [], |r| r.get(0))
                .unwrap_or(0);
            if n == 4 {
                let quand = f.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
                candidats.push((quand, p));
            }
        }
    }
    candidats.sort();
    let (_, source) = candidats.pop()?;
    std::fs::create_dir_all(cible.parent()?).ok()?;
    std::fs::copy(&source, cible).ok()?;
    // les logos éventuels suivent la base
    if let (Some(src), Some(dst)) = (source.parent().map(|p| p.join("logos")), cible.parent().map(|p| p.join("logos"))) {
        if let Ok(l) = std::fs::read_dir(src) {
            let _ = std::fs::create_dir_all(&dst);
            for f in l.flatten() {
                let _ = std::fs::copy(f.path(), dst.join(f.file_name()));
            }
        }
    }
    Some(source)
}

/// Dossier « docs » des modèles Word : GESTION_LOCATION_DOCS (Docker : /docs), sinon ./docs ou ../docs.
fn dossier_modeles() -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = vec![];
    if let Ok(p) = std::env::var("GESTION_LOCATION_DOCS") {
        c.push(PathBuf::from(p));
    }
    c.push(PathBuf::from("docs"));
    c.push(PathBuf::from("../docs"));
    c.push(PathBuf::from("modeles"));
    if let Ok(exe) = std::env::current_exe() {
        for a in exe.ancestors().skip(1).take(4) {
            c.push(a.join("docs"));
            c.push(a.join("modeles"));
        }
    }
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

fn open_path(p: &Path) {
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("cmd").args(["/C", "start", ""]).arg(p).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(p).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(p).spawn();
}

fn safe_name(s: &str) -> String {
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

/// Champ date : on tape la date (jj/mm/aaaa) ou on la choisit dans le calendrier 📆 (flèches pour changer de
/// mois / d'année, sans la longue liste d'années). Renvoie vrai si la date a changé.
fn champ_date(ui: &mut egui::Ui, id: &str, date: &mut NaiveDate) -> bool {
    let avant = *date;
    let key = egui::Id::new(("champ_date", id));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let mut txt: String = ui.data(|d| d.get_temp::<String>(key)).unwrap_or_else(|| pricing::date_fr(*date));
        let valide = lit_date(&txt).is_some();
        let mut edit = egui::TextEdit::singleline(&mut txt).desired_width(96.0).hint_text("jj/mm/aaaa");
        if !valide {
            edit = edit.text_color(ACCENT);
        }
        let r = ui.add(edit).on_hover_text("Tapez la date : 05/12/2026, 5/12/26, 05122026…");
        if r.changed() {
            if let Some(d) = lit_date(&txt) {
                *date = d;
            }
        }
        if r.has_focus() {
            ui.data_mut(|d| d.insert_temp(key, txt));
        } else {
            // hors saisie, le champ montre toujours la date retenue
            ui.data_mut(|d| d.remove::<String>(key));
        }
        let pid = format!("{id}_cal");
        ui.add(DatePickerButton::new(date).id_salt(&pid).format("").combo_boxes(false).arrows(true).calendar_week(false))
            .on_hover_text("Choisir dans le calendrier");
    });
    *date != avant
}

/// Vrai si le dernier jour de l'événement (ou la date du devis sans jour) est passé depuis plus d'un mois.
pub fn est_verrouille(d: &Devis, aujourdhui: NaiveDate) -> bool {
    let fin = d.dernier_jour().unwrap_or(d.date_devis);
    pricing::add_months(fin, 1) < aujourdhui
}

/// Mot de passe provisoire aléatoire (12 caractères sans signes ambigus, avec chiffres).
fn mot_de_passe_provisoire() -> String {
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

/// Montant comme dans les modèles Word d'origine : « 1200 », « 942,50 ».
fn nombre(x: f64) -> String {
    if (x - x.round()).abs() < 0.005 {
        format!("{}", x.round() as i64)
    } else {
        format!("{:.2}", x).replace('.', ",")
    }
}

fn primary(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).strong().color(Color32::WHITE)).fill(ACCENT)
}

impl App {
    pub fn new(cc: &eframe::CreationContext, screenshot: Option<PathBuf>, page: Option<String>) -> Self {
        setup_style(&cc.egui_ctx);
        let demo = screenshot.is_some() || std::env::var("GESTION_LOCATION_DEMO").is_ok();
        Self::construit(screenshot, page, demo)
    }

    fn construit(screenshot: Option<PathBuf>, page: Option<String>, demo: bool) -> Self {
        let db = if demo {
            Db::memory().expect("base en mémoire")
        } else {
            if let Some(ancienne) = reprend_ancienne_base(&db_path()) {
                eprintln!("Base reprise depuis {}", ancienne.display());
            }
            match Db::open(&db_path()) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("Base indisponible ({e}), utilisation d'une base temporaire");
                    Db::memory().expect("base en mémoire")
                }
            }
        };
        let today = Local::now().date_naive();
        let mut app = App {
            db,
            page: Page::Tableau,
            today,
            clients: vec![],
            motifs: vec![],
            tarifs: vec![],
            devis: vec![],
            factures: vec![],
            contrats: vec![],
            charges: vec![],
            labels: vec![],
            previsions: vec![],
            documents: vec![],
            regles: Regles::default(),
            msg: None,
            shot: screenshot.map(|path| Shot { path, frames: 0, requested: false }),
            demo,
            client_search: String::new(),
            client_edit: None,
            devis_search: String::new(),
            devis_statut: String::new(),
            devis_tri: 0,
            devis_tri_croissant: false,
            devis_periode: 0,
            devis_annee: today.year(),
            annees_ajoutees: vec![],
            devis_edit: None,
            devis_client_filter: String::new(),
            facture_filtre: String::new(),
            contrat_form: None,
            lot: Lot::nouveau(today.year()),
            annee: today.year(),
            charge_new: Charge { id: 0, jour: today, intitule: String::new(), montant: 0.0, label: "Autre".into() },
            new_label: String::new(),
            prev_new: Prevision { id: 0, annee: today.year() as i64 + 1, libelle: String::new(), montant: 0.0 },
            motif_new: Motif::default(),
            tarif_new: Tarif { categorie: "studio".into(), code: 0.0, libelle: String::new(), prix: 0.0 },
            params: BTreeMap::new(),
            confirm: None,
            session: None,
            connexion: FormCompte::default(),
            derniere_activite: std::time::Instant::now(),
            mon_compte: None,
            nouveau_compte: FormCompte { role: Some(Role::Gestion), ..Default::default() },
            comptes: vec![],
            logo_cache: None,
        };
        app.init_params();
        app.annees_ajoutees = app
            .db
            .param("annees_ajoutees")
            .map(|v| v.split(',').filter_map(|x| x.trim().parse().ok()).filter(|a| (1990..=2200).contains(a)).collect())
            .unwrap_or_default();
        // tri / période de la liste des devis mémorisés
        if let Some(v) = app.db.param("devis_tri") {
            // format « tri:sens:période[:année] »
            let p: Vec<i64> = v.split(':').filter_map(|x| x.parse().ok()).collect();
            if p.len() >= 3 {
                app.devis_tri = p[0].clamp(0, 3) as u8;
                app.devis_tri_croissant = p[1] == 1;
                app.devis_periode = p[2].clamp(0, 2) as u8;
            }
            if let Some(a) = p.get(3) {
                if (1990..=2200).contains(a) {
                    app.devis_annee = *a as i32;
                }
            }
        }
        if demo {
            app.seed_demo();
            // démonstration : session administrateur automatique (base en mémoire, rien d'enregistré)
            app.session = Some(Utilisateur { id: 0, login: "demo".into(), nom: "Démonstration".into(), role: Role::Admin, actif: true, dernier_acces: None });
            app.db.role = Some(Role::Admin);
        } else {
            // personne n'est connecté : aucune écriture possible tant que la connexion n'est pas faite
            app.db.role = Some(Role::Lecture);
        }
        app.reload();
        if page.as_deref() == Some("connexion") {
            // capture de l'écran de connexion (démonstration, base vide de comptes)
            app.session = None;
            app.db.role = Some(Role::Lecture);
        }
        if let Some(p) = page {
            let q = docx::norm(&p);
            for (pg, _, name) in PAGES {
                if !q.is_empty() && docx::norm(name).starts_with(&q) {
                    app.page = pg;
                }
            }
            if q == "listedevis" {
                app.page = Page::Devis;
                app.devis_tri = 2;
                app.devis_periode = 2;
            } else if app.page == Page::Devis && !app.devis.is_empty() {
                app.devis_edit = Some(app.devis[0].clone());
            }
            if app.page == Page::Lots {
                app.lot.periode = 0;
                app.lot.coches = app.devis_du_lot().iter().map(|d| d.id).collect();
            }
            if app.page == Page::Clients && !app.clients.is_empty() {
                app.client_edit = Some(app.clients[0].clone());
            }
            if app.page == Page::Contrats && !app.devis.is_empty() {
                let id = app.devis[0].id;
                app.prepare_contrat(id);
            }
        }
        app
    }

    fn init_params(&mut self) {
        for (k, v) in PARAM_DEFAUTS {
            let mut val = self.db.param(k).unwrap_or_else(|| v.to_string());
            let docs = dossier_modeles();
            if k.starts_with("modele_") && (val.is_empty() || !Path::new(&val).exists()) {
                // modèles Word du dossier « docs » du projet (Convention Type, Facture Accompte, Modèle factures)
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
                    _ => dirs::document_dir().unwrap_or_else(|| PathBuf::from(".")).join("Gestion locations").to_string_lossy().to_string(),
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
            self.params.insert(k.to_string(), val);
        }
        self.apply_regles();
    }

    fn apply_regles(&mut self) {
        let f = |k: &str, d: f64| self.params.get(k).and_then(|v| v.replace(',', ".").trim().parse::<f64>().ok()).unwrap_or(d);
        self.regles = Regles {
            prix_tapis: f("prix_tapis", 200.0),
            surtaxe_unite: f("surtaxe_unite", 100.0),
            remise_unite: f("remise_unite", 100.0),
            acompte_pct: f("acompte_pct", 25.0),
            validite_mois: f("validite_mois", 3.0) as u32,
            delai_paiement_jours: f("delai_paiement", 30.0) as i64,
            nom_lieu: {
                let n = self.p("nom_lieu");
                if n.trim().is_empty() { pricing::NOM_LIEU_DEFAUT.to_string() } else { n.trim().to_string() }
            },
        };
    }

    /// Nom de l'établissement (barre latérale, connexion, PDF).
    fn etablissement(&self) -> String {
        let n = self.p("etab_nom");
        if n.trim().is_empty() { "Mon établissement".into() } else { n.trim().to_string() }
    }

    /// Chemin d'un logo réglé dans Paramètres, s'il existe encore.
    fn logo_chemin(&self, cle: &str) -> Option<PathBuf> {
        let p = PathBuf::from(self.p(cle));
        (!self.p(cle).is_empty() && p.is_file()).then_some(p)
    }

    /// Logo affiché dans l'application (chargé une fois, rechargé si le fichier change).
    fn logo_texture(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let chemin = self.logo_chemin("logo")?;
        let cle = chemin.to_string_lossy().to_string();
        if let Some((c, t)) = &self.logo_cache {
            if *c == cle {
                return t.clone();
            }
        }
        let tex = image::open(&chemin).ok().map(|img| {
            let img = img.thumbnail(256, 256).to_rgba8();
            let (w, h) = img.dimensions();
            let ci = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
            ctx.load_texture("logo_etablissement", ci, egui::TextureOptions::LINEAR)
        });
        self.logo_cache = Some((cle, tex.clone()));
        tex
    }

    /// Dessine le logo (ou le repère neutre) sur `taille` points de haut.
    fn dessine_logo(&mut self, ui: &mut egui::Ui, taille: f32) {
        if let Some(t) = self.logo_texture(ui.ctx()) {
            let [w, h] = t.size();
            let ratio = w as f32 / h.max(1) as f32;
            ui.add(egui::Image::new(&t).fit_to_exact_size(egui::vec2((taille * ratio).min(taille * 3.0), taille)));
        } else {
            let (r, _) = ui.allocate_exact_size(egui::vec2(taille, taille), egui::Sense::hover());
            ui.painter().rect_filled(r, taille * 0.2, ACCENT);
            ui.painter().rect_filled(r.shrink(taille / 3.0), 2.0, Color32::WHITE);
        }
    }

    /// Copie l'image choisie dans le dossier de la base (pour qu'elle suive les sauvegardes et Docker).
    fn enregistre_logo(&mut self, cle: &str, source: &Path) -> Result<(), String> {
        image::open(source).map_err(|e| format!("Image illisible : {e}"))?;
        let ext = source.extension().and_then(|e| e.to_str()).unwrap_or("png").to_ascii_lowercase();
        let dossier = db_path().parent().map(|p| p.join("logos")).unwrap_or_else(|| PathBuf::from("logos"));
        std::fs::create_dir_all(&dossier).map_err(|e| e.to_string())?;
        let cible = dossier.join(format!("{cle}.{ext}"));
        std::fs::copy(source, &cible).map_err(|e| e.to_string())?;
        let v = cible.to_string_lossy().to_string();
        self.db.set_param(cle, &v)?;
        self.params.insert(cle.into(), v);
        self.logo_cache = None;
        Ok(())
    }

    fn p(&self, k: &str) -> String {
        self.params.get(k).cloned().unwrap_or_default()
    }

    fn entete(&self) -> Entete {
        let lines = |k: &str| self.p(k).lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect::<Vec<_>>();
        Entete {
            etablissement: self.etablissement(),
            logo: self.logo_chemin("logo"),
            logo2: self.logo_chemin("logo2"),
            expediteur: lines("expediteur"),
            pied: lines("pied"),
            conditions: lines("conditions"),
            mention_tva: self.p("tva"),
            iban: self.p("iban"),
            bic: self.p("bic"),
            banque: self.p("banque"),
            ville: self.p("ville"),
        }
    }

    fn docs_dir(&self, sub: &str) -> PathBuf {
        PathBuf::from(self.p("dossier_documents")).join(sub)
    }

    fn reload(&mut self) {
        macro_rules! load {
            ($f:ident, $m:ident) => {
                match self.db.$m() {
                    Ok(v) => self.$f = v,
                    Err(e) => self.msg = Some((format!("Erreur de lecture : {e}"), true)),
                }
            };
        }
        load!(clients, clients);
        load!(motifs, motifs);
        load!(tarifs, tarifs);
        load!(devis, devis_list);
        load!(factures, factures);
        load!(contrats, contrats);
        load!(charges, charges);
        load!(labels, charge_labels);
        load!(previsions, previsions);
        load!(documents, documents);
    }

    fn ok(&mut self, m: impl Into<String>) {
        self.msg = Some((m.into(), false));
    }
    fn err(&mut self, m: impl Into<String>) {
        self.msg = Some((m.into(), true));
    }

    fn client(&self, id: i64) -> Option<&Client> {
        self.clients.iter().find(|c| c.id == id)
    }
    fn client_nom(&self, id: i64) -> String {
        self.client(id).map(|c| c.nom.clone()).unwrap_or_else(|| format!("Client {id}"))
    }
    fn motif(&self, code: Option<i64>) -> Option<&Motif> {
        code.and_then(|c| self.motifs.iter().find(|m| m.code == c))
    }
    fn motif_fr(&self, code: Option<i64>) -> String {
        self.motif(code).map(|m| m.fr.clone()).unwrap_or_default()
    }
    fn devis_by_id(&self, id: i64) -> Option<&Devis> {
        self.devis.iter().find(|d| d.id == id)
    }
    fn calc(&self, d: &Devis) -> pricing::Calcul {
        pricing::calcule(d, &self.tarifs, &self.regles)
    }
    fn facture_sum(&self, devis_id: i64, genre: Option<&str>) -> f64 {
        self.factures
            .iter()
            .filter(|f| f.devis_id == devis_id && f.statut != "annulee" && genre.map(|g| f.genre == g).unwrap_or(true))
            .map(|f| f.montant)
            .sum()
    }
    fn paye_sum(&self, devis_id: i64) -> f64 {
        self.factures.iter().filter(|f| f.devis_id == devis_id && f.statut == "payee").map(|f| f.montant).sum()
    }

    // ------------------------------------------------------------ démonstration
    fn seed_demo(&mut self) {
        let t = self.today;
        let clients = [
            ("Compagnie du Petit Pont", "Claire Martin", "contact@petitpont.example", "Hauptstrasse 12", "1090", "Wien", "AT"),
            ("Ensemble Vocal Aurore", "Lukas Berger", "chor@aurore.example", "Ringweg 4", "1010", "Wien", "AT"),
            ("Association Danse Libre", "Nora Petit", "info@danselibre.example", "Gartengasse 8", "1050", "Wien", "AT"),
            ("Festival Exemple", "Paul Durand", "paul@festival.example", "Rue des Arts 3", "75011", "Paris", "FR"),
            ("Ciné-club du Quartier", "Anna Weiss", "cine@club.example", "", "1090", "Wien", "AT"),
        ];
        for (i, c) in clients.iter().enumerate() {
            let _ = self.db.save_client(&Client {
                id: 10 + i as i64,
                nom: c.0.into(),
                contact: c.1.into(),
                email: c.2.into(),
                adresse: c.3.into(),
                code_postal: c.4.into(),
                ville: c.5.into(),
                pays: c.6.into(),
                ..Default::default()
            });
        }
        self.reload();
        let mk = |client: i64, decal: i64, motif: i64, studio: f64, foyer: f64, statut: &str, n_jours: i64| {
            let mut d = Devis::nouveau(t - chrono::Duration::days(40 - decal));
            d.client_id = client;
            d.motif_code = Some(motif);
            d.studio = studio;
            d.foyer = foyer;
            d.statut = statut.into();
            d.jours = (0..n_jours).map(|k| t + chrono::Duration::days(decal + k)).collect();
            d
        };
        let mut list = vec![
            mk(10, 12, 101, 3.0, 0.0, "accepte", 3),
            mk(11, 25, 104, 9.0, 0.0, "accepte", 1),
            mk(12, 33, 102, 2.0, 0.0, "envoye", 2),
            mk(13, 48, 106, 0.0, 1.0, "brouillon", 1),
            mk(14, -20, 107, 1.0, 0.0, "accepte", 1),
            mk(11, -60, 105, 9.0, 0.0, "accepte", 1),
        ];
        list[0].tapis = true;
        list[0].repetitions = vec![t + chrono::Duration::days(11)];
        list[1].lignes.push(Ligne { id: 0, fr: "Chambre".into(), de: "Zimmer".into(), quantite: 2.0, prix_unitaire: 70.0 });
        list[2].reunion = 1.0;
        for d in list.iter_mut() {
            d.total = self.calc(d).total;
            d.numero = pricing::numero_devis(d.version, d.date_devis, d.client_id);
            if d.statut == "accepte" {
                d.date_signature = Some(d.date_devis + chrono::Duration::days(5));
            }
            let _ = self.db.save_devis(d);
        }
        self.reload();
        let ds = self.devis.clone();
        for d in ds.iter().filter(|d| d.statut == "accepte") {
            let c = self.calc(d);
            let num = self.db.next_facture_numero(t.year());
            let paid = d.client_id == 14 || d.client_id == 10;
            let _ = self.db.insert_facture(&Facture {
                id: 0,
                numero: num,
                devis_id: d.id,
                genre: "acompte".into(),
                date_facture: d.date_signature.unwrap_or(t),
                echeance: d.date_signature.unwrap_or(t) + chrono::Duration::days(30),
                montant: c.acompte,
                statut: if paid { "payee".into() } else { "emise".into() },
                date_paiement: if paid { Some(t) } else { None },
                notes: String::new(),
                docx: None,
                pdf: None,
            });
        }
        for (k, (i, m, l)) in [("Produits ménagers", 85.5, "Ménage"), ("Ampoules scène", 120.0, "Matériel"), ("Entretien rideaux", 340.0, "Entretien")].iter().enumerate() {
            let _ = self.db.insert_charge(&Charge { id: 0, jour: t - chrono::Duration::days(10 * k as i64), intitule: i.to_string(), montant: *m, label: l.to_string() });
        }
        let _ = self.db.insert_prevision(&Prevision { id: 0, annee: t.year() as i64, libelle: "Saison théâtre".into(), montant: 12000.0 });
    }

    // ============================================================ UI
    fn nav(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("nav").exact_width(218.0).resizable(false).show(ctx, |ui| {
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                self.dessine_logo(ui, 34.0);
                ui.vertical(|ui| {
                    ui.add(egui::Label::new(RichText::new(self.etablissement()).strong().size(16.0)).wrap());
                    ui.label(RichText::new("Locations · devis · factures").small().color(GRIS));
                });
            });
            ui.add_space(14.0);
            ui.separator();
            ui.add_space(6.0);
            for (pg, icon, name) in PAGES {
                if !self.page_permise(pg) {
                    continue;
                }
                let sel = self.page == pg;
                let txt = RichText::new(format!("{icon}  {name}")).size(14.5);
                let txt = if sel { txt.color(Color32::WHITE).strong() } else { txt };
                let b = egui::Button::new(txt).fill(if sel { ACCENT } else { Color32::TRANSPARENT }).min_size(egui::vec2(200.0, 32.0)).corner_radius(6.0).stroke(egui::Stroke::NONE);
                if ui.add(b).clicked() {
                    self.page = pg;
                    self.msg = None;
                }
                ui.add_space(2.0);
            }
            let mut deconnexion = false;
            let mut ouvrir_compte = false;
            ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                ui.add_space(8.0);
                let info = if self.demo { "Mode démonstration (base en mémoire)".to_string() } else { format!("{} clients · {} devis", self.clients.len(), self.devis.len()) };
                ui.label(RichText::new(info).small().color(GRIS));
                ui.label(RichText::new(format!("Aujourd'hui : {}", pricing::date_fr(self.today))).small().color(GRIS));
                if let Some(u) = &self.session {
                    ui.add_space(4.0);
                    // disposition de bas en haut : le premier ajouté est le plus bas
                    if ui.add(egui::Button::new(RichText::new("🚪 Se déconnecter").small()).min_size(egui::vec2(200.0, 0.0))).clicked() {
                        deconnexion = true;
                    }
                    if ui.add(egui::Button::new(RichText::new("🔑 Mon compte").small()).min_size(egui::vec2(200.0, 0.0))).clicked() {
                        ouvrir_compte = true;
                    }
                    let nom = if u.nom.is_empty() { u.login.clone() } else { u.nom.clone() };
                    ui.label(RichText::new(format!("{} · {}", nom, u.role.libelle())).small().strong());
                    ui.separator();
                }
            });
            if deconnexion {
                self.deconnecte("Vous êtes déconnecté.");
            }
            if ouvrir_compte {
                self.mon_compte = Some(FormCompte::default());
            }
        });
    }

    // ------------------------------------------------------------ sécurité : session, connexion, comptes
    fn role(&self) -> Role {
        self.session.as_ref().map(|u| u.role).unwrap_or(Role::Lecture)
    }

    fn page_permise(&self, p: Page) -> bool {
        match p {
            Page::Parametres | Page::Comptes => self.role() == Role::Admin,
            Page::Lots => self.role() != Role::Lecture,
            _ => true,
        }
    }

    /// Minutes d'inactivité avant le verrouillage automatique (0 = jamais).
    fn verrou_minutes(&self) -> u64 {
        self.p("verrou_minutes").trim().parse().unwrap_or(30)
    }

    fn deconnecte(&mut self, msg: &str) {
        self.session = None;
        self.db.role = Some(Role::Lecture);
        self.connexion = FormCompte { erreur: msg.into(), ..Default::default() };
        self.client_edit = None;
        self.devis_edit = None;
        self.contrat_form = None;
        self.mon_compte = None;
        self.confirm = None;
        self.page = Page::Tableau;
    }

    fn ouvre_session(&mut self, u: Utilisateur) {
        self.db.role = Some(u.role);
        self.derniere_activite = std::time::Instant::now();
        let nom = if u.nom.is_empty() { u.login.clone() } else { u.nom.clone() };
        self.session = Some(u);
        self.connexion = FormCompte::default();
        self.page = Page::Tableau;
        self.reload();
        self.ok(format!("Bienvenue {nom}."));
    }

    /// Écran de connexion (ou de création du premier compte administrateur).
    fn ui_connexion(&mut self, ctx: &egui::Context) {
        let premier = self.db.nb_utilisateurs() == 0;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::from_rgb(246, 244, 242))).show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() * 0.16).max(20.0));
                Self::white_frame().inner_margin(egui::Margin::symmetric(36, 28)).show(ui, |ui| {
                    ui.set_width(380.0);
                    ui.horizontal(|ui| {
                        self.dessine_logo(ui, 44.0);
                        ui.add(egui::Label::new(RichText::new(self.etablissement()).size(21.0).strong()).wrap());
                    });
                    ui.add_space(10.0);
                    let f = &mut self.connexion;
                    let mut valider = false;
                    if premier {
                        ui.label(RichText::new("Première utilisation : créez le compte administrateur").strong());
                        ui.label(RichText::new("Il pourra ensuite créer les autres comptes et choisir leurs droits.").small().color(GRIS));
                        ui.add_space(8.0);
                    } else {
                        ui.label(RichText::new("Connexion").size(17.0).strong());
                        ui.add_space(6.0);
                    }
                    let champ = |ui: &mut egui::Ui, label: &str, v: &mut String, mdp: bool| -> egui::Response {
                        ui.label(RichText::new(label).color(GRIS));
                        ui.add(
                            egui::TextEdit::singleline(v)
                                .password(mdp)
                                .desired_width(f32::INFINITY)
                                .font(egui::FontId::proportional(16.0))
                                .margin(egui::vec2(10.0, 7.0)),
                        )
                    };
                    let r1 = champ(ui, "Identifiant", &mut f.login, false);
                    if premier {
                        champ(ui, "Nom affiché (facultatif)", &mut f.nom, false);
                    }
                    let r2 = champ(ui, "Mot de passe", &mut f.mdp, true);
                    let entree = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if premier {
                        let r3 = champ(ui, "Confirmer le mot de passe", &mut f.mdp2, true);
                        ui.label(RichText::new(format!("Au moins {} caractères, avec lettres et chiffres.", crate::comptes::MDP_MIN)).small().color(GRIS));
                        if r3.lost_focus() && entree {
                            valider = true;
                        }
                    } else if (r2.lost_focus() || r1.lost_focus()) && entree {
                        valider = true;
                    }
                    if f.login.is_empty() && !r1.has_focus() && !r2.has_focus() {
                        r1.request_focus();
                    }
                    ui.add_space(10.0);
                    let txt = if premier { "Créer le compte et entrer" } else { "Se connecter" };
                    if ui.add(primary(txt).min_size(egui::vec2(ui.available_width(), 36.0))).clicked() {
                        valider = true;
                    }
                    if !f.erreur.is_empty() {
                        ui.add_space(6.0);
                        let col = if f.erreur.starts_with("Vous êtes déconnecté") || f.erreur.starts_with("Session verrouillée") { GRIS } else { ACCENT };
                        ui.label(RichText::new(&f.erreur).color(col));
                    }
                    if valider {
                        let f = self.connexion.clone();
                        let r = if premier {
                            if f.mdp != f.mdp2 {
                                Err("Les deux mots de passe ne sont pas identiques.".to_string())
                            } else {
                                self.db.cree_utilisateur(&f.login, &f.nom, &f.mdp, Role::Admin).and_then(|_| self.db.connexion(&f.login, &f.mdp))
                            }
                        } else {
                            self.db.connexion(&f.login, &f.mdp)
                        };
                        match r {
                            Ok(u) => self.ouvre_session(u),
                            Err(e) => {
                                self.connexion.erreur = e;
                                self.connexion.mdp.clear();
                                self.connexion.mdp2.clear();
                            }
                        }
                    }
                });
            });
        });
    }

    /// Fenêtre « Mon compte » : changer son mot de passe.
    fn fenetre_mon_compte(&mut self, ctx: &egui::Context) {
        let Some(mut f) = self.mon_compte.take() else { return };
        let Some(u) = self.session.clone() else { return };
        let mut ouvert = true;
        let mut valider = false;
        egui::Window::new("🔑 Mon compte").collapsible(false).resizable(false).open(&mut ouvert).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label(format!("Identifiant : {}   ·   Rôle : {} ({})", u.login, u.role.libelle(), u.role.description()));
            ui.add_space(8.0);
            ui.label(RichText::new("Changer mon mot de passe").strong());
            egui::Grid::new("gmdp").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                ui.label("Mot de passe actuel");
                ui.add(egui::TextEdit::singleline(&mut f.ancien).password(true).desired_width(240.0));
                ui.end_row();
                ui.label("Nouveau mot de passe");
                ui.add(egui::TextEdit::singleline(&mut f.mdp).password(true).desired_width(240.0));
                ui.end_row();
                ui.label("Confirmer");
                ui.add(egui::TextEdit::singleline(&mut f.mdp2).password(true).desired_width(240.0));
                ui.end_row();
            });
            if ui.add(primary("Enregistrer le nouveau mot de passe")).clicked() {
                valider = true;
            }
            if !f.erreur.is_empty() {
                ui.label(RichText::new(&f.erreur).color(ACCENT));
            }
        });
        if valider {
            let r = if u.id == 0 {
                Err("Compte de démonstration : rien à changer.".to_string())
            } else if f.mdp != f.mdp2 {
                Err("Les deux mots de passe ne sont pas identiques.".to_string())
            } else {
                self.db.change_mdp(u.id, Some(&f.ancien), &f.mdp)
            };
            match r {
                Ok(()) => {
                    self.ok("Mot de passe changé.");
                    return;
                }
                Err(e) => f.erreur = e,
            }
        }
        if ouvert {
            self.mon_compte = Some(f);
        }
    }

    /// Page « Comptes utilisateurs » (administrateurs).
    fn ui_comptes(&mut self, ui: &mut egui::Ui) {
        Self::title(ui, "Comptes utilisateurs", "Qui peut se connecter, et avec quels droits. Les mots de passe sont chiffrés (Argon2).");
        if self.role() != Role::Admin {
            ui.label(RichText::new("Réservé aux administrateurs.").color(ACCENT));
            return;
        }
        self.comptes = self.db.utilisateurs().unwrap_or_default();
        let moi = self.session.as_ref().map(|u| u.id).unwrap_or(-1);
        let mut maj: Option<(i64, String, Role, bool)> = None;
        let mut supprimer: Option<(i64, String)> = None;
        let mut reinit: Option<(i64, String)> = None;
        egui::ScrollArea::vertical().id_salt("comptes").show(ui, |ui| {
            Self::white_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Rôles").strong());
                for r in Role::TOUS {
                    ui.label(RichText::new(format!("• {} : {}", r.libelle(), r.description())).color(GRIS));
                }
            });
            ui.add_space(8.0);
            egui::Grid::new("gcomptes").striped(true).num_columns(6).spacing([14.0, 8.0]).show(ui, |ui| {
                for t in ["Identifiant", "Nom", "Rôle", "Actif", "Dernière connexion", ""] {
                    ui.strong(t);
                }
                ui.end_row();
                for u in self.comptes.clone() {
                    let mut nom = u.nom.clone();
                    let mut role = u.role;
                    let mut actif = u.actif;
                    ui.label(RichText::new(&u.login).monospace().strong());
                    let rn = ui.add(egui::TextEdit::singleline(&mut nom).desired_width(170.0));
                    egui::ComboBox::from_id_salt(("role", u.id)).selected_text(role.libelle()).show_ui(ui, |ui| {
                        for r in Role::TOUS {
                            ui.selectable_value(&mut role, r, r.libelle());
                        }
                    });
                    ui.add_enabled(u.id != moi, egui::Checkbox::new(&mut actif, "")).on_disabled_hover_text("Vous ne pouvez pas désactiver votre propre compte");
                    ui.label(u.dernier_acces.clone().unwrap_or_else(|| "jamais".into()));
                    ui.horizontal(|ui| {
                        if ui.small_button("Nouveau mot de passe").clicked() {
                            reinit = Some((u.id, u.login.clone()));
                        }
                        if ui.add_enabled(u.id != moi, egui::Button::new("🗑").small()).clicked() {
                            supprimer = Some((u.id, u.login.clone()));
                        }
                    });
                    ui.end_row();
                    if role != u.role || actif != u.actif || (rn.lost_focus() && nom != u.nom) {
                        maj = Some((u.id, nom, role, actif));
                    }
                }
            });
            ui.add_space(14.0);
            Self::white_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Ajouter un compte").strong());
                let f = &mut self.nouveau_compte;
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut f.login).hint_text("identifiant").desired_width(150.0));
                    ui.add(egui::TextEdit::singleline(&mut f.nom).hint_text("nom affiché").desired_width(170.0));
                    ui.add(egui::TextEdit::singleline(&mut f.mdp).hint_text("mot de passe provisoire").password(true).desired_width(190.0));
                    let mut r = f.role.unwrap_or(Role::Gestion);
                    egui::ComboBox::from_id_salt("nouveau_role").selected_text(r.libelle()).show_ui(ui, |ui| {
                        for x in Role::TOUS {
                            ui.selectable_value(&mut r, x, x.libelle());
                        }
                    });
                    f.role = Some(r);
                });
                if ui.add(primary("➕ Créer le compte")).clicked() {
                    let f = self.nouveau_compte.clone();
                    match self.db.cree_utilisateur(&f.login, &f.nom, &f.mdp, f.role.unwrap_or(Role::Gestion)) {
                        Ok(_) => {
                            self.ok(format!("Compte « {} » créé. Communiquez-lui son mot de passe provisoire : il pourra le changer dans « Mon compte ».", f.login.trim().to_lowercase()));
                            self.nouveau_compte = FormCompte { role: f.role, ..Default::default() };
                        }
                        Err(e) => self.nouveau_compte.erreur = e,
                    }
                }
                if !self.nouveau_compte.erreur.is_empty() {
                    ui.label(RichText::new(&self.nouveau_compte.erreur).color(ACCENT));
                }
            });
            ui.add_space(14.0);
            Self::white_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Sécurité").strong());
                ui.horizontal(|ui| {
                    ui.label("Verrouillage automatique après");
                    let v = self.params.entry("verrou_minutes".into()).or_insert_with(|| "30".into());
                    let r = ui.add(egui::TextEdit::singleline(v).desired_width(50.0));
                    ui.label("minutes sans activité (0 = jamais)");
                    if r.lost_focus() {
                        let v = v.clone();
                        let _ = self.db.set_param("verrou_minutes", &v);
                    }
                });
                ui.label(
                    RichText::new(format!(
                        "Après {} essais manqués en {} minutes, un compte est bloqué {} minutes.",
                        crate::comptes::ESSAIS_MAX,
                        crate::comptes::BLOCAGE_MINUTES,
                        crate::comptes::BLOCAGE_MINUTES
                    ))
                    .color(GRIS),
                );
                ui.add_space(6.0);
                ui.label(RichText::new("Dernières connexions").strong());
                for (login, quand, ok) in self.db.journal_connexions(12) {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(if ok { "✔" } else { "✖" }).color(if ok { VERT } else { ACCENT }));
                        ui.label(RichText::new(quand).monospace().small());
                        ui.label(login);
                    });
                }
            });
        });
        if let Some((id, nom, role, actif)) = maj {
            match self.db.modifie_utilisateur(id, &nom, role, actif) {
                Ok(()) => self.ok("Compte mis à jour."),
                Err(e) => self.err(e),
            }
        }
        if let Some((id, login)) = supprimer {
            self.confirm = Some((format!("Supprimer le compte « {login} » ?"), Action::SupprimeCompte(id)));
        }
        if let Some((id, login)) = reinit {
            let mdp = mot_de_passe_provisoire();
            match self.db.change_mdp(id, None, &mdp) {
                Ok(()) => self.ok(format!("Nouveau mot de passe provisoire de « {login} » : {mdp}  (à lui communiquer ; il pourra le changer dans « Mon compte »)")),
                Err(e) => self.err(e),
            }
        }
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        if let Some((m, is_err)) = self.msg.clone() {
            egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let col = if is_err { ACCENT } else { VERT };
                    ui.label(RichText::new(if is_err { "⚠" } else { "✔" }).color(col));
                    ui.label(RichText::new(m).color(col));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("✖").clicked() {
                            self.msg = None;
                        }
                    });
                });
            });
        }
    }

    fn title(ui: &mut egui::Ui, t: &str, sub: &str) {
        ui.add_space(6.0);
        ui.label(RichText::new(t).size(24.0).strong());
        if !sub.is_empty() {
            ui.label(RichText::new(sub).color(GRIS));
        }
        ui.add_space(8.0);
    }

    fn card(ui: &mut egui::Ui, label: &str, value: &str, color: Color32, note: &str) {
        egui::Frame::new()
            .fill(Color32::WHITE)
            .stroke(egui::Stroke::new(1.0_f32, Color32::from_gray(222)))
            .corner_radius(10.0)
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.set_width(172.0);
                ui.set_height(72.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(label).color(GRIS));
                    ui.label(RichText::new(value).size(23.0).strong().color(color));
                    if !note.is_empty() {
                        ui.label(RichText::new(note).small().color(GRIS));
                    }
                });
            });
    }

    fn white_frame() -> egui::Frame {
        egui::Frame::new().fill(Color32::WHITE).corner_radius(10.0).inner_margin(12.0).stroke(egui::Stroke::new(1.0_f32, Color32::from_gray(222)))
    }

    // ------------------------------------------------------------ tableau de bord
    fn ui_tableau(&mut self, ui: &mut egui::Ui) {
        Self::title(ui, "Tableau de bord", "Vue d'ensemble des locations, du chiffre d'affaires et des encaissements.");
        let an = self.today.year();
        let acceptes: Vec<&Devis> = self.devis.iter().filter(|d| d.statut == "accepte" && d.exercice() == an).collect();
        let ca: f64 = acceptes.iter().map(|d| d.total).sum();
        let attente: Vec<&Devis> = self.devis.iter().filter(|d| d.statut == "envoye" || d.statut == "brouillon").collect();
        let a_encaisser: f64 = self.factures.iter().filter(|f| f.statut == "emise").map(|f| f.montant).sum();
        let en_retard = self.factures.iter().filter(|f| f.statut == "emise" && f.echeance < self.today).count();
        let charges: f64 = self.charges.iter().filter(|c| c.jour.year() == an).map(|c| c.montant).sum();
        ui.horizontal_wrapped(|ui| {
            Self::card(ui, &format!("Recettes {an}"), &euros(ca), ACCENT, &format!("{} locations acceptées", acceptes.len()));
            Self::card(ui, "Devis en attente", &attente.len().to_string(), ORANGE, &euros(attente.iter().map(|d| d.total).sum()));
            Self::card(ui, "À encaisser", &euros(a_encaisser), if en_retard > 0 { ACCENT } else { VERT }, &format!("{en_retard} facture(s) en retard"));
            {
                let passes: Vec<f64> = self
                    .devis
                    .iter()
                    .filter(|d| d.statut == "accepte" && d.dernier_jour().map(|f| f < self.today).unwrap_or(false))
                    .map(|d| d.total - self.paye_sum(d.id))
                    .filter(|r| *r > 0.01)
                    .collect();
                let s: f64 = passes.iter().sum();
                Self::card(ui, "À payer (passés)", &euros(s), if s > 0.0 { ACCENT } else { VERT }, &format!("{} événement(s) non soldé(s)", passes.len()));
            }
            Self::card(ui, &format!("Résultat {an}"), &euros(ca - charges), VERT, &format!("charges : {}", euros(charges)));
        });
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if ui.add(primary("➕ Nouveau devis")).clicked() {
                self.page = Page::Devis;
                self.devis_edit = Some(Devis::nouveau(self.today));
            }
            if ui.button("👤 Nouveau client").clicked() {
                self.page = Page::Clients;
                self.client_edit = Some(Client::default());
            }
            if ui.button("📋 Saisir une charge").clicked() {
                self.page = Page::Charges;
            }
        });
        ui.add_space(14.0);

        let mut prochains: Vec<(NaiveDate, Devis)> = self
            .devis
            .iter()
            .filter(|d| d.statut == "accepte")
            .filter_map(|d| d.jours.iter().filter(|j| **j >= self.today).min().map(|j| (*j, d.clone())))
            .collect();
        prochains.sort_by_key(|p| p.0);
        let mut todo: Vec<(Color32, String)> = vec![];
        if self.p("expediteur").trim() == EXPEDITEUR_A_COMPLETER || self.p("pied").contains("à compléter") {
            todo.push((ACCENT, "Compléter l'en-tête et le pied de page des devis et factures (Paramètres)".into()));
        }
        for f in self.factures.iter().filter(|f| f.statut == "emise") {
            if let Some(d) = self.devis_by_id(f.devis_id) {
                let late = f.echeance < self.today;
                let quand = if late { format!("· en retard depuis le {}", pricing::date_fr(f.echeance)) } else { format!("· échéance {}", pricing::date_fr(f.echeance)) };
                todo.push((if late { ACCENT } else { ORANGE }, format!("Facture {} ({}) — {} — {} {}", f.numero, genre_facture_txt(&f.genre), self.client_nom(d.client_id), euros(f.montant), quand)));
            }
        }
        for d in self.devis.iter().filter(|d| d.statut == "accepte") {
            let a_venir = d.premier_jour().map(|j| j >= self.today).unwrap_or(false);
            if a_venir && self.facture_sum(d.id, None) < 0.01 {
                todo.push((ORANGE, format!("Devis {} accepté sans facture d'acompte — {}", d.numero, self.client_nom(d.client_id))));
            }
            if a_venir && !self.contrats.iter().any(|c| c.devis_id == d.id) {
                todo.push((GRIS, format!("Contrat à générer pour {} — {}", d.numero, self.client_nom(d.client_id))));
            }
        }
        for d in self.devis.iter().filter(|d| d.statut == "envoye") {
            let fin = pricing::add_months(d.date_devis, self.regles.validite_mois);
            if fin < self.today {
                todo.push((GRIS, format!("Devis {} expiré le {} (sans réponse)", d.numero, pricing::date_fr(fin))));
            }
        }

        // événements passés pas encore entièrement payés (les plus anciens d'abord)
        let mut a_payer: Vec<(NaiveDate, f64, Devis)> = self
            .devis
            .iter()
            .filter(|d| d.statut == "accepte" && d.total > 0.0)
            .filter_map(|d| {
                let fin = d.dernier_jour()?;
                let reste = d.total - self.paye_sum(d.id);
                (fin < self.today && reste > 0.01).then(|| (fin, reste, d.clone()))
            })
            .collect();
        a_payer.sort_by_key(|p| p.0);
        let total_a_payer: f64 = a_payer.iter().map(|p| p.1).sum();

        let mut open = None;
        ui.columns(3, |cols| {
            // ---- À venir : paiement et contrat de chaque location
            let ui = &mut cols[0];
            ui.label(RichText::new("À venir").size(16.0).strong());
            ui.label(RichText::new("Paiement et contrat de chaque location").small().color(GRIS));
            ui.add_space(4.0);
            if prochains.is_empty() {
                ui.label(RichText::new("Aucune location à venir.").color(GRIS));
            }
            egui::ScrollArea::vertical().id_salt("avenir").max_height(520.0).show(ui, |ui| {
                for (j, d) in prochains.iter().take(15) {
                    Self::white_frame().inner_margin(8.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(pricing::date_fr(*j)).strong().color(ACCENT));
                            ui.label(RichText::new(self.client_nom(d.client_id)).strong());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Ouvrir").clicked() {
                                    open = Some(d.clone());
                                }
                                ui.label(euros(d.total));
                            });
                        });
                        let (tp, cp) = self.etat_paiement(d);
                        let (tc, cc) = self.etat_contrat(d);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Paiement :").small().color(GRIS));
                            ui.label(RichText::new(tp).small().strong().color(cp));
                            ui.label(RichText::new("· Contrat :").small().color(GRIS));
                            ui.label(RichText::new(tc).small().strong().color(cc));
                        });
                        ui.label(RichText::new(format!("{} · {} · {}", d.numero, pricing::lieu(d, &self.regles.nom_lieu).0, self.motif_fr(d.motif_code))).small().color(GRIS));
                    });
                    ui.add_space(3.0);
                }
            });

            // ---- À payer : événements passés non soldés
            let ui = &mut cols[1];
            ui.label(RichText::new("À payer").size(16.0).strong());
            ui.label(RichText::new(format!("Événements passés non soldés · {}", euros(total_a_payer))).small().color(GRIS));
            ui.add_space(4.0);
            if a_payer.is_empty() {
                ui.label(RichText::new("Tout est payé. 👍").color(VERT));
            }
            egui::ScrollArea::vertical().id_salt("apayer").max_height(520.0).show(ui, |ui| {
                for (fin, reste, d) in a_payer.iter().take(40) {
                    let verrou = est_verrouille(d, self.today);
                    Self::white_frame().inner_margin(8.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(pricing::date_fr(*fin)).strong().color(if verrou { ACCENT } else { ORANGE }));
                            ui.label(RichText::new(self.client_nom(d.client_id)).strong());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Ouvrir").clicked() {
                                    open = Some(d.clone());
                                }
                                ui.label(RichText::new(format!("reste {}", euros(*reste))).strong().color(ACCENT));
                            });
                        });
                        let (tp, cp) = self.etat_paiement(d);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(tp).small().color(cp));
                            if verrou {
                                ui.label(RichText::new("· 🔒 passé depuis plus d'un mois").small().color(ACCENT));
                            }
                        });
                        ui.label(RichText::new(format!("{} · total {}", d.numero, euros(d.total))).small().color(GRIS));
                    });
                    ui.add_space(3.0);
                }
            });

            let ui = &mut cols[2];
            ui.label(RichText::new("À suivre").size(16.0).strong());
            ui.add_space(4.0);
            if todo.is_empty() {
                ui.label(RichText::new("Rien en attente. 👍").color(VERT));
            }
            egui::ScrollArea::vertical().id_salt("todo").max_height(420.0).show(ui, |ui| {
                for (c, t) in todo.iter().take(40) {
                    ui.horizontal_top(|ui| {
                        ui.label(RichText::new("•").color(*c));
                        ui.add(egui::Label::new(t.as_str()).wrap());
                    });
                    ui.add_space(2.0);
                }
            });
        });
        if let Some(d) = open {
            self.devis_edit = Some(d);
            self.page = Page::Devis;
        }
    }

    // ------------------------------------------------------------ clients
    fn ui_clients(&mut self, ui: &mut egui::Ui) {
        if self.client_edit.is_some() {
            self.ui_client_form(ui);
            return;
        }
        Self::title(ui, "Dossier clients", "Associations, entreprises et contacts.");
        ui.horizontal(|ui| {
            ui.label("🔍");
            ui.add(egui::TextEdit::singleline(&mut self.client_search).hint_text("Rechercher un nom, un contact, une ville…").desired_width(320.0));
            if ui.add(primary("➕ Nouveau client")).clicked() {
                self.client_edit = Some(Client::default());
            }
        });
        ui.add_space(6.0);
        let q = docx::norm(&self.client_search);
        let list: Vec<Client> = self
            .clients
            .iter()
            .filter(|c| q.is_empty() || docx::norm(&format!("{} {} {} {} {}", c.id, c.nom, c.contact, c.email, c.ville)).contains(&q))
            .cloned()
            .collect();
        let counts: std::collections::HashMap<i64, usize> = self.devis.iter().fold(Default::default(), |mut m, d| {
            *m.entry(d.client_id).or_default() += 1;
            m
        });
        let mut edit = None;
        let avail = ui.available_height() - if self.client_edit.is_some() { 300.0 } else { 10.0 };
        ui.push_id("tclients", |ui| {
            { ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate); }
            TableBuilder::new(ui)
                .striped(true)
                .max_scroll_height(avail.max(160.0))
                .column(Column::exact(46.0))
                .column(Column::remainder().at_least(180.0).clip(true))
                .column(Column::exact(150.0).clip(true))
                .column(Column::exact(190.0).clip(true))
                .column(Column::exact(110.0).clip(true))
                .column(Column::exact(110.0).clip(true))
                .column(Column::exact(50.0))
                .column(Column::exact(80.0))
                .header(24.0, |mut h| {
                    for t in ["N°", "Association / entreprise", "Contact", "Email", "Téléphone", "Ville", "Devis", ""] {
                        h.col(|ui| {
                            ui.strong(t);
                        });
                    }
                })
                .body(|body| {
                    body.rows(24.0, list.len(), |mut row| {
                        let c = &list[row.index()];
                        row.col(|ui| {
                            ui.label(c.id.to_string());
                        });
                        row.col(|ui| {
                            ui.label(&c.nom);
                        });
                        row.col(|ui| {
                            ui.label(&c.contact);
                        });
                        row.col(|ui| {
                            ui.label(&c.email);
                        });
                        row.col(|ui| {
                            ui.label(&c.telephone);
                        });
                        row.col(|ui| {
                            ui.label(format!("{} {}", c.ville, c.pays));
                        });
                        row.col(|ui| {
                            ui.label(counts.get(&c.id).copied().unwrap_or(0).to_string());
                        });
                        row.col(|ui| {
                            if ui.small_button("Modifier").clicked() {
                                edit = Some(c.clone());
                            }
                        });
                    });
                });
        });
        if let Some(c) = edit {
            self.client_edit = Some(c);
        }
    }

    /// Champ de saisie aéré : libellé au-dessus, grande zone de texte.
    fn champ(ui: &mut egui::Ui, label: &str, val: &mut String, width: f32, hint: &str) {
        ui.vertical(|ui| {
            ui.label(RichText::new(label).color(GRIS));
            ui.add_space(2.0);
            ui.add(
                egui::TextEdit::singleline(val)
                    .desired_width(width)
                    .hint_text(hint)
                    .font(egui::FontId::proportional(16.0))
                    .margin(egui::vec2(10.0, 8.0)),
            );
        });
    }

    fn section(ui: &mut egui::Ui, titre: &str) {
        ui.add_space(10.0);
        ui.label(RichText::new(titre).strong().size(15.5).color(ACCENT));
        ui.add_space(4.0);
    }

    /// Fiche client en pleine page, champs espacés et regroupés.
    fn ui_client_form(&mut self, ui: &mut egui::Ui) {
        let Some(mut c) = self.client_edit.take() else { return };
        let mut keep = true;
        ui.horizontal(|ui| {
            if ui.button("⬅ Liste des clients").clicked() {
                keep = false;
            }
            let titre = if c.id == 0 { format!("Nouveau client (N° {})", self.db.next_client_id()) } else { format!("Client N° {} — {}", c.id, c.nom) };
            ui.label(RichText::new(titre).size(22.0).strong());
        });
        ui.add_space(10.0);
        egui::ScrollArea::vertical().id_salt("client_form").show(ui, |ui| {
            Self::white_frame().inner_margin(egui::Margin::symmetric(28, 20)).show(ui, |ui| {
                ui.set_width(ui.available_width().min(980.0));
                let large = 420.0;
                ui.spacing_mut().item_spacing = egui::vec2(28.0, 14.0);
                Self::section(ui, "Organisation");
                ui.horizontal_wrapped(|ui| {
                    Self::champ(ui, "Association / entreprise *", &mut c.nom, large, "ex. Compagnie du Petit Pont");
                    Self::champ(ui, "Personne de contact", &mut c.contact, large, "Prénom Nom");
                });
                Self::section(ui, "Coordonnées");
                ui.horizontal_wrapped(|ui| {
                    Self::champ(ui, "Email", &mut c.email, large, "nom@exemple.org");
                    Self::champ(ui, "Téléphone", &mut c.telephone, large, "+43 …");
                });
                Self::section(ui, "Adresse");
                ui.horizontal_wrapped(|ui| {
                    Self::champ(ui, "Rue et numéro", &mut c.adresse, large * 2.0 + 28.0, "ex. Liechtensteinstrasse 37A");
                });
                ui.horizontal_wrapped(|ui| {
                    Self::champ(ui, "Code postal", &mut c.code_postal, 140.0, "1090");
                    Self::champ(ui, "Ville", &mut c.ville, 420.0, "Wien");
                    Self::champ(ui, "Pays", &mut c.pays, 120.0, "AT");
                });
                Self::section(ui, "Notes");
                ui.vertical(|ui| {
                    ui.label(RichText::new("Détail (activité, remarques…)").color(GRIS));
                    ui.add(egui::TextEdit::multiline(&mut c.notes).desired_rows(3).desired_width(large * 2.0 + 28.0).font(egui::FontId::proportional(15.0)).margin(egui::vec2(10.0, 8.0)));
                });
                let nb = self.devis.iter().filter(|d| d.client_id == c.id && c.id != 0).count();
                if nb > 0 {
                    ui.add_space(6.0);
                    ui.label(RichText::new(format!("{nb} devis pour ce client")).color(GRIS));
                }
            });
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if ui.add(primary("💾 Enregistrer")).clicked() {
                    if c.nom.trim().is_empty() {
                        self.err("Le nom de l'association / entreprise est obligatoire.");
                    } else if !c.email.trim().is_empty() && !c.email.contains('@') {
                        self.err("L'adresse email ne semble pas valide.");
                    } else {
                        match self.db.save_client(&c) {
                            Ok(id) => {
                                self.ok(format!("Client N° {id} enregistré."));
                                keep = false;
                                self.reload();
                            }
                            Err(e) => self.err(e),
                        }
                    }
                }
                if c.id != 0 && ui.button("📝 Nouveau devis pour ce client").clicked() {
                    let mut d = Devis::nouveau(self.today);
                    d.client_id = c.id;
                    self.devis_edit = Some(d);
                    self.page = Page::Devis;
                    keep = false;
                }
                if ui.button("Fermer").clicked() {
                    keep = false;
                }
                if c.id != 0 && ui.button(RichText::new("🗑 Supprimer").color(ACCENT)).clicked() {
                    self.confirm = Some((format!("Supprimer le client « {} » ?", c.nom), Action::DeleteClient(c.id)));
                }
            });
        });
        if keep && self.client_edit.is_none() && self.page == Page::Clients {
            self.client_edit = Some(c);
        }
    }

    // ------------------------------------------------------------ devis
    fn ui_devis(&mut self, ui: &mut egui::Ui) {
        if self.devis_edit.is_some() {
            self.ui_devis_edit(ui);
            return;
        }
        Self::title(ui, "Devis", "Création, suivi et transformation en facture ou en contrat.");
        ui.horizontal(|ui| {
            if ui.add(primary("➕ Nouveau devis")).clicked() {
                self.devis_edit = Some(Devis::nouveau(self.today));
            }
            ui.label("🔍");
            ui.add(egui::TextEdit::singleline(&mut self.devis_search).hint_text("N°, client, motif…").desired_width(240.0));
            egui::ComboBox::from_id_salt("fstatut")
                .selected_text(if self.devis_statut.is_empty() { "Tous les statuts" } else { statut_devis_txt(&self.devis_statut).0 })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.devis_statut, String::new(), "Tous les statuts");
                    for s in ["brouillon", "envoye", "accepte", "refuse", "annule"] {
                        ui.selectable_value(&mut self.devis_statut, s.to_string(), statut_devis_txt(s).0);
                    }
                });
        });
        ui.add_space(6.0);
        // période et tri (mémorisés)
        let (avant_tri, avant_sens, avant_periode, avant_annee) = (self.devis_tri, self.devis_tri_croissant, self.devis_periode, self.devis_annee);
        // années proposées : toutes celles des devis, plus l'année précédente, l'année en cours et la suivante
        let annees = self.annees();
        let mut ajouter_annee = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Afficher :").color(GRIS));
            ui.selectable_value(&mut self.devis_periode, 0, "Tous");
            ui.selectable_value(&mut self.devis_periode, 1, "À venir (non passés)")
                .on_hover_text("Locations dont le dernier jour n'est pas encore passé");
            ui.label(RichText::new("·  Année :").color(GRIS));
            for a in &annees {
                let sel = self.devis_periode == 2 && self.devis_annee == *a;
                let mut txt = RichText::new(a.to_string());
                if *a == self.today.year() {
                    txt = txt.strong();
                }
                let nb = self.devis.iter().filter(|d| d.exercice() == *a).count();
                if ui.selectable_label(sel, txt).on_hover_text(format!("Locations de {a} (année du 1er jour) — {nb} devis")).clicked() {
                    self.devis_periode = 2;
                    self.devis_annee = *a;
                }
            }
            if ui.small_button("➕").on_hover_text("Créer l'année suivante (pour préparer l'avenir)").clicked() {
                ajouter_annee = true;
            }
            ui.add_space(24.0);
            ui.label(RichText::new("Trier par :").color(GRIS));
            for (k, t) in [(0u8, "Date du devis"), (1, "Date de location"), (2, "Montant"), (3, "Client")] {
                ui.selectable_value(&mut self.devis_tri, k, t);
            }
            let sens = if self.devis_tri_croissant { "⬆ croissant" } else { "⬇ décroissant" };
            if ui.button(sens).on_hover_text("Inverser l'ordre").clicked() {
                self.devis_tri_croissant = !self.devis_tri_croissant;
            }
        });
        if ajouter_annee {
            self.devis_annee = self.ajoute_annee();
            self.devis_periode = 2;
        }
        if self.devis_tri != avant_tri || self.devis_tri_croissant != avant_sens || self.devis_periode != avant_periode || self.devis_annee != avant_annee {
            self.memorise_tri_devis();
        }
        ui.add_space(4.0);
        let q = docx::norm(&self.devis_search);
        let today = self.today;
        let mut list: Vec<Devis> = self
            .devis
            .iter()
            .filter(|d| self.devis_statut.is_empty() || d.statut == self.devis_statut)
            .filter(|d| match self.devis_periode {
                // non passé : dernier jour de location aujourd'hui ou plus tard (sans date : date du devis)
                1 => d.dernier_jour().unwrap_or(d.date_devis) >= today,
                2 => d.exercice() == self.devis_annee,
                _ => true,
            })
            .filter(|d| q.is_empty() || docx::norm(&format!("{} {} {}", d.numero, self.client_nom(d.client_id), self.motif_fr(d.motif_code))).contains(&q))
            .cloned()
            .collect();
        {
            let noms: std::collections::HashMap<i64, String> = self.clients.iter().map(|c| (c.id, docx::norm(&c.nom))).collect();
            let tri = self.devis_tri;
            list.sort_by(|a, b| {
                let o = match tri {
                    1 => a.premier_jour().unwrap_or(a.date_devis).cmp(&b.premier_jour().unwrap_or(b.date_devis)),
                    2 => a.total.partial_cmp(&b.total).unwrap_or(std::cmp::Ordering::Equal),
                    3 => noms.get(&a.client_id).cmp(&noms.get(&b.client_id)),
                    _ => a.date_devis.cmp(&b.date_devis),
                }
                .then_with(|| a.numero.cmp(&b.numero));
                if self.devis_tri_croissant { o } else { o.reverse() }
            });
        }
        let total_liste: f64 = list.iter().map(|d| d.total).sum();
        ui.label(RichText::new(format!("{} devis · {}", list.len(), euros(total_liste))).color(GRIS));
        let mut open = None;
        let mut clic_tri: Option<u8> = None;
        let mut supprimer: Option<(i64, String)> = None;
        let mut chg_statut: Option<(i64, String)> = None;
        ui.push_id("tdevis", |ui| {
            { ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate); }
            TableBuilder::new(ui)
                .striped(true)
                .column(Column::exact(135.0))
                .column(Column::exact(82.0))
                .column(Column::remainder().at_least(160.0).clip(true))
                .column(Column::exact(150.0).clip(true))
                .column(Column::exact(110.0))
                .column(Column::exact(85.0))
                .column(Column::exact(122.0))
                .column(Column::exact(85.0))
                .column(Column::exact(110.0))
                .header(24.0, |mut h| {
                    let (tri, croissant) = (self.devis_tri, self.devis_tri_croissant);
                    for (t, cle) in [("N° devis", None), ("Date", Some(0u8)), ("Client", Some(3)), ("Motif", None), ("1er jour", Some(1)), ("Total", Some(2)), ("Statut", None), ("Encaissé", None), ("", None)] {
                        h.col(|ui| match cle {
                            Some(k) => {
                                let fleche = if tri == k { if croissant { " ⬆" } else { " ⬇" } } else { "" };
                                let txt = RichText::new(format!("{t}{fleche}")).strong();
                                let txt = if tri == k { txt.color(ACCENT) } else { txt };
                                if ui.add(egui::Label::new(txt).sense(egui::Sense::click())).on_hover_text("Cliquer pour trier").clicked() {
                                    clic_tri = Some(k);
                                }
                            }
                            None => {
                                ui.strong(t);
                            }
                        });
                    }
                })
                .body(|body| {
                    body.rows(30.0, list.len(), |mut row| {
                        let d = &list[row.index()];
                        row.col(|ui| {
                            ui.label(RichText::new(&d.numero).monospace());
                        });
                        row.col(|ui| {
                            ui.label(pricing::date_fr(d.date_devis));
                        });
                        row.col(|ui| {
                            ui.label(self.client_nom(d.client_id));
                        });
                        row.col(|ui| {
                            ui.label(self.motif_fr(d.motif_code));
                        });
                        row.col(|ui| {
                            let n = d.jours.len();
                            let plus = if n > 1 { format!(" (+{})", n - 1) } else { String::new() };
                            ui.label(d.premier_jour().map(|j| format!("{}{plus}", pricing::date_fr(j))).unwrap_or_default());
                        });
                        row.col(|ui| {
                            ui.label(euros(d.total));
                        });
                        row.col(|ui| {
                            // statut modifiable directement depuis la liste
                            let (t, c) = statut_devis_txt(&d.statut);
                            if est_verrouille(d, today) {
                                ui.label(RichText::new(format!("🔒 {t}")).color(c).strong())
                                    .on_hover_text("Événement passé depuis plus d'un mois : devis verrouillé");
                                return;
                            }
                            egui::ComboBox::from_id_salt(("statut_devis", d.id))
                                .width(104.0)
                                .selected_text(RichText::new(t).color(c).strong())
                                .show_ui(ui, |ui| {
                                    for s in ["brouillon", "envoye", "accepte", "refuse", "annule"] {
                                        let (ts, cs) = statut_devis_txt(s);
                                        if ui.selectable_label(d.statut == s, RichText::new(ts).color(cs)).clicked() && d.statut != s {
                                            chg_statut = Some((d.id, s.to_string()));
                                        }
                                    }
                                })
                                .response
                                .on_hover_text("Changer le statut");
                        });
                        row.col(|ui| {
                            let p = self.paye_sum(d.id);
                            let c = if p + 0.01 >= d.total && d.total > 0.0 { VERT } else if p > 0.0 { ORANGE } else { GRIS };
                            ui.label(RichText::new(euros(p)).color(c));
                        });
                        row.col(|ui| {
                            ui.horizontal(|ui| {
                                if ui.small_button("Ouvrir").clicked() {
                                    open = Some(d.clone());
                                }
                                if ui
                                    .add_enabled(!est_verrouille(d, today), egui::Button::new("🗑").small())
                                    .on_hover_text("Supprimer ce devis")
                                    .on_disabled_hover_text("Devis verrouillé : événement passé depuis plus d'un mois")
                                    .clicked()
                                {
                                    supprimer = Some((d.id, d.numero.clone()));
                                }
                            });
                        });
                    });
                });
        });
        if let Some((id, numero)) = supprimer {
            self.demande_suppression_devis(id, &numero);
        }
        if let Some((id, statut)) = chg_statut {
            let numero = self.devis_by_id(id).map(|d| d.numero.clone()).unwrap_or_default();
            match self.db.set_devis_statut(id, &statut, self.today) {
                Ok(()) => self.ok(format!("Devis {numero} : {}.", statut_devis_txt(&statut).0.to_lowercase())),
                Err(e) => self.err(e),
            }
            self.reload();
        }
        if let Some(k) = clic_tri {
            // même colonne : on inverse le sens ; autre colonne : tri décroissant (plus récent / plus cher d'abord)
            if self.devis_tri == k {
                self.devis_tri_croissant = !self.devis_tri_croissant;
            } else {
                self.devis_tri = k;
                self.devis_tri_croissant = k == 3;
            }
            self.memorise_tri_devis();
        }
        if let Some(d) = open {
            self.devis_edit = Some(d);
        }
    }

    fn tarif_combo(ui: &mut egui::Ui, id: &str, tarifs: &[Tarif], cat: &str, val: &mut f64) {
        let cur = tarifs.iter().find(|t| t.categorie == cat && (t.code - *val).abs() < 1e-6);
        let txt = cur.map(|t| format!("{} — {}", t.libelle, euros(t.prix))).unwrap_or_else(|| format!("code {val} (absent des tarifs)"));
        egui::ComboBox::from_id_salt(id).width(250.0).selected_text(txt).show_ui(ui, |ui| {
            for t in tarifs.iter().filter(|t| t.categorie == cat) {
                ui.selectable_value(val, t.code, format!("{} — {}", t.libelle, euros(t.prix)));
            }
        });
    }

    fn ui_devis_edit(&mut self, ui: &mut egui::Ui) {
        let mut d = self.devis_edit.take().unwrap();
        let mut keep = true;
        if d.client_id != 0 {
            d.numero = pricing::numero_devis(d.version, d.date_devis, d.client_id);
        }
        let calc = self.calc(&d);
        d.total = calc.total;

        ui.horizontal(|ui| {
            if ui.button("⬅ Liste des devis").clicked() {
                keep = false;
            }
            ui.label(RichText::new(if d.id == 0 { "Nouveau devis".to_string() } else { format!("Devis {}", d.numero) }).size(22.0).strong());
            let (t, c) = statut_devis_txt(&d.statut);
            ui.label(RichText::new(t).color(c).strong());
        });
        let verrou = self.verrouille(&d);
        if verrou {
            egui::Frame::new().fill(Color32::from_rgb(250, 238, 222)).corner_radius(6.0).inner_margin(8.0).show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "🔒 Événement passé depuis plus d'un mois (dernier jour : {}) : ce devis ne peut plus être modifié. Les factures, le PDF et le contrat restent disponibles.",
                        d.dernier_jour().map(pricing::date_fr).unwrap_or_default()
                    ))
                    .color(Color32::from_rgb(140, 80, 10)),
                );
            });
        }
        ui.add_space(6.0);
        let mut action: Option<&str> = None;
        let facture_dj = self.facture_sum(d.id, None);
        let acomptes = self.facture_sum(d.id, Some("acompte"));
        let encaisse = self.paye_sum(d.id);
        let n_contrats = self.contrats.iter().filter(|c| c.devis_id == d.id).count();
        let docs_lies: Vec<Document> = self.documents.iter().filter(|x| d.id != 0 && x.devis_id == Some(d.id)).cloned().collect();
        let mut open_doc: Option<PathBuf> = None;
        let client_txt = if d.client_id == 0 { "Choisir…".to_string() } else { format!("{} - {}", d.client_id, self.client_nom(d.client_id)) };
        let motif_txt = self.motif(d.motif_code).map(|m| format!("{} - {} / {}", m.code, m.fr, m.de)).unwrap_or_else(|| "Choisir…".into());
        let regles = self.regles.clone();
        egui::ScrollArea::vertical().id_salt("devis_edit").show(ui, |ui| {
            ui.columns(2, |cols| {
                let ui = &mut cols[0];
                ui.add_enabled_ui(!verrou, |ui| {
                egui::Grid::new("gdevis").num_columns(2).spacing([12.0, 7.0]).show(ui, |ui| {
                    ui.label("Client *");
                    egui::ComboBox::from_id_salt("dclient").width(300.0).selected_text(client_txt.clone()).show_ui(ui, |ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.devis_client_filter).hint_text("filtrer…"));
                        let q = docx::norm(&self.devis_client_filter);
                        for c in self.clients.iter().filter(|c| q.is_empty() || docx::norm(&format!("{} {}", c.id, c.nom)).contains(&q)) {
                            ui.selectable_value(&mut d.client_id, c.id, format!("{} - {}", c.id, c.nom));
                        }
                    });
                    ui.end_row();
                    ui.label("Date du devis");
                    champ_date(ui, "ddate", &mut d.date_devis);
                    ui.end_row();
                    ui.label("Version");
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut d.version).range(1..=99));
                        ui.label(RichText::new(if d.client_id != 0 { d.numero.clone() } else { "—".into() }).monospace().color(GRIS));
                    });
                    ui.end_row();
                    ui.label("Motif (pour / für) *");
                    egui::ComboBox::from_id_salt("dmotif").width(300.0).selected_text(motif_txt.clone()).show_ui(ui, |ui| {
                        for m in &self.motifs {
                            ui.selectable_value(&mut d.motif_code, Some(m.code), format!("{} - {} / {}", m.code, m.fr, m.de));
                        }
                    });
                    ui.end_row();
                    ui.label("Salle principale");
                    Self::tarif_combo(ui, "dstudio", &self.tarifs, "studio", &mut d.studio);
                    ui.end_row();
                    ui.label("Foyer");
                    Self::tarif_combo(ui, "dfoyer", &self.tarifs, "foyer", &mut d.foyer);
                    ui.end_row();
                    ui.label("Salle de réunion");
                    Self::tarif_combo(ui, "dreu", &self.tarifs, "reunion", &mut d.reunion);
                    ui.end_row();
                    ui.label("Technicien");
                    let mut t = d.technicien as f64;
                    Self::tarif_combo(ui, "dtech", &self.tarifs, "technicien", &mut t);
                    d.technicien = t as i64;
                    ui.end_row();
                    ui.label("Surtaxe");
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut d.surtaxe).range(0..=50));
                        ui.label(RichText::new(format!("× {}", euros(regles.surtaxe_unite))).color(GRIS));
                    });
                    ui.end_row();
                    ui.label("Remise");
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut d.remise).range(0..=100));
                        ui.label(RichText::new(format!("× {}", euros(regles.remise_unite))).color(GRIS));
                    });
                    ui.end_row();
                    ui.label("Options");
                    ui.vertical(|ui| {
                        ui.checkbox(&mut d.tapis, format!("Tapis de danse ({}, installation incluse)", euros(regles.prix_tapis)));
                        ui.checkbox(&mut d.plage, "Dates en plage (« entre le … et le … »)");
                    });
                    ui.end_row();
                });
                ui.add_space(8.0);
                ui.label(RichText::new("Dates de mise à disposition *").strong());
                let mut rm = None;
                for (i, j) in d.jours.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(format!("Jour {}", i + 1));
                        let id = format!("dj{i}");
                        champ_date(ui, &id, j);
                        if ui.small_button("✖").clicked() {
                            rm = Some(i);
                        }
                    });
                }
                if let Some(i) = rm {
                    d.jours.remove(i);
                }
                if ui.button("➕ Ajouter un jour").clicked() {
                    let next = d.jours.iter().max().map(|j| *j + chrono::Duration::days(1)).unwrap_or(self.today);
                    d.jours.push(next);
                }
                ui.add_space(4.0);
                ui.label(RichText::new("Répétitions / installation").strong());
                let mut rm = None;
                for (i, j) in d.repetitions.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(format!("Répétition {}", i + 1));
                        let id = format!("dr{i}");
                        champ_date(ui, &id, j);
                        if ui.small_button("✖").clicked() {
                            rm = Some(i);
                        }
                    });
                }
                if let Some(i) = rm {
                    d.repetitions.remove(i);
                }
                if ui.button("➕ Ajouter une répétition").clicked() {
                    let next = d.jours.iter().min().map(|j| *j - chrono::Duration::days(1)).unwrap_or(self.today);
                    d.repetitions.push(next);
                }
                ui.add_space(8.0);
                ui.label(RichText::new("Lignes supplémentaires (chambre, piano, matériel…)").strong());
                let mut rm = None;
                for (i, l) in d.lignes.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut l.fr).hint_text("Libellé FR").desired_width(150.0));
                        ui.add(egui::TextEdit::singleline(&mut l.de).hint_text("Bezeichnung DE").desired_width(130.0));
                        ui.add(egui::DragValue::new(&mut l.quantite).range(0.0..=999.0).speed(0.5).prefix("qté "));
                        ui.add(egui::DragValue::new(&mut l.prix_unitaire).range(-100000.0..=100000.0).speed(5.0).suffix(" €"));
                        if ui.small_button("✖").clicked() {
                            rm = Some(i);
                        }
                    });
                }
                if let Some(i) = rm {
                    d.lignes.remove(i);
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("➕ Chambre (70 €/nuit)").clicked() {
                        d.lignes.push(Ligne { id: 0, fr: "Chambre".into(), de: "Zimmer".into(), quantite: 1.0, prix_unitaire: 70.0 });
                    }
                    if ui.button("➕ Piano (600 €)").clicked() {
                        d.lignes.push(Ligne { id: 0, fr: "Piano".into(), de: "Klavier".into(), quantite: 1.0, prix_unitaire: 600.0 });
                    }
                    if ui.button("➕ Forfait répétition (120 €/h)").clicked() {
                        d.lignes.push(Ligne { id: 0, fr: "Forfait répétition (heures)".into(), de: "Probenpauschale (Stunden)".into(), quantite: 1.0, prix_unitaire: 120.0 });
                    }
                    if ui.button("➕ Ligne libre").clicked() {
                        d.lignes.push(Ligne { id: 0, fr: String::new(), de: String::new(), quantite: 1.0, prix_unitaire: 0.0 });
                    }
                });
                ui.add_space(8.0);
                ui.label(RichText::new("Suivi").strong());
                egui::Grid::new("gsuivi").num_columns(2).spacing([12.0, 7.0]).show(ui, |ui| {
                    ui.label("Statut");
                    egui::ComboBox::from_id_salt("dstat").selected_text(statut_devis_txt(&d.statut).0).show_ui(ui, |ui| {
                        for s in ["brouillon", "envoye", "accepte", "refuse", "annule"] {
                            ui.selectable_value(&mut d.statut, s.to_string(), statut_devis_txt(s).0);
                        }
                    });
                    ui.end_row();
                    if d.statut == "accepte" {
                        ui.label("Date de signature");
                        let mut s = d.date_signature.unwrap_or(self.today);
                        champ_date(ui, "dsig", &mut s);
                        d.date_signature = Some(s);
                        ui.end_row();
                    }
                    ui.label("Notes internes");
                    ui.add(egui::TextEdit::multiline(&mut d.notes).desired_rows(2).desired_width(320.0));
                    ui.end_row();
                });
                }); // fin de la zone modifiable (verrouillée si l'événement est passé depuis plus d'un mois)

                // ---------------- colonne droite
                let ui = &mut cols[1];
                Self::white_frame().inner_margin(14.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(&calc.titre_fr).size(16.0).strong());
                    ui.label(RichText::new(&calc.titre_de).color(GRIS));
                    ui.add_space(6.0);
                    egui::Grid::new("gcalc").num_columns(3).striped(true).spacing([10.0, 4.0]).show(ui, |ui| {
                        for l in &calc.lignes {
                            ui.label(&l.fr);
                            ui.label(RichText::new(&l.detail).color(GRIS));
                            ui.label(euros(l.montant));
                            ui.end_row();
                        }
                    });
                    ui.separator();
                    let row = |ui: &mut egui::Ui, k: &str, v: f64, big: bool| {
                        ui.horizontal(|ui| {
                            let t = RichText::new(k);
                            ui.label(if big { t.strong().size(17.0) } else { t });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let t = RichText::new(euros(v));
                                ui.label(if big { t.strong().size(19.0).color(ACCENT) } else { t });
                            });
                        });
                    };
                    row(ui, "Forfait location", calc.forfait, false);
                    if calc.extras.abs() > 0.0 {
                        row(ui, "Lignes supplémentaires", calc.extras, false);
                    }
                    row(ui, "Total du devis", calc.total, true);
                    row(ui, &format!("Acompte {} % (non remboursable)", regles.acompte_pct), calc.acompte, false);
                    row(ui, "Reste à payer", calc.solde, false);
                    ui.add_space(4.0);
                    ui.label(RichText::new(format!("Lieu : {}", calc.lieu_fr)).color(GRIS));
                    ui.label(RichText::new(format!("Dates : {}", pricing::texte_dates(&d).0)).color(GRIS));
                    ui.label(RichText::new(format!("Valable jusqu'au {}", pricing::date_fr(pricing::add_months(d.date_devis, regles.validite_mois)))).color(GRIS));
                });
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(!verrou, primary("💾 Enregistrer").min_size(egui::vec2(130.0, 30.0))).clicked() {
                        action = Some("save");
                    }
                    if d.id != 0 && !verrou && ui.button("📑 Nouvelle version").on_hover_text("Copie ce devis avec la version suivante (rappel d'un devis)").clicked() {
                        action = Some("version");
                    }
                    if ui.button("📄 Devis PDF").clicked() {
                        action = Some("pdf");
                    }
                });
                if d.id != 0 {
                    ui.add_space(8.0);
                    ui.label(RichText::new("Facturation").strong());
                    ui.label(RichText::new(format!("Déjà facturé : {} · encaissé : {}", euros(facture_dj), euros(encaisse))).color(GRIS));
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(format!("Facture d'acompte ({})", euros(calc.acompte))).clicked() {
                            action = Some("f_acompte");
                        }
                        if ui.button(format!("Facture de solde ({})", euros(calc.total - acomptes))).clicked() {
                            action = Some("f_solde");
                        }
                        if ui.button(format!("Facture totale ({})", euros(calc.total))).clicked() {
                            action = Some("f_totale");
                        }
                    });
                    ui.add_space(8.0);
                    ui.label(RichText::new("Contrat").strong());
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("📄 Préparer le contrat (Word)").clicked() {
                            action = Some("contrat");
                        }
                        if n_contrats > 0 {
                            ui.label(RichText::new(format!("{n_contrats} contrat(s) déjà généré(s)")).color(GRIS));
                        }
                    });
                    if !docs_lies.is_empty() {
                        ui.add_space(8.0);
                        ui.label(RichText::new("Documents (historique)").strong());
                        for doc in &docs_lies {
                            ui.horizontal(|ui| {
                                let nom = Path::new(&doc.fichier).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                                let g = match doc.genre.as_str() {
                                    "convention" => "Convention",
                                    "facture" => "Facture",
                                    "devis" => "Devis",
                                    _ => "Document",
                                };
                                ui.label(RichText::new(g).color(GRIS));
                                if ui.link(nom).clicked() {
                                    open_doc = Some(PathBuf::from(&doc.fichier));
                                }
                            });
                        }
                    }
                    ui.add_space(12.0);
                    if ui.add_enabled(!verrou, egui::Button::new(RichText::new("🗑 Supprimer ce devis").color(ACCENT))).clicked() {
                        action = Some("delete");
                    }
                }
            });
        });

        if let Some(p) = open_doc {
            if p.exists() {
                open_path(&p);
            } else {
                self.err(format!("Fichier introuvable : {}", p.display()));
            }
        }
        if let (Some(a), true) = (action, verrou) {
            // devis verrouillé : on ne réenregistre rien, on fait seulement l'action demandée
            action = None;
            let original = self.devis_by_id(d.id).cloned().unwrap_or_else(|| d.clone());
            match a {
                "pdf" => self.export_devis_pdf(&original),
                "f_acompte" => self.cree_facture(&original, "acompte"),
                "f_solde" => self.cree_facture(&original, "solde"),
                "f_totale" => self.cree_facture(&original, "totale"),
                "contrat" => {
                    self.prepare_contrat(original.id);
                    self.page = Page::Contrats;
                    keep = false;
                }
                _ => self.err("Ce devis est verrouillé : l'événement est passé depuis plus d'un mois."),
            }
        }
        if let Some(a) = action {
            if a == "delete" {
                self.demande_suppression_devis(d.id, &d.numero);
            } else {
                if a == "version" {
                    d.id = 0;
                    d.version += 1;
                    while self.db.numero_exists(&pricing::numero_devis(d.version, d.date_devis, d.client_id), 0) {
                        d.version += 1;
                    }
                    d.numero = pricing::numero_devis(d.version, d.date_devis, d.client_id);
                    d.statut = "brouillon".into();
                    d.date_signature = None;
                }
                if d.client_id == 0 {
                    self.err("Choisissez un client avant d'enregistrer.");
                } else if d.jours.is_empty() {
                    self.err("Ajoutez au moins une date de mise à disposition.");
                } else if d.motif_code.is_none() {
                    self.err("Choisissez le motif de la location.");
                } else {
                    if d.statut == "accepte" && d.date_signature.is_none() {
                        d.date_signature = Some(self.today);
                    }
                    if d.statut != "accepte" {
                        d.date_signature = None;
                    }
                    d.jours.sort();
                    d.jours.dedup();
                    d.repetitions.sort();
                    d.repetitions.dedup();
                    match self.db.save_devis(&d) {
                        Ok(id) => {
                            d.id = id;
                            self.reload();
                            self.ok(format!("Devis {} enregistré ({}).", d.numero, euros(d.total)));
                            match a {
                                "pdf" => self.export_devis_pdf(&d),
                                "f_acompte" => self.cree_facture(&d, "acompte"),
                                "f_solde" => self.cree_facture(&d, "solde"),
                                "f_totale" => self.cree_facture(&d, "totale"),
                                "contrat" => {
                                    self.prepare_contrat(d.id);
                                    self.page = Page::Contrats;
                                    keep = false;
                                }
                                _ => {}
                            }
                        }
                        Err(e) => self.err(e),
                    }
                }
            }
        }
        if keep && self.devis_edit.is_none() {
            self.devis_edit = Some(d);
        }
    }

    fn memorise_tri_devis(&self) {
        let _ = self.db.set_param(
            "devis_tri",
            &format!("{}:{}:{}:{}", self.devis_tri, self.devis_tri_croissant as u8, self.devis_periode, self.devis_annee),
        );
    }

    /// Un devis dont l'événement (dernier jour) est passé depuis plus d'un mois ne peut plus être modifié.
    fn verrouille(&self, d: &Devis) -> bool {
        d.id != 0 && est_verrouille(d, self.today)
    }

    /// Paiement d'une location : libellé et couleur (Payé, Acompte payé, Facturé non payé, Non facturé).
    fn etat_paiement(&self, d: &Devis) -> (String, Color32) {
        let paye = self.paye_sum(d.id);
        let facture = self.facture_sum(d.id, None);
        if d.total > 0.0 && paye + 0.01 >= d.total {
            ("Payé".into(), VERT)
        } else if paye > 0.0 {
            (format!("{} payé · reste {}", euros(paye), euros(d.total - paye)), ORANGE)
        } else if facture > 0.0 {
            ("Facturé, non payé".into(), ORANGE)
        } else {
            ("Non facturé".into(), ACCENT)
        }
    }

    /// Contrat d'une location : Signé, Envoyé, Fait ou Non fait.
    fn etat_contrat(&self, d: &Devis) -> (&'static str, Color32) {
        let cs: Vec<&Contrat> = self.contrats.iter().filter(|c| c.devis_id == d.id).collect();
        if cs.iter().any(|c| c.statut == "signe") {
            ("Signé", VERT)
        } else if cs.iter().any(|c| c.statut == "envoye") {
            ("Envoyé", ORANGE)
        } else if !cs.is_empty() {
            ("Fait", VERT)
        } else {
            ("Non fait", ACCENT)
        }
    }

    /// Demande de confirmation qui dit exactement ce qui sera supprimé avec le devis.
    fn demande_suppression_devis(&mut self, id: i64, numero: &str) {
        if id == 0 {
            // jamais enregistré : on ferme simplement
            self.devis_edit = None;
            return;
        }
        let (factures, payees, contrats, docs) = self.db.liens_devis(id);
        let mut q = format!("Supprimer le devis {numero} ?");
        let mut avec = vec![];
        if factures > 0 {
            avec.push(if payees > 0 { format!("{factures} facture(s), dont {payees} payée(s)") } else { format!("{factures} facture(s)") });
        }
        if contrats > 0 {
            avec.push(format!("{contrats} contrat(s)"));
        }
        if !avec.is_empty() {
            q.push_str(&format!("\n\nCela supprime aussi : {}.", avec.join(", ")));
        }
        if docs > 0 {
            q.push_str(&format!("\n{docs} document(s) d'historique seront conservés mais détachés."));
        }
        q.push_str("\nLes fichiers Word / PDF déjà créés ne sont pas effacés du disque.");
        self.confirm = Some((q, Action::DeleteDevis(id, true)));
    }

    fn export_devis_pdf(&mut self, d: &Devis) {
        let Some(client) = self.client(d.client_id).cloned() else { return };
        let calc = self.calc(d);
        let out = self.docs_dir("Devis").join(format!("{} - {}.pdf", d.numero, safe_name(&client.nom)));
        match pdf::devis_pdf(&out, &self.entete(), d, &client, self.motif(d.motif_code), &calc, &self.regles) {
            Ok(()) => {
                self.ok(format!("Devis PDF créé : {}", out.display()));
                if !self.demo {
                    open_path(&out);
                }
            }
            Err(e) => self.err(format!("PDF non créé : {e}")),
        }
    }

    fn cree_facture(&mut self, d: &Devis, genre: &str) {
        match self.facture_nouvelle(d, genre, true) {
            Ok(m) => self.ok(m),
            Err(e) => self.err(e),
        }
    }

    /// Crée une facture (acompte, solde ou totale) avec son Word et son PDF. Utilisé seul et en lot.
    fn facture_nouvelle(&mut self, d: &Devis, genre: &str, ouvrir: bool) -> Result<String, String> {
        self.db.ecrire()?;
        let calc = self.calc(d);
        let deja_acompte = self.facture_sum(d.id, Some("acompte"));
        let deja = self.facture_sum(d.id, None);
        let montant = match genre {
            "acompte" => calc.acompte,
            "solde" => calc.total - deja_acompte,
            _ => calc.total,
        };
        if montant <= 0.01 {
            return Err("rien à facturer (montant nul ou déjà facturé)".into());
        }
        if genre == "acompte" && deja_acompte > 0.0 {
            return Err(format!("acompte déjà facturé ({})", euros(deja_acompte)));
        }
        if deja + montant > calc.total + 0.01 {
            return Err(format!("déjà facturé {} sur {} : annulez une facture avant d'en créer une autre", euros(deja), euros(calc.total)));
        }
        let f = Facture {
            id: 0,
            numero: self.db.next_facture_numero(self.today.year()),
            devis_id: d.id,
            genre: genre.into(),
            date_facture: self.today,
            echeance: self.today + chrono::Duration::days(self.regles.delai_paiement_jours),
            montant: pricing::arrondi(montant),
            statut: "emise".into(),
            date_paiement: None,
            notes: String::new(),
            docx: None,
            pdf: None,
        };
        let id = self.db.insert_facture(&f)?;
        let mut f = f;
        f.id = id;
        self.reload();
        let r = self.fichiers_facture(&f, ouvrir);
        self.reload();
        match r {
            Ok(m) => Ok(format!("Facture {} créée ({}). {m}", f.numero, euros(f.montant))),
            Err(e) => Err(format!("facture {} créée, mais fichiers : {e}", f.numero)),
        }
    }

    /// Crée une convention (Word + PDF si demandé) pour un devis à partir du modèle. Utilisé seul et en lot.
    fn contrat_nouveau(&mut self, d: &Devis, modele: &str, valeurs: &BTreeMap<String, String>, pdf: bool, ouvrir: bool) -> Result<String, String> {
        self.db.ecrire()?;
        if modele.trim().is_empty() {
            return Err("choisissez d'abord le modèle Word de la convention (Paramètres)".into());
        }
        let out = self
            .dossier_annee("Contrats", d.premier_jour().unwrap_or(self.today))
            .join(format!("Convention {} - {}.docx", d.numero, safe_name(&self.client_nom(d.client_id))));
        let src = docx::assure_docx(Path::new(modele), &self.docs_dir("Modèles convertis"))?;
        let rap = docx::genere(&src, &out, valeurs)?;
        let id = self.db.insert_contrat(&Contrat {
            id: 0,
            devis_id: d.id,
            modele: modele.to_string(),
            fichier: out.to_string_lossy().to_string(),
            date_creation: self.today,
            statut: "genere".into(),
            pdf: None,
        })?;
        let mut m = format!("Contrat Word : {} ({} champ(s))", out.display(), rap.remplis.values().sum::<usize>());
        if !rap.inconnus.is_empty() {
            m.push_str(&format!(" — sans valeur : {}", rap.inconnus.keys().cloned().collect::<Vec<_>>().join(", ")));
        }
        let mut opened = out.clone();
        let mut erreur_pdf = None;
        if pdf {
            match docx::vers_pdf(&out) {
                Ok(p) => {
                    self.db.set_contrat_pdf(id, &p.to_string_lossy())?;
                    m.push_str(&format!(" + PDF : {}", p.display()));
                    opened = p;
                }
                Err(e) => erreur_pdf = Some(e),
            }
        }
        if ouvrir && !self.demo {
            open_path(&opened);
        }
        self.reload();
        match erreur_pdf {
            Some(e) => Err(format!("Word créé ({}) mais pas le PDF : {e}", out.display())),
            None => Ok(m),
        }
    }

    /// Dossier de rangement par année : Documents/<Factures|Contrats>/<année>/
    fn dossier_annee(&self, sub: &str, jour: NaiveDate) -> PathBuf {
        self.docs_dir(sub).join(jour.year().to_string())
    }

    /// PDF intégré (sans Word) d'une facture.
    fn export_facture_pdf(&mut self, f: &Facture) -> Result<PathBuf, String> {
        let d = self.devis_by_id(f.devis_id).cloned().ok_or("devis introuvable")?;
        let client = self.client(d.client_id).cloned().ok_or("client introuvable")?;
        let calc = self.calc(&d);
        let deja = if f.genre == "solde" {
            self.factures.iter().filter(|x| x.devis_id == d.id && x.genre == "acompte" && x.statut != "annulee").map(|x| x.montant).sum()
        } else {
            0.0
        };
        let out = self.dossier_annee("Factures", f.date_facture).join(format!("Facture {} - {}.pdf", f.numero, safe_name(&client.nom)));
        pdf::facture_pdf(&out, &self.entete(), f, &d, &client, self.motif(d.motif_code), &calc, deja)?;
        Ok(out)
    }

    /// Crée (ou recrée) les fichiers d'une facture : la version Word modifiable depuis votre modèle, puis le PDF
    /// archivé (converti depuis le Word, ou PDF intégré si pas de modèle / pas de LibreOffice).
    fn fichiers_facture(&mut self, f: &Facture, ouvrir: bool) -> Result<String, String> {
        let mut msg = vec![];
        let word = match self.export_facture_word(f) {
            Ok(Some(p)) => {
                msg.push(format!("Word : {}", p.display()));
                Some(p)
            }
            Ok(None) => None,
            Err(e) => {
                msg.push(e);
                None
            }
        };
        let pdf = match word.as_ref().map(|w| docx::vers_pdf(w)) {
            Some(Ok(p)) => p,
            _ => self.export_facture_pdf(f)?,
        };
        msg.push(format!("PDF : {}", pdf.display()));
        self.db.set_facture_fichiers(f.id, word.as_ref().map(|w| w.to_string_lossy().to_string()).as_deref(), Some(&pdf.to_string_lossy()))?;
        if ouvrir && !self.demo {
            open_path(&pdf);
        }
        Ok(msg.join(" — "))
    }

    /// Ouvre le PDF d'un document ; s'il a été modifié dans Word depuis, le PDF est d'abord refait.
    fn pdf_a_jour(docx_path: Option<&str>, pdf_path: Option<&str>) -> Result<Option<PathBuf>, String> {
        let pdf = pdf_path.map(PathBuf::from).filter(|p| p.exists());
        let Some(w) = docx_path.map(PathBuf::from).filter(|p| p.exists()) else { return Ok(pdf) };
        let mtime = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let perime = match &pdf {
            None => true,
            Some(p) => mtime(&w) > mtime(p),
        };
        if perime {
            let nouveau = docx::vers_pdf(&w)?;
            return Ok(Some(nouveau));
        }
        Ok(pdf)
    }

    // ------------------------------------------------------------ factures
    fn ui_factures(&mut self, ui: &mut egui::Ui) {
        Self::title(ui, "Factures", "Acomptes, soldes et encaissements. Une facture se crée depuis un devis.");
        let total_emis: f64 = self.factures.iter().filter(|f| f.statut != "annulee").map(|f| f.montant).sum();
        let paye: f64 = self.factures.iter().filter(|f| f.statut == "payee").map(|f| f.montant).sum();
        ui.horizontal_wrapped(|ui| {
            Self::card(ui, "Facturé", &euros(total_emis), ACCENT, "");
            Self::card(ui, "Encaissé", &euros(paye), VERT, "");
            Self::card(ui, "À encaisser", &euros(total_emis - paye), ORANGE, "");
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label("Afficher :");
            for (k, t) in [("", "Toutes"), ("emise", "À encaisser"), ("payee", "Payées"), ("annulee", "Annulées")] {
                ui.selectable_value(&mut self.facture_filtre, k.to_string(), t);
            }
        });
        let list: Vec<Facture> = self.factures.iter().filter(|f| self.facture_filtre.is_empty() || f.statut == self.facture_filtre).cloned().collect();
        let mut act: Option<(Facture, &str)> = None;
        ui.push_id("tfact", |ui| {
            { ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate); }
            TableBuilder::new(ui)
                .striped(true)
                .column(Column::exact(100.0))
                .column(Column::exact(80.0))
                .column(Column::exact(68.0))
                .column(Column::exact(130.0))
                .column(Column::remainder().at_least(140.0).clip(true))
                .column(Column::exact(85.0))
                .column(Column::exact(82.0))
                .column(Column::exact(130.0).clip(true))
                .column(Column::exact(265.0))
                .header(24.0, |mut h| {
                    for t in ["N° facture", "Date", "Type", "Devis", "Client", "Montant", "Échéance", "Statut", ""] {
                        h.col(|ui| {
                            ui.strong(t);
                        });
                    }
                })
                .body(|body| {
                    body.rows(26.0, list.len(), |mut row| {
                        let f = &list[row.index()];
                        let d = self.devis_by_id(f.devis_id);
                        row.col(|ui| {
                            ui.label(RichText::new(&f.numero).monospace());
                        });
                        row.col(|ui| {
                            ui.label(pricing::date_fr(f.date_facture));
                        });
                        row.col(|ui| {
                            ui.label(genre_facture_txt(&f.genre));
                        });
                        row.col(|ui| {
                            ui.label(d.map(|d| d.numero.clone()).unwrap_or_default());
                        });
                        row.col(|ui| {
                            ui.label(d.map(|d| self.client_nom(d.client_id)).unwrap_or_default());
                        });
                        row.col(|ui| {
                            ui.label(euros(f.montant));
                        });
                        row.col(|ui| {
                            let late = f.statut == "emise" && f.echeance < self.today;
                            ui.label(RichText::new(pricing::date_fr(f.echeance)).color(if late { ACCENT } else { Color32::BLACK }));
                        });
                        row.col(|ui| {
                            let (t, c) = statut_facture_txt(&f.statut);
                            let t = if f.statut == "payee" { format!("{t} {}", f.date_paiement.map(pricing::date_fr).unwrap_or_default()) } else { t.to_string() };
                            ui.label(RichText::new(t).color(c).strong());
                        });
                        row.col(|ui| {
                            ui.horizontal(|ui| {
                                if ui.small_button("📄 PDF").on_hover_text("Ouvre le PDF archivé (refait automatiquement si le Word a été modifié)").clicked() {
                                    act = Some((f.clone(), "pdf"));
                                }
                                if ui.small_button("✏ Word").on_hover_text("Ouvre la facture dans Word pour la modifier").clicked() {
                                    act = Some((f.clone(), "word"));
                                }
                                if f.statut == "emise" && ui.small_button("✔ Payée").clicked() {
                                    act = Some((f.clone(), "payee"));
                                }
                                if f.statut == "payee" && ui.small_button("↩ Non payée").clicked() {
                                    act = Some((f.clone(), "emise"));
                                }
                                if f.statut != "annulee" && ui.small_button("Annuler").clicked() {
                                    act = Some((f.clone(), "annuler"));
                                }
                            });
                        });
                    });
                });
        });
        if let Some((f, a)) = act {
            match a {
                "pdf" => {
                    match Self::pdf_a_jour(f.docx.as_deref(), f.pdf.as_deref()) {
                        Ok(Some(p)) => {
                            let _ = self.db.set_facture_fichiers(f.id, None, Some(&p.to_string_lossy()));
                            self.ok(format!("PDF : {}", p.display()));
                            if !self.demo {
                                open_path(&p);
                            }
                        }
                        // pas encore de fichier : on le crée
                        Ok(None) => match self.fichiers_facture(&f, true) {
                            Ok(m) => self.ok(m),
                            Err(e) => self.err(e),
                        },
                        Err(e) => self.err(format!("Le Word a été modifié mais le PDF n'a pas pu être refait : {e}")),
                    }
                    self.reload();
                }
                "word" => {
                    let existant = f.docx.as_ref().map(PathBuf::from).filter(|p| p.exists());
                    let docx = match existant {
                        Some(p) => Ok(Some(p)),
                        None => self.export_facture_word(&f),
                    };
                    match docx {
                        Ok(Some(p)) => {
                            let _ = self.db.set_facture_fichiers(f.id, Some(&p.to_string_lossy()), None);
                            self.ok(format!("Modifiez la facture dans Word puis enregistrez : le bouton PDF refera le PDF. ({})", p.display()));
                            if !self.demo {
                                open_path(&p);
                            }
                        }
                        Ok(None) => self.err("Choisissez le modèle Word de facture dans Paramètres."),
                        Err(e) => self.err(e),
                    }
                    self.reload();
                }
                "payee" => {
                    match self.db.set_facture_statut(f.id, "payee", Some(self.today)) {
                        Err(e) => self.err(e),
                        Ok(()) => self.ok(format!("Facture {} marquée payée.", f.numero)),
                    }
                    self.reload();
                }
                "emise" => {
                    let _ = self.db.set_facture_statut(f.id, "emise", None);
                    self.reload();
                }
                "annuler" => self.confirm = Some((format!("Annuler la facture {} ? (le numéro reste réservé)", f.numero), Action::AnnulerFacture(f.id))),
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------ contrats
    fn valeurs_contrat(&self, d: &Devis) -> BTreeMap<String, String> {
        let c = self.client(d.client_id).cloned().unwrap_or_default();
        let calc = self.calc(d);
        let m = self.motif(d.motif_code).cloned().unwrap_or_default();
        let (dates_fr, dates_de) = pricing::texte_dates(d);
        let mut v = BTreeMap::new();
        let mut put = |k: &str, val: String| {
            v.insert(k.to_string(), val);
        };
        put("Nb_Devis", d.numero.clone());
        put("Date_Convention", pricing::date_longue_fr(self.today));
        put("Date_Convention_DE", pricing::date_longue_de(self.today));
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
        put("Lieu", calc.lieu_fr.clone());
        put("Platz", calc.lieu_de.clone());
        put("Dates", dates_fr);
        put("Dates_DE", dates_de);
        put("Date_Dernier_jour", d.dernier_jour().map(pricing::date_fr).unwrap_or_default());
        put("Date_Debut_Longue", d.premier_jour().map(pricing::date_longue_fr).unwrap_or_default());
        put("Date_Debut_Longue_DE", d.premier_jour().map(pricing::date_longue_de).unwrap_or_default());
        for (i, j) in d.jours.iter().enumerate() {
            put(&format!("Date_J{}", i + 1), pricing::date_fr(*j));
        }
        for (i, j) in d.repetitions.iter().enumerate() {
            put(&format!("Repetition_{}", i + 1), pricing::date_fr(*j));
        }
        put("Tapis", if d.tapis { "Tapis de danse".into() } else { String::new() });
        put("Date_Devis", pricing::date_fr(d.date_devis));
        // Noms des colonnes de Suivi_Devis, tels que Word les nomme dans vos modèles de publipostage
        // (Convention Type à modifier, Facture Accompte, Modèle factures).
        let conv = d.date_signature.unwrap_or(self.today);
        put("Devis_N", d.numero.clone());
        put("Client_", d.client_id.to_string());
        put("Asso", c.nom.clone());
        put("Adresse_", c.adresse.clone());
        put("Ville_", c.ville.clone());
        put("Prix", nombre(calc.total));
        put("Acompte", nombre(calc.acompte));
        put("Reste_à_payer", nombre(calc.solde));
        put("Motif1", m.fr.clone());
        put("Technique_", d.technicien.to_string());
        put("Tapis_De_Danse_", if d.tapis { "1".into() } else { "0".into() });
        put("Today", pricing::date_fr(self.today));
        put("Date_", pricing::date_fr(self.today));
        put("Convention_", pricing::date_fr(conv));
        put("Convention__1mois", pricing::date_fr(conv + chrono::Duration::days(self.regles.delai_paiement_jours)));
        if let Some(j1) = d.premier_jour() {
            put("Date_J", pricing::date_fr(j1));
            put("J1__1Mois", pricing::date_fr(j1 + chrono::Duration::days(self.regles.delai_paiement_jours)));
            put("Exercice", j1.year().to_string());
        }
        for i in d.jours.len()..7 {
            put(&format!("Date_J{}", i + 1), String::new());
        }
        for (i, j) in d.repetitions.iter().enumerate() {
            put(&format!("Répétition_{}", i + 1), pricing::date_fr(*j));
        }
        for i in d.repetitions.len()..3 {
            put(&format!("Répétition_{}", i + 1), String::new());
        }
        v
    }

    /// Valeurs d'une facture pour les modèles Word « Facture Accompte » / « Modèle factures ».
    fn valeurs_facture(&self, f: &Facture, d: &Devis) -> BTreeMap<String, String> {
        let mut v = self.valeurs_contrat(d);
        v.insert("Today".into(), pricing::date_fr(f.date_facture));
        v.insert("Convention_".into(), pricing::date_fr(f.date_facture));
        v.insert("Convention__1mois".into(), pricing::date_fr(f.echeance));
        v.insert("Numero_Facture".into(), f.numero.clone());
        if f.genre == "acompte" {
            v.insert("Acompte".into(), nombre(f.montant));
        } else {
            v.insert("Prix".into(), nombre(f.montant));
            v.insert("Reste_à_payer".into(), nombre(f.montant));
        }
        v
    }

    /// Chemin .docx utilisable d'un modèle (un .doc est converti une fois avec LibreOffice).
    fn modele_docx(&self, key: &str) -> Result<PathBuf, String> {
        let m = self.p(key);
        if m.trim().is_empty() {
            return Err("Aucun modèle Word choisi (Paramètres).".into());
        }
        let p = PathBuf::from(&m);
        if !p.exists() {
            return Err(format!("Modèle introuvable : {m}"));
        }
        docx::assure_docx(&p, &self.docs_dir("Modèles convertis"))
    }

    /// Facture au format de votre modèle Word (fichier .docx modifiable). `Ok(None)` : pas de modèle choisi.
    fn export_facture_word(&mut self, f: &Facture) -> Result<Option<PathBuf>, String> {
        let d = self.devis_by_id(f.devis_id).cloned().ok_or("devis introuvable")?;
        let key = if f.genre == "acompte" { "modele_facture_acompte" } else { "modele_facture" };
        if self.p(key).trim().is_empty() {
            return Ok(None);
        }
        let modele = self.modele_docx(key).map_err(|e| format!("Facture Word non créée : {e}"))?;
        let out = self.dossier_annee("Factures", f.date_facture).join(format!("Facture {} - {}.docx", f.numero, safe_name(&self.client_nom(d.client_id))));
        let r = docx::genere(&modele, &out, &self.valeurs_facture(f, &d)).map_err(|e| format!("Facture Word non créée : {e}"))?;
        if !r.inconnus.is_empty() {
            eprintln!("champs sans valeur : {:?}", r.inconnus);
        }
        Ok(Some(out))
    }

    fn prepare_contrat(&mut self, devis_id: i64) {
        let Some(d) = self.devis_by_id(devis_id).cloned() else { return };
        let modele = self.p("modele_contrat");
        let champs = self.modele_docx("modele_contrat").ok().and_then(|p| docx::champs_du_modele(&p).ok()).unwrap_or_default();
        let mut valeurs = self.valeurs_contrat(&d);
        let known: std::collections::HashSet<String> = valeurs.keys().map(|k| docx::norm(k)).collect();
        for c in &champs {
            if !known.contains(&docx::norm(c)) {
                valeurs.insert(c.clone(), String::new());
            }
        }
        self.contrat_form = Some(ContratForm { devis_id, modele, champs_modele: champs, valeurs, pdf: true });
    }

    fn ui_contrats(&mut self, ui: &mut egui::Ui) {
        Self::title(ui, "Contrats", "Conventions de mise à disposition générées à partir de votre modèle Word.");
        let sel_txt = self
            .contrat_form
            .as_ref()
            .and_then(|f| self.devis_by_id(f.devis_id))
            .map(|d| format!("{} — {}", d.numero, self.client_nom(d.client_id)))
            .unwrap_or_else(|| "Choisir un devis…".into());
        let mut choix: Option<i64> = None;
        ui.horizontal(|ui| {
            ui.label("Préparer un contrat pour le devis :");
            egui::ComboBox::from_id_salt("cdevis").width(420.0).selected_text(sel_txt).show_ui(ui, |ui| {
                for d in self.devis.iter().filter(|d| d.statut == "accepte" || d.statut == "envoye") {
                    if ui.selectable_label(false, format!("{} — {} ({})", d.numero, self.client_nom(d.client_id), statut_devis_txt(&d.statut).0)).clicked() {
                        choix = Some(d.id);
                    }
                }
            });
        });
        if let Some(id) = choix {
            self.prepare_contrat(id);
        }
        ui.add_space(6.0);

        if let Some(mut form) = self.contrat_form.take() {
            let mut keep = true;
            let mut generate = false;
            Self::white_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Modèle Word :").strong());
                    let txt = if form.modele.is_empty() { "aucun modèle choisi".to_string() } else { Path::new(&form.modele).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default() };
                    ui.label(txt);
                    if ui.button("Choisir…").clicked() {
                        if let Some(p) = rfd::FileDialog::new().add_filter("Word", &["docx", "doc"]).pick_file() {
                            form.modele = p.to_string_lossy().to_string();
                            form.champs_modele = docx::assure_docx(&p, &self.docs_dir("Modèles convertis")).ok().and_then(|c| docx::champs_du_modele(&c).ok()).unwrap_or_default();
                            self.params.insert("modele_contrat".into(), form.modele.clone());
                            let _ = self.db.set_param("modele_contrat", &form.modele);
                            for c in form.champs_modele.clone() {
                                if !form.valeurs.keys().any(|k| docx::norm(k) == docx::norm(&c)) {
                                    form.valeurs.insert(c, String::new());
                                }
                            }
                        }
                    }
                });
                if !form.champs_modele.is_empty() {
                    ui.label(RichText::new(format!("Champs trouvés dans le modèle : {}", form.champs_modele.join(", "))).color(GRIS));
                } else if !form.modele.is_empty() {
                    ui.label(RichText::new("Aucun champ de fusion trouvé dans ce modèle. Ajoutez des champs de publipostage Word (ex. Associationent) ou des repères {{Associationent}}.").color(ORANGE));
                } else {
                    ui.label(RichText::new("Choisissez votre modèle de convention (.docx) : ses champs de publipostage seront remplis avec les données du devis.").color(ORANGE));
                }
                ui.add_space(6.0);
                ui.label(RichText::new("Valeurs (modifiables avant génération)").strong());
                let used: std::collections::HashSet<String> = form.champs_modele.iter().map(|c| docx::norm(c)).collect();
                egui::ScrollArea::vertical().id_salt("cvals").max_height(300.0).show(ui, |ui| {
                    egui::Grid::new("gcvals").num_columns(2).striped(true).spacing([12.0, 4.0]).show(ui, |ui| {
                        let mut keys: Vec<String> = form.valeurs.keys().cloned().collect();
                        keys.sort_by_key(|k| (!used.contains(&docx::norm(k)), k.clone()));
                        for k in keys {
                            let in_model = used.contains(&docx::norm(&k));
                            ui.label(if in_model { RichText::new(&k).strong().color(ACCENT) } else { RichText::new(&k).color(GRIS) });
                            if let Some(v) = form.valeurs.get_mut(&k) {
                                ui.add(egui::TextEdit::singleline(v).desired_width(460.0));
                            }
                            ui.end_row();
                        }
                    });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut form.pdf, "Archiver aussi en PDF").on_hover_text("Le contrat est créé en Word (modifiable) et en PDF (archive)");
                    if ui.add(primary("📄 Générer le contrat")).clicked() {
                        generate = true;
                    }
                    if ui.button("Fermer").clicked() {
                        keep = false;
                    }
                });
            });
            if generate {
                if let Some(d) = self.devis_by_id(form.devis_id).cloned() {
                    match self.contrat_nouveau(&d, &form.modele.clone(), &form.valeurs.clone(), form.pdf, true) {
                        Ok(m) => {
                            self.ok(m);
                            keep = false;
                        }
                        Err(e) => self.err(e),
                    }
                }
            }
            if keep {
                self.contrat_form = Some(form);
            }
            ui.add_space(10.0);
        }

        ui.label(RichText::new("Contrats générés").size(16.0).strong());
        let list = self.contrats.clone();
        if list.is_empty() {
            ui.label(RichText::new("Aucun contrat pour l'instant.").color(GRIS));
        }
        let mut act: Option<(Contrat, &str)> = None;
        ui.push_id("tcontrats", |ui| {
            { ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate); }
            TableBuilder::new(ui)
                .striped(true)
                .column(Column::exact(85.0))
                .column(Column::exact(130.0))
                .column(Column::exact(180.0).clip(true))
                .column(Column::remainder().at_least(150.0).clip(true))
                .column(Column::exact(70.0))
                .column(Column::exact(300.0))
                .header(24.0, |mut h| {
                    for t in ["Date", "Devis", "Client", "Fichier", "Statut", ""] {
                        h.col(|ui| {
                            ui.strong(t);
                        });
                    }
                })
                .body(|body| {
                    body.rows(26.0, list.len(), |mut row| {
                        let c = &list[row.index()];
                        let d = self.devis_by_id(c.devis_id);
                        row.col(|ui| {
                            ui.label(pricing::date_fr(c.date_creation));
                        });
                        row.col(|ui| {
                            ui.label(d.map(|d| d.numero.clone()).unwrap_or_default());
                        });
                        row.col(|ui| {
                            ui.label(d.map(|d| self.client_nom(d.client_id)).unwrap_or_default());
                        });
                        row.col(|ui| {
                            let nom = Path::new(&c.fichier).file_stem().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                            let a_pdf = c.pdf.as_ref().map(|p| Path::new(p).exists()).unwrap_or(false);
                            ui.label(nom).on_hover_text(format!("Word : {}\nPDF : {}", c.fichier, c.pdf.clone().unwrap_or_else(|| "pas encore".into())));
                            ui.label(RichText::new(if a_pdf { "Word + PDF" } else { "Word" }).small().color(if a_pdf { VERT } else { GRIS }));
                        });
                        row.col(|ui| {
                            let (t, col) = match c.statut.as_str() {
                                "signe" => ("Signé", VERT),
                                "envoye" => ("Envoyé", ORANGE),
                                _ => ("Généré", GRIS),
                            };
                            ui.label(RichText::new(t).color(col).strong());
                        });
                        row.col(|ui| {
                            ui.horizontal(|ui| {
                                if ui.small_button("✏ Word").on_hover_text("Modifier le contrat dans Word").clicked() {
                                    act = Some((c.clone(), "open"));
                                }
                                if ui.small_button("📄 PDF").on_hover_text("Ouvre le PDF archivé (refait automatiquement si le Word a été modifié)").clicked() {
                                    act = Some((c.clone(), "pdf"));
                                }
                                if c.statut == "genere" && ui.small_button("Envoyé").clicked() {
                                    act = Some((c.clone(), "envoye"));
                                }
                                if c.statut != "signe" && ui.small_button("✔ Signé").clicked() {
                                    act = Some((c.clone(), "signe"));
                                }
                                if ui.small_button("🗑").clicked() {
                                    act = Some((c.clone(), "del"));
                                }
                            });
                        });
                    });
                });
        });
        if let Some((c, a)) = act {
            match a {
                "open" => {
                    let p = PathBuf::from(&c.fichier);
                    if p.exists() {
                        self.ok("Modifiez le contrat dans Word puis enregistrez : le bouton PDF refera le PDF archivé.");
                        open_path(&p)
                    } else {
                        self.err("Le fichier Word n'existe plus à cet endroit.");
                    }
                }
                "pdf" => match Self::pdf_a_jour(Some(&c.fichier), c.pdf.as_deref()) {
                    Ok(Some(p)) => {
                        let _ = self.db.set_contrat_pdf(c.id, &p.to_string_lossy());
                        self.ok(format!("PDF : {}", p.display()));
                        if !self.demo {
                            open_path(&p);
                        }
                        self.reload();
                    }
                    Ok(None) => self.err("Ni le fichier Word ni le PDF ne sont plus à leur place."),
                    Err(e) => self.err(e),
                },
                "del" => self.confirm = Some(("Retirer ce contrat de la liste ? (le fichier Word est conservé)".into(), Action::DeleteContrat(c.id))),
                s => {
                    let _ = self.db.set_contrat_statut(c.id, s);
                    if s == "signe" {
                        if let Some(mut d) = self.devis_by_id(c.devis_id).cloned() {
                            if d.statut != "accepte" {
                                d.statut = "accepte".into();
                                d.date_signature = Some(self.today);
                                let _ = self.db.save_devis(&d);
                            }
                        }
                    }
                    self.reload();
                }
            }
        }
    }

    // ------------------------------------------------------------ création en lot
    /// Devis proposés selon les filtres de l'écran « Créer en lot ».
    fn devis_du_lot(&self) -> Vec<Devis> {
        let l = &self.lot;
        let today = self.today;
        let mut v: Vec<Devis> = self
            .devis
            .iter()
            .filter(|d| !l.seulement_acceptes || d.statut == "accepte")
            .filter(|d| d.statut != "annule" && d.statut != "refuse")
            .filter(|d| match l.periode {
                1 => d.dernier_jour().unwrap_or(d.date_devis) >= today,
                2 => d.exercice() == today.year(),
                3 => d.exercice() == l.annee,
                _ => true,
            })
            .filter(|d| !l.sans_contrat || !self.contrats.iter().any(|c| c.devis_id == d.id))
            .filter(|d| !l.sans_facture || self.facture_sum(d.id, None) < 0.01)
            .cloned()
            .collect();
        v.sort_by_key(|d| (d.premier_jour().unwrap_or(d.date_devis), d.numero.clone()));
        v
    }

    /// Traite un devis de la file à chaque image : la fenêtre reste vivante et la progression s'affiche.
    fn traite_lot(&mut self, ctx: &egui::Context) {
        let Some(id) = self.lot.file.pop_front() else { return };
        ctx.request_repaint();
        let Some(d) = self.devis_by_id(id).cloned() else { return };
        let client = self.client_nom(d.client_id);
        if self.lot.contrat {
            let modele = self.p("modele_contrat");
            let valeurs = self.valeurs_contrat(&d);
            let pdf = self.lot.pdf;
            let r = self.contrat_nouveau(&d, &modele, &valeurs, pdf, false);
            let (ok, m) = match r {
                Ok(m) => (true, format!("Contrat ✔ {m}")),
                Err(e) => (false, format!("Contrat : {e}")),
            };
            self.lot.journal.push((d.numero.clone(), client.clone(), ok, m));
        }
        if !self.lot.facture.is_empty() {
            let genre = self.lot.facture.clone();
            let d = self.devis_by_id(id).cloned().unwrap_or(d);
            let (ok, m) = match self.facture_nouvelle(&d, &genre, false) {
                Ok(m) => (true, m),
                Err(e) => (false, format!("Facture {} : {e}", genre_facture_txt(&genre).to_lowercase())),
            };
            self.lot.journal.push((d.numero.clone(), client, ok, m));
        }
        if self.lot.file.is_empty() {
            let reussis = self.lot.journal.iter().filter(|j| j.2).count();
            let echecs = self.lot.journal.len() - reussis;
            let m = format!("Lot terminé : {} devis traités — {reussis} document(s) créé(s), {echecs} non créé(s) (voir le détail).", self.lot.total);
            if echecs > 0 {
                self.err(m)
            } else {
                self.ok(m)
            }
            self.reload();
        }
    }

    fn ui_lots(&mut self, ui: &mut egui::Ui) {
        Self::title(ui, "Créer en lot", "Contrats et factures (Word + PDF) pour plusieurs devis d'un coup : début d'année, série de factures…");
        let en_cours = self.lot.en_cours();
        let liste = self.devis_du_lot();
        // les devis cochés qui ne sont plus dans la liste filtrée sont décochés
        let visibles: std::collections::BTreeSet<i64> = liste.iter().map(|d| d.id).collect();
        self.lot.coches.retain(|id| visibles.contains(id));
        let annees = self.annees();
        let mut lancer = false;
        let mut ouvrir_dossier: Option<&str> = None;

        egui::ScrollArea::vertical().id_salt("lots").show(ui, |ui| {
            ui.add_enabled_ui(!en_cours, |ui| {
                // 1. choix des devis
                Self::white_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("1. Choisir les devis").strong().size(15.5).color(ACCENT));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Période :").color(GRIS));
                        ui.selectable_value(&mut self.lot.periode, 0, "Tous");
                        ui.selectable_value(&mut self.lot.periode, 1, "À venir (non passés)");
                        ui.selectable_value(&mut self.lot.periode, 2, format!("Année {}", self.today.year()));
                        ui.selectable_value(&mut self.lot.periode, 3, "Année :");
                        egui::ComboBox::from_id_salt("lot_annee").width(80.0).selected_text(self.lot.annee.to_string()).show_ui(ui, |ui| {
                            for a in &annees {
                                if ui.selectable_value(&mut self.lot.annee, *a, a.to_string()).clicked() {
                                    self.lot.periode = 3;
                                }
                            }
                        });
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut self.lot.seulement_acceptes, "Seulement les devis acceptés");
                        ui.checkbox(&mut self.lot.sans_contrat, "Seulement ceux sans contrat");
                        ui.checkbox(&mut self.lot.sans_facture, "Seulement ceux sans facture");
                    });
                    ui.horizontal(|ui| {
                        if ui.button("☑ Tout cocher").clicked() {
                            self.lot.coches = visibles.clone();
                        }
                        if ui.button("☐ Tout décocher").clicked() {
                            self.lot.coches.clear();
                        }
                        let total: f64 = liste.iter().filter(|d| self.lot.coches.contains(&d.id)).map(|d| d.total).sum();
                        ui.label(RichText::new(format!("{} devis proposés · {} cochés · {}", liste.len(), self.lot.coches.len(), euros(total))).color(GRIS));
                    });
                    ui.add_space(4.0);
                    ui.push_id("tlot", |ui| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                        TableBuilder::new(ui)
                            .striped(true)
                            .max_scroll_height(330.0)
                            .column(Column::exact(34.0))
                            .column(Column::exact(135.0))
                            .column(Column::remainder().at_least(160.0).clip(true))
                            .column(Column::exact(150.0).clip(true))
                            .column(Column::exact(110.0))
                            .column(Column::exact(85.0))
                            .column(Column::exact(80.0))
                            .column(Column::exact(80.0))
                            .column(Column::exact(90.0))
                            .header(24.0, |mut h| {
                                for t in ["", "N° devis", "Client", "Motif", "1er jour", "Total", "Statut", "Contrat", "Facturé"] {
                                    h.col(|ui| {
                                        ui.strong(t);
                                    });
                                }
                            })
                            .body(|body| {
                                body.rows(24.0, liste.len(), |mut row| {
                                    let d = &liste[row.index()];
                                    row.col(|ui| {
                                        let mut c = self.lot.coches.contains(&d.id);
                                        if ui.checkbox(&mut c, "").changed() {
                                            if c {
                                                self.lot.coches.insert(d.id);
                                            } else {
                                                self.lot.coches.remove(&d.id);
                                            }
                                        }
                                    });
                                    row.col(|ui| {
                                        ui.label(RichText::new(&d.numero).monospace());
                                    });
                                    row.col(|ui| {
                                        ui.label(self.client_nom(d.client_id));
                                    });
                                    row.col(|ui| {
                                        ui.label(self.motif_fr(d.motif_code));
                                    });
                                    row.col(|ui| {
                                        ui.label(d.premier_jour().map(pricing::date_fr).unwrap_or_default());
                                    });
                                    row.col(|ui| {
                                        ui.label(euros(d.total));
                                    });
                                    row.col(|ui| {
                                        let (t, c) = statut_devis_txt(&d.statut);
                                        ui.label(RichText::new(t).color(c));
                                    });
                                    row.col(|ui| {
                                        let n = self.contrats.iter().filter(|c| c.devis_id == d.id).count();
                                        ui.label(if n > 0 { RichText::new("✔ fait").color(VERT) } else { RichText::new("—").color(GRIS) });
                                    });
                                    row.col(|ui| {
                                        let f = self.facture_sum(d.id, None);
                                        ui.label(RichText::new(euros(f)).color(if f > 0.0 { VERT } else { GRIS }));
                                    });
                                });
                            });
                    });
                });
                ui.add_space(10.0);
                // 2. quoi créer
                Self::white_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("2. Que créer pour chaque devis coché ?").strong().size(15.5).color(ACCENT));
                    ui.checkbox(&mut self.lot.contrat, "Contrat (convention remplie depuis votre modèle Word)");
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Facture :");
                        for (k, t) in [("", "aucune"), ("acompte", "d'acompte"), ("solde", "de solde"), ("totale", "totale")] {
                            ui.radio_value(&mut self.lot.facture, k.to_string(), t);
                        }
                    });
                    ui.checkbox(&mut self.lot.pdf, "Archiver aussi les contrats en PDF").on_hover_text("Les factures sont toujours créées en Word et en PDF");
                    ui.label(
                        RichText::new("Chaque document est rangé par année dans Documents/Contrats et Documents/Factures, en Word (modifiable) et en PDF. Les devis déjà facturés ou sans montant sont signalés et passés.")
                            .small()
                            .color(GRIS),
                    );
                });
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let n = self.lot.coches.len();
                let rien = !self.lot.contrat && self.lot.facture.is_empty();
                let txt = format!("▶ Créer pour {n} devis");
                if ui.add_enabled(!en_cours && n > 0 && !rien, primary(&txt).min_size(egui::vec2(200.0, 34.0))).clicked() {
                    lancer = true;
                }
                if en_cours {
                    let fait = self.lot.total - self.lot.file.len();
                    ui.add(egui::ProgressBar::new(fait as f32 / self.lot.total.max(1) as f32).desired_width(320.0).text(format!("{fait} / {}", self.lot.total)));
                    if ui.button("Arrêter").clicked() {
                        self.lot.file.clear();
                    }
                }
            });
            if !self.lot.journal.is_empty() {
                ui.add_space(10.0);
                Self::white_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Résultat").strong().size(15.5));
                        if ui.button("📂 Dossier des contrats").clicked() {
                            ouvrir_dossier = Some("Contrats");
                        }
                        if ui.button("📂 Dossier des factures").clicked() {
                            ouvrir_dossier = Some("Factures");
                        }
                    });
                    for (num, client, ok, m) in self.lot.journal.iter().rev() {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(if *ok { "✔" } else { "⚠" }).color(if *ok { VERT } else { ORANGE }));
                            ui.label(RichText::new(num).monospace());
                            ui.label(RichText::new(client).strong());
                            ui.label(RichText::new(m).small().color(GRIS));
                        });
                    }
                });
            }
        });

        if lancer {
            let ids: Vec<i64> = liste.iter().filter(|d| self.lot.coches.contains(&d.id)).map(|d| d.id).collect();
            if self.lot.contrat && self.p("modele_contrat").trim().is_empty() {
                self.err("Choisissez d'abord le modèle Word de la convention dans Paramètres.");
            } else {
                self.lot.journal.clear();
                self.lot.total = ids.len();
                self.lot.file = ids.into_iter().collect();
                self.ok(format!("Création en cours pour {} devis…", self.lot.total));
            }
        }
        if let Some(sub) = ouvrir_dossier {
            let p = self.docs_dir(sub);
            let _ = std::fs::create_dir_all(&p);
            if !self.demo {
                open_path(&p);
            }
        }
    }

    // ------------------------------------------------------------ recettes
    fn annees(&self) -> Vec<i32> {
        let mut v: Vec<i32> = self.devis.iter().map(|d| d.exercice()).chain(self.charges.iter().map(|c| c.jour.year())).collect();
        v.push(self.today.year() - 1);
        v.push(self.today.year());
        v.push(self.today.year() + 1);
        v.extend(self.annees_ajoutees.iter().copied());
        v.sort();
        v.dedup();
        v
    }

    /// Crée l'année qui suit la dernière proposée (pour préparer devis, recettes et prévisions à venir).
    fn ajoute_annee(&mut self) -> i32 {
        let a = self.annees().into_iter().max().unwrap_or(self.today.year()) + 1;
        if !self.annees_ajoutees.contains(&a) {
            self.annees_ajoutees.push(a);
        }
        self.annees_ajoutees.sort();
        let txt = self.annees_ajoutees.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(",");
        let _ = self.db.set_param("annees_ajoutees", &txt);
        self.ok(format!("Année {a} créée : elle apparaît dans les devis, la création en lot, les recettes, les charges et le bilan."));
        a
    }

    fn annee_picker(&mut self, ui: &mut egui::Ui) {
        let mut ajouter = false;
        ui.horizontal(|ui| {
            ui.label("Année :");
            for a in self.annees() {
                if ui.selectable_label(self.annee == a, RichText::new(a.to_string()).strong()).clicked() {
                    self.annee = a;
                }
            }
            if ui.small_button("➕").on_hover_text("Créer l'année suivante (pour préparer l'avenir)").clicked() {
                ajouter = true;
            }
        });
        if ajouter {
            self.annee = self.ajoute_annee();
        }
    }

    fn ui_recettes(&mut self, ui: &mut egui::Ui) {
        Self::title(ui, "Recettes par année", "Locations acceptées dont le premier jour tombe dans l'année (comme les feuilles 2023 à 2027).");
        self.annee_picker(ui);
        let mut list: Vec<Devis> = self.devis.iter().filter(|d| d.statut == "accepte" && d.exercice() == self.annee).cloned().collect();
        list.sort_by_key(|d| d.premier_jour());
        let total: f64 = list.iter().map(|d| d.total).sum();
        let acomptes: f64 = list.iter().map(|d| self.calc(d).acompte).sum();
        let encaisse: f64 = list.iter().map(|d| self.paye_sum(d.id)).sum();
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            Self::card(ui, &format!("Total {}", self.annee), &euros(total), ACCENT, &format!("{} locations", list.len()));
            Self::card(ui, &format!("Acomptes ({} %)", self.regles.acompte_pct), &euros(acomptes), GRIS, "");
            Self::card(ui, "Encaissé", &euros(encaisse), VERT, "");
            Self::card(ui, "Reste à encaisser", &euros(total - encaisse), ORANGE, "");
        });
        ui.add_space(6.0);
        if ui.button("⬇ Exporter en CSV (Excel)").clicked() {
            let out = self.docs_dir("Exports").join(format!("Recettes {}.csv", self.annee));
            let mut s = String::from("\u{feff}N° devis;Client;Motif;Lieu;Premier jour;Dernier jour;Prix;Acompte;Encaissé;Reste\n");
            for d in &list {
                let c = self.calc(d);
                let p = self.paye_sum(d.id);
                s.push_str(&format!(
                    "{};{};{};{};{};{};{:.2};{:.2};{:.2};{:.2}\n",
                    d.numero,
                    self.client_nom(d.client_id).replace(';', ","),
                    self.motif_fr(d.motif_code),
                    c.lieu_fr,
                    d.premier_jour().map(pricing::date_fr).unwrap_or_default(),
                    d.dernier_jour().map(pricing::date_fr).unwrap_or_default(),
                    d.total,
                    c.acompte,
                    p,
                    d.total - p
                ));
            }
            if let Some(dir) = out.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            match std::fs::write(&out, s) {
                Ok(()) => {
                    self.ok(format!("Export créé : {}", out.display()));
                    if !self.demo {
                        open_path(&out)
                    }
                }
                Err(e) => self.err(e.to_string()),
            }
        }
        ui.add_space(6.0);
        let mut open = None;
        ui.push_id("trec", |ui| {
            { ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate); }
            TableBuilder::new(ui)
                .striped(true)
                .column(Column::exact(135.0))
                .column(Column::remainder().at_least(150.0).clip(true))
                .column(Column::exact(150.0).clip(true))
                .column(Column::exact(160.0).clip(true))
                .column(Column::exact(90.0))
                .column(Column::exact(85.0))
                .column(Column::exact(80.0))
                .column(Column::exact(85.0))
                .column(Column::exact(70.0))
                .header(24.0, |mut h| {
                    for t in ["N° devis", "Client", "Motif", "Lieu", "1er jour", "Prix", "Acompte", "Encaissé", ""] {
                        h.col(|ui| {
                            ui.strong(t);
                        });
                    }
                })
                .body(|body| {
                    body.rows(24.0, list.len(), |mut row| {
                        let d = &list[row.index()];
                        let c = self.calc(d);
                        row.col(|ui| {
                            ui.label(RichText::new(&d.numero).monospace());
                        });
                        row.col(|ui| {
                            ui.label(self.client_nom(d.client_id));
                        });
                        row.col(|ui| {
                            ui.label(self.motif_fr(d.motif_code));
                        });
                        row.col(|ui| {
                            ui.label(&c.lieu_fr);
                        });
                        row.col(|ui| {
                            ui.label(d.premier_jour().map(pricing::date_fr).unwrap_or_default()).on_hover_text(pricing::texte_dates(d).0);
                        });
                        row.col(|ui| {
                            ui.label(euros(d.total));
                        });
                        row.col(|ui| {
                            ui.label(euros(c.acompte));
                        });
                        row.col(|ui| {
                            let p = self.paye_sum(d.id);
                            ui.label(RichText::new(euros(p)).color(if p + 0.01 >= d.total { VERT } else { ORANGE }));
                        });
                        row.col(|ui| {
                            if ui.small_button("Ouvrir").clicked() {
                                open = Some(d.clone());
                            }
                        });
                    });
                });
        });
        if let Some(d) = open {
            self.devis_edit = Some(d);
            self.page = Page::Devis;
        }
    }

    // ------------------------------------------------------------ charges
    fn ui_charges(&mut self, ui: &mut egui::Ui) {
        Self::title(ui, "Charges", "Dépenses de l'établissement : ménage, entretien, matériel, salaires…");
        let mut add = false;
        let mut add_label = false;
        Self::white_frame().show(ui, |ui| {
            ui.label(RichText::new("Nouvelle dépense").strong());
            ui.horizontal_wrapped(|ui| {
                champ_date(ui, "cjour", &mut self.charge_new.jour);
                ui.add(egui::TextEdit::singleline(&mut self.charge_new.intitule).hint_text("Intitulé").desired_width(240.0));
                ui.add(egui::DragValue::new(&mut self.charge_new.montant).range(0.0..=1_000_000.0).speed(1.0).suffix(" €"));
                egui::ComboBox::from_id_salt("clabel").selected_text(self.charge_new.label.clone()).show_ui(ui, |ui| {
                    for l in &self.labels {
                        ui.selectable_value(&mut self.charge_new.label, l.clone(), l);
                    }
                });
                if ui.add(primary("➕ Enregistrer")).clicked() {
                    add = true;
                }
            });
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.new_label).hint_text("Nouveau label…").desired_width(160.0));
                if ui.button("Ajouter le label").clicked() {
                    add_label = true;
                }
            });
        });
        if add {
            if self.charge_new.intitule.trim().is_empty() || self.charge_new.montant <= 0.0 {
                self.err("Indiquez un intitulé et un montant.");
            } else {
                match self.db.insert_charge(&self.charge_new) {
                    Ok(()) => {
                        self.ok("Dépense enregistrée.");
                        self.charge_new.intitule.clear();
                        self.charge_new.montant = 0.0;
                        self.reload();
                    }
                    Err(e) => self.err(e),
                }
            }
        }
        if add_label {
            let l = std::mem::take(&mut self.new_label);
            let _ = self.db.add_charge_label(&l);
            self.reload();
        }
        ui.add_space(8.0);
        self.annee_picker(ui);
        let list: Vec<Charge> = self.charges.iter().filter(|c| c.jour.year() == self.annee).cloned().collect();
        let total: f64 = list.iter().map(|c| c.montant).sum();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("Total {} : {}", self.annee, euros(total))).strong().size(16.0));
            for l in &self.labels {
                let s: f64 = list.iter().filter(|c| &c.label == l).map(|c| c.montant).sum();
                if s > 0.0 {
                    ui.label(RichText::new(format!("· {l} : {}", euros(s))).color(GRIS));
                }
            }
        });
        let mut del = None;
        ui.push_id("tcharges", |ui| {
            { ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate); }
            TableBuilder::new(ui)
                .striped(true)
                .column(Column::exact(90.0))
                .column(Column::remainder().at_least(150.0).clip(true))
                .column(Column::exact(100.0))
                .column(Column::exact(110.0))
                .column(Column::exact(40.0))
                .header(24.0, |mut h| {
                    for t in ["Date", "Intitulé", "Montant", "Label", ""] {
                        h.col(|ui| {
                            ui.strong(t);
                        });
                    }
                })
                .body(|body| {
                    body.rows(24.0, list.len(), |mut row| {
                        let c = &list[row.index()];
                        row.col(|ui| {
                            ui.label(pricing::date_fr(c.jour));
                        });
                        row.col(|ui| {
                            ui.label(&c.intitule);
                        });
                        row.col(|ui| {
                            ui.label(euros(c.montant));
                        });
                        row.col(|ui| {
                            ui.label(&c.label);
                        });
                        row.col(|ui| {
                            if ui.small_button("🗑").clicked() {
                                del = Some(c.clone());
                            }
                        });
                    });
                });
        });
        if let Some(c) = del {
            self.confirm = Some((format!("Supprimer la dépense « {} » ({}) ?", c.intitule, euros(c.montant)), Action::DeleteCharge(c.id)));
        }
    }

    // ------------------------------------------------------------ bilan
    fn ui_bilan(&mut self, ui: &mut egui::Ui) {
        Self::title(ui, "Bilan & prévisionnel", "Recettes, charges et résultat de l'année, comparés au prévisionnel.");
        self.annee_picker(ui);
        let an = self.annee;
        let acceptes: Vec<Devis> = self.devis.iter().filter(|d| d.statut == "accepte" && d.exercice() == an).cloned().collect();
        let recettes: f64 = acceptes.iter().map(|d| d.total).sum();
        let charges: f64 = self.charges.iter().filter(|c| c.jour.year() == an).map(|c| c.montant).sum();
        let encaisse: f64 = self.factures.iter().filter(|f| f.statut == "payee" && f.date_paiement.map(|p| p.year() == an).unwrap_or(false)).map(|f| f.montant).sum();
        let prev: f64 = self.previsions.iter().filter(|p| p.annee == an as i64).map(|p| p.montant).sum();
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            Self::card(ui, "Recettes (locations)", &euros(recettes), ACCENT, &format!("{} locations", acceptes.len()));
            Self::card(ui, "Charges", &euros(charges), ORANGE, "");
            Self::card(ui, "Résultat", &euros(recettes - charges), if recettes >= charges { VERT } else { ACCENT }, "");
            Self::card(ui, "Encaissé dans l'année", &euros(encaisse), VERT, "");
            let note = if prev > 0.0 { format!("réalisé à {:.0} %", recettes / prev * 100.0) } else { String::new() };
            Self::card(ui, "Prévisionnel", &euros(prev), GRIS, &note);
        });
        ui.add_space(10.0);
        ui.label(RichText::new(format!("Mois par mois — {an}")).strong());
        let mut rec = [0.0f64; 12];
        let mut chg = [0.0f64; 12];
        for d in &acceptes {
            if let Some(j) = d.premier_jour() {
                rec[j.month0() as usize] += d.total;
            }
        }
        for c in self.charges.iter().filter(|c| c.jour.year() == an) {
            chg[c.jour.month0() as usize] += c.montant;
        }
        let max = rec.iter().chain(chg.iter()).cloned().fold(1.0, f64::max);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(900.0), 190.0), egui::Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 8.0, Color32::WHITE);
        let mois = ["janv", "févr", "mars", "avr", "mai", "juin", "juil", "août", "sept", "oct", "nov", "déc"];
        let w = (rect.width() - 30.0) / 12.0;
        let base = rect.bottom() - 22.0;
        let h = rect.height() - 40.0;
        for i in 0..12 {
            let x = rect.left() + 15.0 + i as f32 * w;
            let hr = (rec[i] / max) as f32 * h;
            let hc = (chg[i] / max) as f32 * h;
            p.rect_filled(egui::Rect::from_min_max(egui::pos2(x + w * 0.15, base - hr), egui::pos2(x + w * 0.48, base)), 2.0, ACCENT);
            p.rect_filled(egui::Rect::from_min_max(egui::pos2(x + w * 0.52, base - hc), egui::pos2(x + w * 0.85, base)), 2.0, ORANGE);
            p.text(egui::pos2(x + w * 0.5, base + 10.0), egui::Align2::CENTER_CENTER, mois[i], egui::FontId::proportional(11.0), GRIS);
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("■ recettes").color(ACCENT));
            ui.label(RichText::new("■ charges").color(ORANGE));
        });
        ui.add_space(10.0);
        let mut par_motif: BTreeMap<String, (usize, f64)> = BTreeMap::new();
        for d in &acceptes {
            let k = self.motif(d.motif_code).map(|m| m.fr.clone()).unwrap_or_else(|| "—".into());
            let e = par_motif.entry(k).or_default();
            e.0 += 1;
            e.1 += d.total;
        }
        let par_label: Vec<(String, f64)> = self.labels.iter().map(|l| (l.clone(), self.charges.iter().filter(|c| c.jour.year() == an && &c.label == l).map(|c| c.montant).sum())).collect();
        let prevs: Vec<Prevision> = self.previsions.iter().filter(|p| p.annee == an as i64).cloned().collect();
        let mut del = None;
        let mut add_prev = false;
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.label(RichText::new("Recettes par motif").strong());
            egui::Grid::new("gmotifs").striped(true).num_columns(3).show(ui, |ui| {
                for (k, (n, s)) in &par_motif {
                    ui.label(k);
                    ui.label(format!("{n}"));
                    ui.label(euros(*s));
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            ui.label(RichText::new("Charges par label").strong());
            egui::Grid::new("glabels").striped(true).num_columns(2).show(ui, |ui| {
                for (l, s) in &par_label {
                    ui.label(l);
                    ui.label(euros(*s));
                    ui.end_row();
                }
            });

            let ui = &mut cols[1];
            ui.label(RichText::new(format!("Prévisionnel {an}")).strong());
            egui::Grid::new("gprev").striped(true).num_columns(3).show(ui, |ui| {
                for p in &prevs {
                    ui.label(&p.libelle);
                    ui.label(euros(p.montant));
                    if ui.small_button("🗑").clicked() {
                        del = Some(p.id);
                    }
                    ui.end_row();
                }
            });
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.prev_new.libelle).hint_text("Location prévue…").desired_width(170.0));
                ui.add(egui::DragValue::new(&mut self.prev_new.montant).range(0.0..=1_000_000.0).speed(10.0).suffix(" €"));
                if ui.button("➕").clicked() {
                    add_prev = true;
                }
            });
        });
        if let Some(id) = del {
            let _ = self.db.delete_prevision(id);
            self.reload();
        }
        if add_prev && self.prev_new.montant > 0.0 {
            self.prev_new.annee = an as i64;
            if self.prev_new.libelle.trim().is_empty() {
                self.prev_new.libelle = "Prévision".into();
            }
            let _ = self.db.insert_prevision(&self.prev_new);
            self.prev_new.libelle.clear();
            self.prev_new.montant = 0.0;
            self.reload();
        }
    }

    // ------------------------------------------------------------ tarifs
    fn ui_tarifs(&mut self, ui: &mut egui::Ui) {
        Self::title(ui, "Tarifs & motifs", "Grilles de prix utilisées par le calcul des devis (modifiables).");
        let mut save: Option<Tarif> = None;
        let mut del: Option<(String, f64)> = None;
        let mut save_m: Option<Motif> = None;
        let mut regles_changed = false;
        let tarifs = self.tarifs.clone();
        let motifs = self.motifs.clone();
        egui::ScrollArea::vertical().id_salt("tarifs").show(ui, |ui| {
            ui.columns(2, |cols| {
                for (i, (cat, titre)) in [("studio", "Salle principale — prix selon le nombre de jours"), ("foyer", "Foyer"), ("reunion", "Salle de réunion"), ("technicien", "Technicien")].iter().enumerate() {
                    let ui = &mut cols[i % 2];
                    ui.label(RichText::new(*titre).strong().size(15.0));
                    egui::Grid::new(format!("gt{cat}")).striped(true).num_columns(4).spacing([10.0, 4.0]).show(ui, |ui| {
                        ui.label(RichText::new("Code").color(GRIS));
                        ui.label(RichText::new("Libellé").color(GRIS));
                        ui.label(RichText::new("Prix").color(GRIS));
                        ui.label("");
                        ui.end_row();
                        for t in tarifs.iter().filter(|t| t.categorie == *cat) {
                            let mut t2 = t.clone();
                            ui.label(format!("{}", t.code));
                            let r1 = ui.add(egui::TextEdit::singleline(&mut t2.libelle).desired_width(130.0));
                            let r2 = ui.add(egui::DragValue::new(&mut t2.prix).range(0.0..=100000.0).speed(10.0).suffix(" €"));
                            if (r1.changed() || r2.changed()) && (t2.libelle != t.libelle || t2.prix != t.prix) {
                                save = Some(t2);
                            }
                            if t.code != 0.0 && ui.small_button("✖").clicked() {
                                del = Some((cat.to_string(), t.code));
                            }
                            ui.end_row();
                        }
                    });
                    ui.add_space(10.0);
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(RichText::new("Ajouter un tarif :").strong());
                egui::ComboBox::from_id_salt("tcat").selected_text(match self.tarif_new.categorie.as_str() { "studio" => "Salle principale", "foyer" => "Foyer", "reunion" => "Salle de réunion", _ => "Technicien" }).show_ui(ui, |ui| {
                    for (c, l) in [("studio", "Salle principale"), ("foyer", "Foyer"), ("reunion", "Salle de réunion"), ("technicien", "Technicien")] {
                        ui.selectable_value(&mut self.tarif_new.categorie, c.to_string(), l);
                    }
                });
                ui.add(egui::DragValue::new(&mut self.tarif_new.code).range(0.0..=99.0).speed(0.5).prefix("code "));
                ui.add(egui::TextEdit::singleline(&mut self.tarif_new.libelle).hint_text("Libellé").desired_width(140.0));
                ui.add(egui::DragValue::new(&mut self.tarif_new.prix).range(0.0..=100000.0).speed(10.0).suffix(" €"));
                if ui.button("➕ Ajouter").clicked() {
                    save = Some(self.tarif_new.clone());
                }
            });
            ui.add_space(10.0);
            ui.label(RichText::new("Règles de calcul").strong().size(15.0));
            egui::Grid::new("gregles").num_columns(2).spacing([12.0, 5.0]).show(ui, |ui| {
                for (k, l) in [
                    ("prix_tapis", "Tapis de danse (€)"),
                    ("surtaxe_unite", "Surtaxe : prix d'une unité (€)"),
                    ("remise_unite", "Remise : prix d'une unité (€)"),
                    ("acompte_pct", "Acompte (% du total)"),
                    ("validite_mois", "Validité du devis (mois)"),
                    ("delai_paiement", "Délai de paiement des factures (jours)"),
                ] {
                    ui.label(l);
                    let v = self.params.entry(k.to_string()).or_default();
                    if ui.add(egui::TextEdit::singleline(v).desired_width(80.0)).lost_focus() {
                        regles_changed = true;
                    }
                    ui.end_row();
                }
            });
            ui.add_space(10.0);
            ui.label(RichText::new("Motifs (pour / für)").strong().size(15.0));
            egui::Grid::new("gmot").striped(true).num_columns(3).spacing([10.0, 4.0]).show(ui, |ui| {
                for m in &motifs {
                    let mut m2 = m.clone();
                    ui.label(m.code.to_string());
                    let r1 = ui.add(egui::TextEdit::singleline(&mut m2.fr).desired_width(220.0));
                    let r2 = ui.add(egui::TextEdit::singleline(&mut m2.de).desired_width(220.0));
                    if (r1.changed() || r2.changed()) && (m2.fr != m.fr || m2.de != m.de) {
                        save_m = Some(m2);
                    }
                    ui.end_row();
                }
            });
            if self.motif_new.code == 0 {
                self.motif_new.code = motifs.iter().map(|m| m.code).max().unwrap_or(100) + 1;
            }
            ui.horizontal(|ui| {
                ui.label(format!("Nouveau motif {}", self.motif_new.code));
                ui.add(egui::TextEdit::singleline(&mut self.motif_new.fr).hint_text("Français").desired_width(200.0));
                ui.add(egui::TextEdit::singleline(&mut self.motif_new.de).hint_text("Deutsch").desired_width(200.0));
                if ui.button("➕ Ajouter").clicked() && !self.motif_new.fr.trim().is_empty() {
                    save_m = Some(self.motif_new.clone());
                    self.motif_new = Motif::default();
                }
            });
        });
        if regles_changed {
            for k in REGLES_KEYS {
                let v = self.p(k);
                let _ = self.db.set_param(k, &v);
            }
            self.apply_regles();
            self.ok("Règles de calcul enregistrées.");
        }
        if let Some(m) = save_m {
            match self.db.save_motif(&m) {
                Ok(()) => self.ok("Motif enregistré."),
                Err(e) => self.err(e),
            }
            self.reload();
        }
        if let Some(t) = save {
            match self.db.save_tarif(&t) {
                Ok(()) => self.ok(format!("Tarif {} {} enregistré.", t.categorie, t.code)),
                Err(e) => self.err(e),
            }
            self.reload();
        }
        if let Some((c, code)) = del {
            let _ = self.db.delete_tarif(&c, code);
            self.reload();
        }
    }

    // ------------------------------------------------------------ paramètres
    fn ui_parametres(&mut self, ui: &mut egui::Ui) {
        Self::title(ui, "Paramètres", "Textes des documents, dossiers, import de l'ancien classeur et sauvegarde.");
        let mut save = false;
        let mut backup = false;
        let mut import_click = false;
        let mut histo_click = false;
        let mut logo_choisi: Option<(&str, PathBuf)> = None;
        egui::ScrollArea::vertical().id_salt("params").show(ui, |ui| {
            ui.label(RichText::new("Établissement").strong().size(15.0));
            ui.label(RichText::new("Nom et logos utilisés dans l'application, sur l'écran de connexion et sur les devis, factures (PDF).").color(GRIS));
            egui::Grid::new("getab").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                for (k, l, aide) in [
                    ("etab_nom", "Nom de l'établissement", "affiché en haut de l'application et des documents"),
                    ("nom_lieu", "Nom du lieu loué", "utilisé dans les intitulés : « Location … », « Foyer … », « Salle de réunion … »"),
                ] {
                    ui.label(l);
                    ui.vertical(|ui| {
                        let v = self.params.entry(k.to_string()).or_default();
                        if ui.add(egui::TextEdit::singleline(v).desired_width(420.0)).lost_focus() {
                            save = true;
                        }
                        ui.label(RichText::new(aide).small().color(GRIS));
                    });
                    ui.end_row();
                }
                for (k, l) in [("logo", "Logo principal (en-tête)"), ("logo2", "Logo secondaire (pied de page des PDF)")] {
                    ui.label(l);
                    ui.horizontal(|ui| {
                        let actuel = self.p(k);
                        let nom = Path::new(&actuel).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| "aucun".into());
                        ui.label(RichText::new(nom).monospace());
                        if ui.button("Choisir une image…").clicked() {
                            if let Some(f) = rfd::FileDialog::new().add_filter("Image", &["png", "jpg", "jpeg"]).pick_file() {
                                logo_choisi = Some((k, f));
                            }
                        }
                        if !actuel.is_empty() && ui.button("Retirer").clicked() {
                            logo_choisi = Some((k, PathBuf::new()));
                        }
                    });
                    ui.end_row();
                }
                ui.label("Aperçu");
                ui.horizontal(|ui| {
                    self.dessine_logo(ui, 40.0);
                    ui.label(RichText::new(self.etablissement()).strong().size(17.0));
                });
                ui.end_row();
            });
            ui.add_space(12.0);
            ui.label(RichText::new("En-tête et textes des devis / factures").strong().size(15.0));
            egui::Grid::new("gparams").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                for (k, l, multi) in [
                    ("ville", "Ville (« Vienne, le … »)", false),
                    ("expediteur", "Expéditeur (une ligne par ligne)", true),
                    ("conditions", "Conditions (une par ligne)", true),
                    ("tva", "Mention TVA", false),
                    ("pied", "Pied de page", true),
                    ("banque", "Banque", false),
                    ("iban", "IBAN", false),
                    ("bic", "BIC", false),
                ] {
                    ui.label(l);
                    let v = self.params.entry(k.to_string()).or_default();
                    let r = if multi { ui.add(egui::TextEdit::multiline(v).desired_rows(3).desired_width(620.0)) } else { ui.add(egui::TextEdit::singleline(v).desired_width(620.0)) };
                    if r.lost_focus() {
                        save = true;
                    }
                    ui.end_row();
                }
            });
            ui.add_space(12.0);
            ui.label(RichText::new("Dossiers").strong().size(15.0));
            ui.horizontal(|ui| {
                ui.label("Documents créés (devis, factures, contrats) :");
                ui.label(RichText::new(self.p("dossier_documents")).monospace());
                if ui.button("Changer…").clicked() {
                    if let Some(p) = rfd::FileDialog::new().pick_folder() {
                        let s = p.to_string_lossy().to_string();
                        let _ = self.db.set_param("dossier_documents", &s);
                        self.params.insert("dossier_documents".into(), s);
                    }
                }
                if ui.button("Ouvrir").clicked() {
                    let p = PathBuf::from(self.p("dossier_documents"));
                    let _ = std::fs::create_dir_all(&p);
                    open_path(&p);
                }
            });
            egui::Grid::new("gmodeles").num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
                for (k, l) in [
                    ("modele_contrat", "Modèle Word de la convention"),
                    ("modele_facture_acompte", "Modèle Word facture d'acompte"),
                    ("modele_facture", "Modèle Word facture (solde / totale)"),
                ] {
                    ui.label(l);
                    let v = self.params.entry(k.to_string()).or_default();
                    if ui.add(egui::TextEdit::singleline(v).desired_width(520.0)).lost_focus() {
                        let v = v.clone();
                        let _ = self.db.set_param(k, &v);
                    }
                    if ui.button("Choisir…").clicked() {
                        if let Some(p) = rfd::FileDialog::new().add_filter("Word", &["docx", "doc"]).pick_file() {
                            let s = p.to_string_lossy().to_string();
                            let _ = self.db.set_param(k, &s);
                            self.params.insert(k.into(), s);
                        }
                    }
                    ui.end_row();
                }
            });
            ui.label(RichText::new("Vos modèles de publipostage sont remplis directement, sans Word ni Excel : Devis_N, Asso, Contact, Adresse_, Code_Postal, Ville_, Prix, Acompte, Reste_à_payer, Date_J1…J7, Répétition_1…3, Lieu, Platz, Motif1, Motif_Allemand, Convention_, Convention__1mois, Today… (ou des repères {{Asso}}). Les anciens .doc sont convertis une fois avec LibreOffice.").small().color(GRIS));
            ui.add_space(12.0);
            ui.label(RichText::new("Base de données").strong().size(15.0));
            ui.label(format!("Fichier : {}", if self.demo { "(démonstration en mémoire)".to_string() } else { db_path().display().to_string() }));
            if ui.button("💾 Faire une sauvegarde…").clicked() {
                backup = true;
            }
            ui.add_space(12.0);
            ui.label(RichText::new("Reprendre les données de l'ancien classeur Excel").strong().size(15.0));
            ui.label(RichText::new("Clients, motifs, devis (Suivi_Devis et feuilles 2023 à 2027), numéros de facture payés et charges. Les données déjà présentes ne sont pas dupliquées.").color(GRIS));
            ui.horizontal(|ui| {
                let v = self.params.entry("source_excel".into()).or_default();
                ui.add(egui::TextEdit::singleline(v).desired_width(520.0));
                if ui.button("Choisir…").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("Excel", &["xlsm", "xlsx"]).pick_file() {
                        self.params.insert("source_excel".into(), p.to_string_lossy().to_string());
                    }
                }
                if ui.add(primary("⬇ Importer")).clicked() {
                    import_click = true;
                }
            });
            ui.add_space(12.0);
            ui.label(RichText::new("Reprendre l'historique des conventions et factures (années précédentes)").strong().size(15.0));
            ui.label(
                RichText::new(
                    "1) Importez d'abord le classeur ci-dessus : il contient tous les devis depuis 2023 (Suivi_Devis + feuilles annuelles). \
                     2) Indiquez ici le dossier où sont rangées vos anciennes conventions et factures (Word ou PDF, sous-dossiers compris) : \
                     chaque fichier dont le nom ou le contenu porte un numéro SMJB-… est relié à son devis et apparaît dans la fiche du devis. \
                     Les modèles vierges sont ignorés.",
                )
                .color(GRIS),
            );
            ui.horizontal(|ui| {
                let v = self.params.entry("dossier_historique".into()).or_default();
                ui.add(egui::TextEdit::singleline(v).desired_width(520.0));
                if ui.button("Choisir…").clicked() {
                    if let Some(p) = rfd::FileDialog::new().pick_folder() {
                        self.params.insert("dossier_historique".into(), p.to_string_lossy().to_string());
                    }
                }
                if ui.add(primary("⬇ Reprendre l'historique")).clicked() {
                    histo_click = true;
                }
            });
            ui.label(RichText::new(format!("{} document(s) d'historique connus.", self.documents.len())).color(GRIS));
        });
        if histo_click {
            let p = PathBuf::from(self.p("dossier_historique"));
            self.confirm = Some((format!("Parcourir « {} » et relier les conventions / factures aux devis ?", p.display()), Action::Historique(p)));
        }
        if let Some((k, f)) = logo_choisi {
            let r = if f.as_os_str().is_empty() {
                self.params.insert(k.into(), String::new());
                self.logo_cache = None;
                self.db.set_param(k, "")
            } else {
                self.enregistre_logo(k, &f)
            };
            match r {
                Ok(()) => self.ok("Logo enregistré."),
                Err(e) => self.err(e),
            }
        }
        if save {
            self.apply_regles();
            for k in TEXTE_KEYS {
                let v = self.p(k);
                let _ = self.db.set_param(k, &v);
            }
            self.ok("Paramètres enregistrés.");
        }
        if backup {
            if let Some(p) = rfd::FileDialog::new().set_file_name(format!("gestion-location-{}.sqlite", self.today.format("%Y-%m-%d"))).save_file() {
                match self.db.backup_to(&p) {
                    Ok(()) => self.ok(format!("Sauvegarde créée : {}", p.display())),
                    Err(e) => self.err(e),
                }
            }
        }
        if import_click {
            let p = PathBuf::from(self.p("source_excel"));
            let name = p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
            self.confirm = Some((format!("Importer les données de « {name} » ?"), Action::Import(p)));
        }
    }

    fn do_action(&mut self, a: Action) {
        let r = match a {
            Action::DeleteClient(id) => self.db.delete_client(id).map(|_| {
                self.client_edit = None;
                "Client supprimé.".to_string()
            }),
            Action::DeleteDevis(id, avec_factures) => self.db.delete_devis(id, avec_factures).map(|_| {
                self.devis_edit = None;
                "Devis supprimé (les fichiers Word / PDF déjà créés restent dans le dossier Documents).".to_string()
            }),
            Action::DeleteCharge(id) => self.db.delete_charge(id).map(|_| "Dépense supprimée.".to_string()),
            Action::AnnulerFacture(id) => self.db.set_facture_statut(id, "annulee", None).map(|_| "Facture annulée.".to_string()),
            Action::DeleteContrat(id) => self.db.delete_contrat(id).map(|_| "Contrat retiré de la liste.".to_string()),
            Action::SupprimeCompte(id) => self.db.supprime_utilisateur(id).map(|_| "Compte supprimé.".to_string()),
            Action::Import(_) | Action::Historique(_) if self.db.admin().is_err() => Err("Import réservé aux administrateurs.".to_string()),
            Action::Import(p) => {
                let _ = self.db.set_param("source_excel", &p.to_string_lossy());
                import::importe(&mut self.db, &p).map(|b| {
                    format!(
                        "Import terminé : {} client(s), {} devis, {} facture(s), {} charge(s) ajoutés ({} ligne(s) illisible(s) ignorée(s)).",
                        b.clients, b.devis, b.factures, b.charges, b.ignores
                    )
                })
            }
            Action::Historique(p) => {
                let _ = self.db.set_param("dossier_historique", &p.to_string_lossy());
                let modeles: Vec<PathBuf> = ["modele_contrat", "modele_facture", "modele_facture_acompte"].iter().map(|k| PathBuf::from(self.p(k))).collect();
                historique::reprend(&self.db, &p, &modeles).map(|b| {
                    format!(
                        "Historique : {} fichier(s) parcouru(s), {} nouveau(x) — {} convention(s), {} facture(s), {} devis — {} relié(s) à un devis, {} sans numéro SMJB.",
                        b.fichiers, b.nouveaux, b.conventions, b.factures, b.devis, b.relies, b.sans_numero
                    )
                })
            }
        };
        match r {
            Ok(m) => self.ok(m),
            Err(e) => self.err(e),
        }
        self.reload();
    }

    fn confirm_window(&mut self, ctx: &egui::Context) {
        let Some((q, a)) = self.confirm.clone() else { return };
        let mut close = false;
        let mut yes = false;
        egui::Window::new("Confirmation").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label(RichText::new(q).size(15.0));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add(primary("Oui")).clicked() {
                    yes = true;
                    close = true;
                }
                if ui.button("Non").clicked() {
                    close = true;
                }
            });
        });
        if yes {
            self.do_action(a);
        }
        if close {
            self.confirm = None;
        }
    }

    fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let Some(shot) = self.shot.as_mut() else { return };
        shot.frames += 1;
        ctx.request_repaint();
        let mut image = None;
        ctx.input(|i| {
            for e in &i.raw.events {
                if let egui::Event::Screenshot { image: img, .. } = e {
                    image = Some(img.clone());
                }
            }
        });
        if let Some(img) = image {
            let path = shot.path.clone();
            if let Some(p) = path.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            let [w, h] = img.size;
            let mut buf = Vec::with_capacity(w * h * 4);
            for px in &img.pixels {
                buf.extend_from_slice(&[px.r(), px.g(), px.b(), 255]);
            }
            if let Some(rgba) = image::RgbaImage::from_raw(w as u32, h as u32, buf) {
                if let Err(e) = rgba.save(&path) {
                    eprintln!("capture : {e}");
                }
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if shot.frames >= 120 && !shot.requested {
            shot.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        if shot.frames > 900 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_screenshot(ctx);
        // ---- sécurité : rien n'est affiché sans connexion
        if self.session.is_none() {
            self.status_bar(ctx);
            self.ui_connexion(ctx);
            return;
        }
        // verrouillage automatique après inactivité
        let actif = ctx.input(|i| !i.events.is_empty() || i.pointer.is_moving() || i.pointer.any_down());
        if actif || self.demo {
            self.derniere_activite = std::time::Instant::now();
        }
        let minutes = self.verrou_minutes();
        if minutes > 0 && !self.lot.en_cours() {
            if self.derniere_activite.elapsed() > std::time::Duration::from_secs(minutes * 60) {
                self.deconnecte(&format!("Session verrouillée après {minutes} minutes sans activité. Reconnectez-vous."));
                return;
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(30));
        }
        if !self.page_permise(self.page) {
            self.page = Page::Tableau;
        }
        self.traite_lot(ctx);
        self.nav(ctx);
        self.status_bar(ctx);
        egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::from_rgb(246, 244, 242)).inner_margin(18.0)).show(ctx, |ui| match self.page {
            Page::Tableau => self.ui_tableau(ui),
            Page::Clients => self.ui_clients(ui),
            Page::Devis => self.ui_devis(ui),
            Page::Factures => self.ui_factures(ui),
            Page::Contrats => self.ui_contrats(ui),
            Page::Lots => self.ui_lots(ui),
            Page::Recettes => self.ui_recettes(ui),
            Page::Charges => self.ui_charges(ui),
            Page::Bilan => self.ui_bilan(ui),
            Page::Tarifs => self.ui_tarifs(ui),
            Page::Parametres => self.ui_parametres(ui),
            Page::Comptes => self.ui_comptes(ui),
        });
        self.fenetre_mon_compte(ctx);
        self.confirm_window(ctx);
    }
}

fn setup_style(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::light());
    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.visuals.selection.bg_fill = Color32::from_rgb(214, 170, 170);
        s.visuals.selection.stroke = egui::Stroke::new(1.0_f32, ACCENT);
        s.visuals.hyperlink_color = ACCENT;
        s.visuals.panel_fill = Color32::from_rgb(252, 251, 250);
        // cases de saisie bien visibles : fond légèrement teinté et contour
        s.visuals.extreme_bg_color = Color32::from_rgb(247, 245, 243);
        s.visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, Color32::from_gray(200));
        s.visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, Color32::from_rgb(170, 110, 110));
        for (_, f) in s.text_styles.iter_mut() {
            f.size *= 1.06;
        }
    });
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
        // c'est le dernier jour qui compte
        d.jours.push(NaiveDate::from_ymd_opt(2026, 11, 20).unwrap());
        assert!(!est_verrouille(&d, today));
        // dans la démonstration : l'événement d'il y a 60 jours est verrouillé et apparaît « à payer »
        let app = App::construit(None, None, true);
        let vieux: Vec<&Devis> = app.devis.iter().filter(|d| app.verrouille(d)).collect();
        assert_eq!(vieux.len(), 1);
        assert!(vieux[0].total - app.paye_sum(vieux[0].id) > 0.0);
        assert_eq!(app.etat_contrat(vieux[0]).0, "Non fait");
    }

    #[test]
    fn deconnexion_bloque_tout() {
        let mut app = App::construit(None, None, true);
        assert!(app.session.is_some());
        assert!(app.page_permise(Page::Comptes));
        app.deconnecte("Vous êtes déconnecté.");
        assert!(app.session.is_none());
        assert!(app.db.save_client(&Client { nom: "Intrus".into(), ..Default::default() }).is_err(), "aucune écriture sans session");
        assert!(!app.page_permise(Page::Parametres));
        assert!(!app.page_permise(Page::Lots));
        // compte réel : création du premier administrateur puis connexion
        app.db.role = None;
        app.db.cree_utilisateur("direction", "", "Salle#2026", Role::Admin).unwrap();
        let u = app.db.connexion("direction", "Salle#2026").unwrap();
        app.ouvre_session(u);
        assert_eq!(app.role(), Role::Admin);
        assert!(app.db.save_client(&Client { nom: "Ok".into(), ..Default::default() }).is_ok());
        // un compte « Gestion » ne voit ni les paramètres ni les comptes
        app.db.cree_utilisateur("assistante", "", "Gestion#2026", Role::Gestion).unwrap();
        let g = app.db.connexion("assistante", "Gestion#2026").unwrap();
        app.ouvre_session(g);
        assert!(!app.page_permise(Page::Comptes) && !app.page_permise(Page::Parametres) && app.page_permise(Page::Lots));
        let p = mot_de_passe_provisoire();
        assert!(crate::comptes::controle_mdp(&p).is_ok(), "{p}");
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

    /// Années : précédente, en cours et suivante toujours proposées ; « ➕ » crée les suivantes et s'en souvient.
    #[test]
    fn annees_proposees_et_creees() {
        let mut app = App::construit(None, None, true);
        let y = app.today.year();
        let a = app.annees();
        assert!(a.contains(&(y - 1)) && a.contains(&y) && a.contains(&(y + 1)));
        assert_eq!(app.ajoute_annee(), y + 2);
        assert_eq!(app.ajoute_annee(), y + 3);
        assert!(app.annees().contains(&(y + 3)));
        assert_eq!(app.db.param("annees_ajoutees").as_deref(), Some(format!("{},{}", y + 2, y + 3).as_str()));
        // la liste des devis peut filtrer sur une année future (vide) ou passée sans erreur
        app.devis_periode = 2;
        app.devis_annee = y + 3;
        assert!(app.devis.iter().all(|d| d.exercice() != y + 3));
    }

    /// Création en lot : un contrat et une facture par devis coché, sans double facturation.
    #[test]
    fn lot_de_contrats_et_factures() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let modele = root.join("../docs/Convention Type à modifier.docx");
        let mut app = App::construit(None, None, true); // base de démonstration en mémoire
        let sortie = root.join("shots/lot-test");
        app.params.insert("dossier_documents".into(), sortie.to_string_lossy().to_string());
        app.params.insert("modele_facture".into(), String::new());
        app.params.insert("modele_facture_acompte".into(), String::new());
        let avec_modele = modele.exists();
        app.params.insert("modele_contrat".into(), if avec_modele { modele.to_string_lossy().to_string() } else { String::new() });
        // tous les devis acceptés, quelle que soit la période
        app.lot.periode = 0;
        app.lot.contrat = avec_modele;
        app.lot.pdf = false; // pas besoin de LibreOffice pour ce test
        app.lot.facture = "solde".into();
        let ids: Vec<i64> = app.devis_du_lot().iter().map(|d| d.id).collect();
        assert_eq!(ids.len(), 4, "4 devis acceptés dans la démonstration");
        let factures_avant = app.factures.len();
        let contrats_avant = app.contrats.len();
        app.lot.total = ids.len();
        app.lot.file = ids.iter().copied().collect();
        let ctx = egui::Context::default();
        let mut tours = 0;
        while app.lot.en_cours() {
            app.traite_lot(&ctx);
            tours += 1;
            assert!(tours <= 4);
        }
        for j in &app.lot.journal {
            println!("{j:?}");
        }
        assert!(app.lot.journal.iter().all(|j| j.2), "chaque document du lot est créé");
        assert_eq!(app.factures.len(), factures_avant + 4, "une facture de solde par devis");
        if avec_modele {
            assert_eq!(app.contrats.len(), contrats_avant + 4, "un contrat par devis");
        }
        // relancer la même facture sur le même lot est refusé proprement (déjà facturé)
        app.lot.journal.clear();
        app.lot.contrat = false;
        app.lot.file = ids.iter().copied().collect();
        while app.lot.en_cours() {
            app.traite_lot(&ctx);
        }
        assert!(app.lot.journal.iter().all(|j| !j.2));
        assert_eq!(app.factures.len(), factures_avant + 4);
    }

    /// Contrat modifié dans Word après coup : le PDF archivé est refait à l'ouverture.
    #[test]
    fn pdf_refait_apres_modification_word() {
        let shots = Path::new(env!("CARGO_MANIFEST_DIR")).join("shots");
        let src = shots.join("contrat-test.docx");
        if !src.exists() || docx::vers_pdf(&src).is_err() {
            return; // pas de LibreOffice ici
        }
        let w = shots.join("cycle-word.docx");
        std::fs::copy(&src, &w).unwrap();
        let pdf = App::pdf_a_jour(Some(&w.to_string_lossy()), None).unwrap().unwrap();
        assert!(pdf.exists());
        let t1 = std::fs::metadata(&pdf).unwrap().modified().unwrap();
        // à jour : pas refait
        let again = App::pdf_a_jour(Some(&w.to_string_lossy()), Some(&pdf.to_string_lossy())).unwrap().unwrap();
        assert_eq!(std::fs::metadata(&again).unwrap().modified().unwrap(), t1);
        // « modification dans Word » : le .docx devient plus récent
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::copy(&src, &w).unwrap();
        let refait = App::pdf_a_jour(Some(&w.to_string_lossy()), Some(&pdf.to_string_lossy())).unwrap().unwrap();
        assert!(std::fs::metadata(&refait).unwrap().modified().unwrap() > t1);
    }
}

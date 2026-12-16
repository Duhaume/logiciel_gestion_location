//! Serveur web : état partagé, sessions, mise en page commune et routes.

mod clients;
mod connexion;
mod annees;
mod calendrier;
mod certificat;
mod champs;
mod contrats;
mod convention;
mod devis;
mod facture_md;
mod factures;
mod lots;
mod mailing;
mod mails;
pub(crate) mod mise_en_page;
mod reglages;
mod tableau;

use crate::comptes::{Role, Utilisateur};
use crate::db::Db;
use crate::metier;
use axum::extract::{FromRequestParts, State};
use axum::http::{header, request::Parts, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::Router;
use maud::{html, Markup, DOCTYPE};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const HTMX: &str = include_str!("../../assets/htmx.min.js");
const STYLE: &str = include_str!("style.css");
pub const COOKIE: &str = "gestion_session";
const FAVICON: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect width="32" height="32" rx="7" fill="#8c1f29"/><rect x="11" y="11" width="10" height="10" rx="1" fill="#fff"/></svg>"##;

pub struct Session {
    pub user: Utilisateur,
    pub derniere: Instant,
    pub flash: Option<(String, bool)>,
}

pub struct Etat {
    db: Mutex<Db>,
    sessions: Mutex<HashMap<String, Session>>,
    /// Création en lot en cours ou terminée (une à la fois).
    pub lot: Mutex<Option<lots::Lot>>,
    /// Envoi groupé de mails en cours ou terminé.
    pub mailing: Mutex<Option<lots::Lot>>,
}

pub type App = Arc<Etat>;

impl Etat {
    pub fn new(db: Db) -> App {
        Arc::new(Etat { db: Mutex::new(db), sessions: Mutex::new(HashMap::new()), lot: Mutex::new(None), mailing: Mutex::new(None) })
    }

    /// Exécute `f` sur la base avec les droits de `role` (`None` = aucun contrôle, réservé au serveur).
    pub fn db<R>(&self, role: Option<Role>, f: impl FnOnce(&mut Db) -> R) -> R {
        let mut db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        db.role = role;
        let r = f(&mut db);
        db.role = Some(Role::Lecture);
        r
    }

    pub fn ouvre_session(&self, user: Utilisateur) -> String {
        use argon2::password_hash::rand_core::{OsRng, RngCore};
        let mut b = [0u8; 32];
        OsRng.fill_bytes(&mut b);
        let token: String = b.iter().map(|x| format!("{x:02x}")).collect();
        let mut s = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        // ménage : sessions inactives depuis plus d'une journée
        s.retain(|_, v| v.derniere.elapsed() < Duration::from_secs(86_400));
        let nom = if user.nom.is_empty() { user.login.clone() } else { user.nom.clone() };
        s.insert(token.clone(), Session { user, derniere: Instant::now(), flash: Some((format!("Bienvenue {nom}."), false)) });
        token
    }

    pub fn ferme_session(&self, token: &str) {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).remove(token);
    }

    /// Ferme toutes les sessions d'un compte (sauf éventuellement celle en cours).
    pub fn ferme_sessions_de(&self, id: i64, sauf: Option<&str>) {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).retain(|t, s| s.user.id != id || Some(t.as_str()) == sauf);
    }

    pub fn flash(&self, token: &str, msg: impl Into<String>, erreur: bool) {
        if let Some(s) = self.sessions.lock().unwrap_or_else(|e| e.into_inner()).get_mut(token) {
            s.flash = Some((msg.into(), erreur));
        }
    }

    fn prend_flash(&self, token: &str) -> Option<(String, bool)> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).get_mut(token).and_then(|s| s.flash.take())
    }
}

pub fn routes(etat: App) -> Router {
    Router::new()
        .route("/", get(tableau::ecran))
        .route("/htmx.min.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript"), (header::CACHE_CONTROL, "max-age=86400")], HTMX) }))
        .route("/style.css", get(|| async { ([(header::CONTENT_TYPE, "text/css"), (header::CACHE_CONTROL, "no-cache")], STYLE) }))
        .route("/logo", get(logo))
        .route("/favicon.svg", get(|| async { ([(header::CONTENT_TYPE, "image/svg+xml"), (header::CACHE_CONTROL, "max-age=86400")], FAVICON) }))
        .route("/favicon.ico", get(|| async { Redirect::permanent("/favicon.svg") }))
        .route("/connexion", get(connexion::ecran_connexion).post(connexion::valide))
        .route("/deconnexion", post(connexion::deconnexion))
        .route("/mon-compte", get(connexion::mon_compte).post(connexion::change_mdp))
        .route("/clients", get(clients::liste))
        .route("/clients/nouveau", get(clients::nouveau))
        .route("/clients/{id}", get(clients::fiche).post(clients::enregistre))
        .route("/clients/{id}/supprimer", post(clients::supprime))
        .route("/devis", get(devis::liste))
        .route("/devis/annee", post(devis::ajoute_annee))
        .route("/devis/nouveau", get(devis::nouveau))
        .route("/devis/edition", post(devis::edition))
        .route("/devis/{id}", get(devis::fiche))
        .route("/champs", get(champs::ecran))
        .route("/devis/{id}/certificat", get(certificat::ecran).post(certificat::cree))
        .route("/devis/{id}/certificat/apercu", post(certificat::apercu))
        .route("/devis/{id}/certificat/modele", post(certificat::enregistre_modele))
        .route("/devis/{id}/annuler-location", post(certificat::annule_location))
        .route("/calendrier", get(calendrier::ecran))
        .route("/calendrier/lien", post(calendrier::nouveau_lien))
        .route("/calendrier/jours", post(calendrier::ajoute_jour))
        .route("/calendrier/jours/{id}/supprimer", post(calendrier::supprime_jour))
        .route("/calendrier.ics", get(calendrier::ics))
        .route("/devis/{id}/pdf", get(devis::pdf))
        .route("/devis/{id}/statut", post(devis::statut))
        .route("/devis/{id}/supprimer", get(devis::confirme_suppression).post(devis::supprime))
        .route("/devis/{id}/facture", post(factures::cree))
        .route("/factures", get(factures::liste))
        .route("/factures/{id}/pdf", get(factures::pdf))
        .route("/factures/{id}/word", get(factures::word).post(factures::remplace_word))
        .route("/factures/{id}/statut", post(factures::statut))
        .route("/factures/{id}/titre", post(factures::reference_tit))
        .route("/factures/modele", get(facture_md::ecran).post(facture_md::enregistre))
        .route("/factures/modele/apercu", post(facture_md::apercu))
        .route("/factures/modele/import", post(facture_md::importe))
        .route("/factures/modele/defaut", post(facture_md::defaut))
        .route("/documents/{id}", get(factures::document))
        .route("/modeles/{cle}", post(contrats::envoie_modele))
        .route("/double", get(double_ecran))
        .route("/sauvegarde-rapide", post(sauvegarde_rapide))
        .route("/contrats", get(contrats::ecran))
        .route("/contrats/modele", get(convention::ecran).post(convention::enregistre))
        .route("/contrats/modele/apercu", post(convention::apercu))
        .route("/contrats/modele/import", post(convention::importe))
        .route("/contrats/modele/defaut", post(convention::defaut))
        .route("/contrats/generer", post(contrats::genere))
        .route("/contrats/{id}/pdf", get(contrats::pdf))
        .route("/contrats/{id}/word", get(contrats::word).post(contrats::remplace_word))
        .route("/contrats/{id}/statut", post(contrats::statut))
        .route("/contrats/{id}/signe", get(contrats::signe).post(contrats::depose_signe))
        .route("/contrats/{id}/supprimer", post(contrats::supprime))
        .route("/annees/ajouter", post(annees::ajoute))
        .route("/recettes", get(annees::recettes))
        .route("/recettes/csv", get(annees::recettes_csv))
        .route("/charges", get(annees::charges).post(annees::ajoute_charge))
        .route("/charges/label", post(annees::ajoute_label))
        .route("/charges/{id}/supprimer", post(annees::supprime_charge))
        .route("/bilan", get(annees::bilan))
        .route("/previsions", post(annees::ajoute_prevision))
        .route("/previsions/{id}/supprimer", post(annees::supprime_prevision))
        .route("/lots", get(lots::ecran).post(lots::lance))
        .route("/lots/etat", get(lots::etat))
        .route("/lots/arreter", post(lots::arrete))
        .route("/tarifs", get(reglages::tarifs).post(reglages::enregistre_tarif))
        .route("/tarifs/regles", post(reglages::enregistre_regles))
        .route("/tarifs/futurs/date", post(reglages::date_tarifs_futurs))
        .route("/tarifs/futurs/copier", post(reglages::copie_tarifs_futurs))
        .route("/tarifs/futurs/basculer", post(reglages::bascule_tarifs_futurs))
        .route("/tarifs/futurs/vider", post(reglages::vide_tarifs_futurs))
        .route("/tarifs/{cat}/{code}/supprimer", post(reglages::supprime_tarif))
        .route("/motifs", post(reglages::enregistre_motif))
        .route("/parametres", get(reglages::parametres))
        .route("/parametres/textes", post(reglages::enregistre_textes))
        .route("/parametres/logo/{cle}", post(reglages::envoie_logo))
        .route("/parametres/logo/{cle}/retirer", post(reglages::retire_logo))
        .route("/parametres/sauvegarde", get(reglages::sauvegarde))
        .route("/parametres/sauvegardes", post(reglages::sauvegarde_serveur))
        .route("/parametres/sauvegardes/fichier", get(reglages::telecharge_sauvegarde))
        .route("/parametres/sauvegardes/restaurer", post(reglages::restaure_serveur))
        .route("/parametres/restaurer", post(reglages::restaure_envoi))
        .route("/parametres/cloture", post(reglages::cloture))
        .route("/parametres/formats", post(reglages::enregistre_formats))
        .route("/parametres/signature-hauteur", post(reglages::signature_hauteur))
        .route("/parametres/ressources", post(reglages::enregistre_ressource))
        .route("/parametres/ressources/{id}", get(reglages::voir_ressource))
        .route("/parametres/ressources/{id}/supprimer", post(reglages::supprime_ressource))
        .route("/parametres/import", post(reglages::importe))
        .route("/parametres/historique", post(reglages::historique))
        .route("/devis/{id}/mail", get(mails::redige).post(mails::envoie))
        .route("/mails", get(mailing::ecran))
        .route("/mailing", get(|| async { Redirect::permanent("/mails") }))
        .route("/mails/devis", get(mailing::vers_devis))
        .route("/mails/modeles", post(mailing::enregistre_modele))
        .route("/mails/modeles/{id}/supprimer", post(mailing::supprime_modele))
        .route("/mails/groupe", get(mailing::groupe).post(mailing::envoie_groupe))
        .route("/mails/groupe/etat", get(mailing::etat))
        .route("/mails/groupe/arreter", post(mailing::arrete))
        .route("/parametres/mail", post(mails::enregistre_reglages))
        .route("/parametres/mail/essai", post(mails::essai))
        .route("/mise-en-page", get(mise_en_page::ecran).post(mise_en_page::enregistre))
        .route("/mise-en-page/defaut", post(mise_en_page::defaut))
        .route("/mise-en-page/apercu", get(mise_en_page::apercu))
        .route("/comptes", get(reglages::comptes).post(reglages::cree_compte))
        .route("/comptes/verrou", post(reglages::verrou))
        .route("/comptes/{id}", post(reglages::modifie_compte))
        .route("/comptes/{id}/mot-de-passe", post(reglages::nouveau_mdp))
        .route("/comptes/{id}/supprimer", post(reglages::supprime_compte))
        .route("/annuler", get(annule_info).post(annule))
        .layer(axum::middleware::from_fn_with_state(etat.clone(), instantane_avant))
        .layer(axum::middleware::from_fn(securite))
        .layer(axum::extract::DefaultBodyLimit::max(30 * 1024 * 1024))
        .with_state(etat)
}

// ------------------------------------------------------------------ sécurité HTTP

/// Politique de contenu des pages : tout vient de l'application elle-même. Les scripts et styles
/// écrits dans les pages (`<script>`, `onclick`, `style=`) restent permis.
const CSP: &str = "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; frame-ancestors 'self'; base-uri 'self'; form-action 'self'";

/// Une requête qui modifie quelque chose (POST…) doit venir d'une page de l'application elle-même :
/// protège contre une page d'un autre site ou d'un autre service de la même machine / du même domaine.
pub fn origine_ok(h: &HeaderMap) -> bool {
    let texte = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).map(str::trim);
    // navigateurs récents : le navigateur dit lui-même d'où vient la requête
    if let Some(site) = texte("sec-fetch-site") {
        return site == "same-origin" || site == "none";
    }
    // sinon : l'origine annoncée doit être l'adresse de l'application (derrière un reverse proxy : X-Forwarded-Host)
    match texte("origin") {
        Some(o) => {
            let hote = o.split_once("://").map(|(_, r)| r).unwrap_or("");
            !hote.is_empty() && [texte("host"), texte("x-forwarded-host")].into_iter().flatten().any(|h| h.eq_ignore_ascii_case(hote))
        }
        // pas d'information (outil en ligne de commande, très vieux navigateur) : pas un navigateur piégé
        None => true,
    }
}

async fn securite(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    use axum::http::Method;
    if ![Method::GET, Method::HEAD, Method::OPTIONS].contains(req.method()) && !origine_ok(req.headers()) {
        return (StatusCode::FORBIDDEN, "Requête refusée : elle ne vient pas d'une page de l'application.").into_response();
    }
    let mut r = next.run(req).await;
    let h = r.headers_mut();
    for (k, v) in [
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "SAMEORIGIN"),
        ("referrer-policy", "same-origin"),
        ("content-security-policy", CSP),
    ] {
        if !h.contains_key(k) {
            h.insert(k, HeaderValue::from_static(v));
        }
    }
    r
}

/// Adresse publique de l'application, pour les liens donnés à l'extérieur (flux .ics, lien d'abonnement) :
/// variable GESTION_LOCATION_URL (ex. https://compta.exemple.at), sinon l'adresse utilisée par le navigateur,
/// vérifiée (nom d'hôte et port seulement : pas de texte arbitraire injecté dans les liens).
pub fn adresse_publique(h: &HeaderMap) -> String {
    if let Ok(u) = std::env::var("GESTION_LOCATION_URL") {
        let u = u.trim().trim_end_matches('/');
        if u.starts_with("http://") || u.starts_with("https://") {
            return u.to_string();
        }
    }
    let hote = h.get(header::HOST).and_then(|v| v.to_str().ok()).map(str::trim).unwrap_or("");
    let valide = !hote.is_empty() && hote.len() <= 255 && hote.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c));
    let hote = if valide { hote } else { "localhost:9080" };
    format!("{}://{hote}", if derriere_https(h) { "https" } else { "http" })
}

/// Connexion arrivée en HTTPS par un reverse proxy (Caddy, Nginx Proxy Manager…) : cookie `Secure`.
pub fn derriere_https(h: &HeaderMap) -> bool {
    h.get("x-forwarded-proto").and_then(|v| v.to_str().ok()).is_some_and(|v| v.trim().eq_ignore_ascii_case("https"))
}

// ------------------------------------------------------------------ session

pub fn cookie(headers: &HeaderMap) -> Option<String> {
    headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|c| {
        let (k, v) = c.trim().split_once('=')?;
        (k == COOKIE).then(|| v.to_string())
    })
}

/// Personne connectée (extracteur) : sinon, retour à l'écran de connexion.
pub struct Connecte {
    pub token: String,
    pub user: Utilisateur,
}

impl Connecte {
    pub fn role(&self) -> Role {
        self.user.role
    }
    pub fn peut_ecrire(&self) -> bool {
        self.user.role != Role::Lecture
    }
    /// Envoi de fichiers Word (.docx/.doc) : réservé aux administrateurs (fichiers zip analysés par
    /// l'application et par LibreOffice : un fichier piégé pourrait saturer la mémoire du serveur).
    pub fn peut_envoyer_word(&self) -> bool {
        self.user.role == Role::Admin
    }
}

/// Redirection compatible htmx (une requête htmx suit l'en-tête HX-Redirect au lieu d'un 303).
pub fn redirige(headers: &HeaderMap, vers: &str) -> Response {
    if headers.contains_key("hx-request") {
        let mut r = StatusCode::OK.into_response();
        r.headers_mut().insert("hx-redirect", HeaderValue::from_str(vers).unwrap_or(HeaderValue::from_static("/")));
        r
    } else {
        Redirect::to(vers).into_response()
    }
}

impl FromRequestParts<App> for Connecte {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, etat: &App) -> Result<Self, Self::Rejection> {
        let refuse = |msg: &str| redirige(&parts.headers, &format!("/connexion{msg}"));
        let Some(token) = cookie(&parts.headers) else { return Err(refuse("")) };
        let minutes = etat.db(None, |db| metier::verrou_minutes(&metier::charge_params(db)));
        let user = {
            let mut s = etat.sessions.lock().unwrap_or_else(|e| e.into_inner());
            let Some(sess) = s.get_mut(&token) else { return Err(refuse("")) };
            if minutes > 0 && sess.derniere.elapsed() > Duration::from_secs(minutes * 60) {
                s.remove(&token);
                return Err(refuse("?verrou=1"));
            }
            sess.derniere = Instant::now();
            sess.user.clone()
        };
        // le compte peut avoir été désactivé ou changé de rôle depuis la connexion
        let actuel: Option<(String, i64)> = etat.db(None, |db| {
            db.conn.query_row("SELECT role, actif FROM utilisateurs WHERE id=?1", [user.id], |r| Ok((r.get(0)?, r.get(1)?))).ok()
        });
        match actuel {
            Some((role, 1)) => {
                let mut user = user;
                user.role = Role::depuis(&role);
                // pages interdites à ce rôle, même par un lien direct (ex. PDF d'un contrat)
                if let Some(p) = metier::page_du_chemin(parts.uri.path()) {
                    if !metier::page_permise(user.role, p) {
                        etat.flash(&token, "Votre compte n'a pas accès à cette page.", true);
                        return Err(redirige(&parts.headers, "/"));
                    }
                }
                Ok(Connecte { token, user })
            }
            _ => {
                etat.ferme_session(&token);
                Err(refuse("?desactive=1"))
            }
        }
    }
}

// ------------------------------------------------------------------ mise en page

const PAGES: [(&str, &str, &str, bool); 16] = [
    ("tableau", "Tableau de bord", "/", true),
    ("clients", "Dossier clients", "/clients", true),
    ("devis", "Devis", "/devis", true),
    ("calendrier", "Calendrier", "/calendrier", true),
    ("factures", "Factures", "/factures", true),
    ("contrats", "Contrats", "/contrats", true),
    ("mails", "Mails", "/mails", true),
    ("lots", "Créer en lot", "/lots", true),
    ("recettes", "Recettes par année", "/recettes", true),
    ("charges", "Charges", "/charges", true),
    ("bilan", "Bilan & prévisionnel", "/bilan", true),
    ("tarifs", "Tarifs & motifs", "/tarifs", true),
    ("champs", "Champs et variables", "/champs", true),
    ("mise-en-page", "Mise en page", "/mise-en-page", true),
    ("comptes", "Comptes utilisateurs", "/comptes", true),
    ("parametres", "Paramètres", "/parametres", true),
];

fn tete(titre: &str) -> Markup {
    html! {
        (DOCTYPE)
        html lang="fr";
        meta charset="utf-8";
        meta name="viewport" content="width=device-width, initial-scale=1";
        title { (titre) " — Gestion des locations" }
        link rel="icon" href="/favicon.svg" type="image/svg+xml";
        link rel="stylesheet" href="/style.css";
        // affichée dans un cadre du double écran : sans barre latérale
        script { (maud::PreEscaped("try{if(window.self!==window.top&&window.top.location.pathname==='/double')document.documentElement.classList.add('cadre')}catch(e){}")) }
        script src="/htmx.min.js" {}
        script { (maud::PreEscaped(r#"
document.addEventListener('submit', async function (e) {
  const f = e.target;
  if (!f.classList || !f.classList.contains('annuler-action') || f.dataset.ok) return;
  e.preventDefault();
  let t = '';
  try { t = (await (await fetch('/annuler', { credentials: 'same-origin' })).text()).trim(); } catch (_) {}
  if (!t) { alert('Rien à annuler.'); return; }
  if (!confirm('Défaire la dernière modification ?\n\n' + t + '\n\nLes modifications faites depuis (par tout le monde) sont aussi défaites.')) return;
  const u = new URL(location.href); u.searchParams.delete('dl'); u.searchParams.delete('telecharger');
  f.retour.value = u.pathname + u.search;
  f.dataset.ok = '1'; f.submit();
});
"#)) }
    }
}

/// Page complète : barre latérale, message éventuel, contenu.
pub fn page(etat: &App, c: &Connecte, actif: &str, titre: &str, contenu: Markup) -> Markup {
    let (etab, logo) = etat.db(None, |db| {
        let p = metier::charge_params(db);
        (metier::etablissement(&p), metier::logo_chemin(&p, "logo").is_some())
    });
    let flash = etat.prend_flash(&c.token);
    let nom = if c.user.nom.is_empty() { c.user.login.clone() } else { c.user.nom.clone() };
    html! {
        (tete(titre))
        body {
            nav.lateral {
                @if logo {
                    a.marque.logo-seul href="/" title=(etab) { img src="/logo" alt=(etab); }
                } @else {
                    a.marque href="/" {
                        span.pastille {}
                        span { strong { (etab) } br; small { "Locations · devis · factures" } }
                    }
                }
                ul {
                    @for (cle, libelle, lien, fait) in PAGES {
                        @if metier::page_permise(c.role(), cle) {
                            li {
                                @if fait {
                                    a href=(lien) class=[(cle == actif).then_some("actif")] { (libelle) }
                                } @else {
                                    span.bientot title="Pas encore disponible dans la version web" { (libelle) }
                                }
                            }
                        }
                    }
                }
                a.double-ecran href="/double" title="Deux pages côte à côte (ex. calendrier et devis)" { "⧉ Double écran" }
                div.barre-sauvegarde { (bouton_annuler(c)) (bouton_sauvegarde(c)) }
                div.compte {
                    a href="/mon-compte" class=[(actif == "mon-compte").then_some("actif")] { (nom) } " · " (c.role().libelle())
                    form method="post" action="/deconnexion" { button.lien type="submit" { "Se déconnecter" } }
                }
            }
            (visionneuse())
            main {
                @if let Some((m, err)) = flash {
                    div class={ "flash " @if err { "erreur" } @else { "ok" } } { (m) }
                }
                (contenu)
            }
        }
    }
}

#[derive(serde::Deserialize, Default)]
pub struct FormDouble {
    #[serde(default)]
    gauche: String,
    #[serde(default)]
    droite: String,
}

// ------------------------------------------------------------------ ↶ Annuler (dernière action)

/// Actions sans copie pour l'annulation : connexion, aperçus, sauvegardes, comptes, essais…
fn sans_annulation(chemin: &str, htmx: bool) -> bool {
    const EXCLUS: [&str; 10] = ["/connexion", "/deconnexion", "/sauvegarde-rapide", "/annuler", "/mon-compte", "/comptes", "/parametres/sauvegardes", "/parametres/restaurer", "/parametres/mail/essai", "/parametres/import"];
    EXCLUS.iter().any(|e| chemin == *e || chemin.starts_with(&format!("{e}/")))
        || chemin.ends_with("/apercu")
        || chemin.ends_with("/arreter")
        // recalcul en direct du devis (htmx) ; l'enregistrement, lui, est un envoi normal
        || (chemin == "/devis/edition" && htmx)
}

/// Libellé lisible de l'action, pour « ↶ Annuler : … ».
fn libelle_action(db: &Db, chemin: &str) -> String {
    let s: Vec<&str> = chemin.trim_matches('/').split('/').collect();
    let objet = match s.first().copied().unwrap_or("") {
        "devis" => "devis",
        "factures" => "facture",
        "contrats" => "contrat",
        "clients" => "client",
        "charges" => "charge",
        "calendrier" => "calendrier",
        "tarifs" | "motifs" => "tarifs",
        "parametres" => "paramètres",
        "mails" => "mails",
        "lots" => "création en lot",
        "previsions" => "prévision",
        "annees" => "année",
        "mise-en-page" => "mise en page",
        "modeles" => "modèle",
        autre => autre,
    };
    let id: Option<i64> = s.get(1).and_then(|x| x.parse().ok());
    let q = |sql: &str| id.and_then(|i| db.conn.query_row(sql, [i], |r| r.get::<_, String>(0)).ok());
    let reference = match s.first().copied() {
        Some("devis") => q("SELECT numero FROM devis WHERE id=?1"),
        Some("factures") => q("SELECT numero FROM factures WHERE id=?1"),
        Some("contrats") => q("SELECT d.numero FROM contrats c JOIN devis d ON d.id=c.devis_id WHERE c.id=?1"),
        Some("clients") => q("SELECT nom FROM clients WHERE id=?1"),
        _ => None,
    };
    let verbe = match s.last().copied().unwrap_or("") {
        "supprimer" | "retirer" => format!("Suppression ({objet})"),
        "statut" => format!("Statut du {objet}").replace("du facture", "de la facture"),
        "facture" => "Création d'une facture".into(),
        "generer" => "Création d'un contrat".into(),
        "signe" => "Dépôt du contrat signé".into(),
        "annuler-location" => "Annulation / report de la location".into(),
        "certificat" => "Certificat administratif".into(),
        "titre" => "Référence TIT".into(),
        "word" => format!("Remplacement du Word ({objet})"),
        "mail" => "Envoi d'un mail (le mail lui-même reste parti)".into(),
        "edition" => "Enregistrement d'un devis".into(),
        _ => format!("Modification ({objet})"),
    };
    match reference {
        Some(r) => format!("{verbe} — {r}"),
        None => verbe,
    }
}

/// Avant chaque modification (POST), copie de la base ; la copie est jetée si rien n'a changé.
async fn instantane_avant(State(etat): State<App>, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let chemin = req.uri().path().to_string();
    if req.method() != axum::http::Method::POST || sans_annulation(&chemin, req.headers().contains_key("hx-request")) {
        return next.run(req).await;
    }
    let qui = cookie(req.headers()).and_then(|t| {
        let s = etat.sessions.lock().unwrap_or_else(|e| e.into_inner());
        s.get(&t).filter(|x| x.user.role != Role::Lecture).map(|x| if x.user.nom.is_empty() { x.user.login.clone() } else { x.user.nom.clone() })
    });
    let Some(qui) = qui else { return next.run(req).await };
    let total = |db: &mut Db| db.conn.query_row("SELECT total_changes()", [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    let (copie, avant) = etat.db(None, |db| {
        // base en mémoire (essais) : rien à remettre en place
        if db.conn.path().map_or(true, |p| p.is_empty()) {
            return (None, 0);
        }
        let action = libelle_action(db, &chemin);
        (crate::sauvegardes::instantane(db, &qui, &action).ok(), total(db))
    });
    let rep = next.run(req).await;
    if let Some(p) = copie {
        // création en lot : les écritures arrivent après la réponse
        let change = chemin.starts_with("/lots") || etat.db(None, |db| total(db)) != avant;
        if change {
            crate::sauvegardes::menage_etapes();
        } else {
            crate::sauvegardes::oublie(&p);
        }
    }
    rep
}

/// Dernière action annulable (texte pour la confirmation), vide s'il n'y en a pas.
pub async fn annule_info(c: Connecte) -> Response {
    if !c.peut_ecrire() {
        return String::new().into_response();
    }
    match crate::sauvegardes::etapes().into_iter().next() {
        Some(e) => format!("{} (à {}, par {})", e.action, e.quand.format("%H:%M"), e.qui).into_response(),
        None => String::new().into_response(),
    }
}

#[derive(serde::Deserialize, Default)]
pub struct FormAnnule {
    #[serde(default)]
    retour: String,
}

pub async fn annule(State(etat): State<App>, c: Connecte, axum::Form(f): axum::Form<FormAnnule>) -> Response {
    let r = if !c.peut_ecrire() {
        Err("Votre compte est en consultation seule.".to_string())
    } else {
        let base = metier::db_path();
        etat.db(None, |db| crate::sauvegardes::annule_derniere(db, &base))
            .map(|e| format!("Annulé : {} (à {}, par {}). Les fichiers déjà créés (PDF, Word) restent dans les dossiers.", e.action, e.quand.format("%H:%M"), e.qui))
    };
    match r {
        Ok(m) => etat.flash(&c.token, m, false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to(chemin_interne(&f.retour).as_deref().or((f.retour.starts_with("/double")).then_some(f.retour.as_str())).unwrap_or("/")).into_response()
}

/// Bouton « ↶ Annuler » : demande ce qui sera défait, confirme, puis envoie.
fn bouton_annuler(c: &Connecte) -> Markup {
    html! {
        @if c.peut_ecrire() {
            form.annuler-action method="post" action="/annuler" {
                input type="hidden" name="retour";
                button.petit type="submit" title="Défaire la dernière modification" { "↶ Annuler" }
            }
        }
    }
}

/// Bouton « 💾 Sauvegarder » (administrateurs) : requête htmx, le résultat s'affiche à côté du bouton.
fn bouton_sauvegarde(c: &Connecte) -> Markup {
    html! {
        @if c.role() == Role::Admin {
            span.sauvegarde-rapide {
                button.petit type="button" hx-post="/sauvegarde-rapide" hx-target="next .etat-sauvegarde" hx-swap="innerHTML"
                    title="Copie de la base sur le serveur ; la sauvegarde rapide précédente est effacée" { "💾 Sauvegarder" }
                " " small.etat-sauvegarde {}
            }
        }
    }
}

pub async fn sauvegarde_rapide(State(etat): State<App>, c: Connecte) -> Response {
    if c.role() != Role::Admin {
        return html! { span.erreur { "Réservé aux administrateurs." } }.into_response();
    }
    match etat.db(Some(c.role()), |db| crate::sauvegardes::rapide(db)) {
        Ok(_) => html! { span.vert title="Dans Paramètres › sauvegardes" { "✔ Sauvegardé à " (chrono::Local::now().format("%H:%M")) } }.into_response(),
        Err(e) => html! { span.erreur { "Échec : " (e) } }.into_response(),
    }
}

/// Chemin interne sûr à ouvrir dans un cadre (pas d'adresse externe).
fn chemin_interne(p: &str) -> Option<String> {
    (p.starts_with('/') && !p.starts_with("//") && !p.contains('\\') && !p.starts_with("/double")).then(|| p.to_string())
}

/// Double écran : deux pages de l'application côte à côte, séparation réglable.
pub async fn double_ecran(State(etat): State<App>, c: Connecte, axum::extract::Query(f): axum::extract::Query<FormDouble>) -> Response {
    let etab = etat.db(None, |db| metier::etablissement(&metier::charge_params(db)));
    let pages: Vec<(&str, &str)> = PAGES.iter().filter(|(cle, _, _, fait)| *fait && metier::page_permise(c.role(), cle)).map(|(_, l, h, _)| (*l, *h)).collect();
    let g = chemin_interne(&f.gauche);
    let d = chemin_interne(&f.droite);
    let choix = |id: &str| {
        html! {
            select.choix-cadre data-cadre=(id) title="Page affichée de ce côté" {
                @for (l, h) in &pages { option value=(h) { (l) } }
                option.autre value="" hidden { "Autre page" }
            }
        }
    };
    html! {
        (tete(&format!("Double écran — {etab}")))
        body.double {
            div.barre-double {
                a.bouton.petit href="/" title="Revenir à l'affichage normal" { "← Simple écran" }
                span.cote { button.petit.retour data-cadre="g" type="button" title="Page précédente à gauche" disabled { "←" } " Gauche " (choix("g")) }
                button.petit #inverse type="button" title="Échanger les deux côtés" { "⇄" }
                span.cote { button.petit.retour data-cadre="d" type="button" title="Page précédente à droite" disabled { "←" } " Droite " (choix("d")) }
                span.espace {}
                (bouton_annuler(&c))
                (bouton_sauvegarde(&c))
                button.petit #moitie type="button" title="Remettre la séparation au milieu" { "50 / 50" }
            }
            div.cadres #cadres {
                iframe #cadre-g name="gauche" title="Page de gauche" data-initial=[g] {}
                div.separation #separation title="Glisser pour élargir un côté" {}
                iframe #cadre-d name="droite" title="Page de droite" data-initial=[d] {}
            }
            (visionneuse())
            script { (maud::PreEscaped(r#"
(function () {
  const C = { g: document.getElementById('cadre-g'), d: document.getElementById('cadre-d') };
  const defaut = { g: '/calendrier', d: '/devis' };
  const lit = k => { try { return localStorage.getItem('double-' + k); } catch (_) { return null; } };
  const ecrit = (k, v) => { try { localStorage.setItem('double-' + k, v); } catch (_) {} };
  const sel = k => document.querySelector('select[data-cadre="' + k + '"]');
  function accorde(k, chemin) {
    const s = sel(k); let meilleur = '';
    for (const o of s.options) {
      if (!o.value) continue;
      const v = o.value;
      const ok = v === '/' ? chemin === '/' : (chemin === v || chemin.startsWith(v + '/') || chemin.startsWith(v + '?'));
      if (ok && v.length > meilleur.length) meilleur = v;
    }
    s.value = meilleur;
  }
  // historique propre à chaque côté (celui du navigateur mélange les deux cadres)
  const H = { g: [], d: [] }, arriere = { g: false, d: false };
  const btn = k => document.querySelector('button.retour[data-cadre="' + k + '"]');
  function ouvre(k, url) { C[k].src = url; }
  function retour(k) {
    if (H[k].length < 2) return;
    H[k].pop(); arriere[k] = true; ouvre(k, H[k][H[k].length - 1]);
  }
  for (const k of ['g', 'd']) {
    ouvre(k, C[k].dataset.initial || lit(k) || defaut[k]);
    C[k].addEventListener('load', function () {
      try {
        const l = C[k].contentWindow.location;
        if (l.pathname === '/connexion' || l.pathname.startsWith('/double')) { window.top.location = l.pathname === '/connexion' ? '/connexion' : '/'; return; }
        const u = l.pathname + l.search;
        if (!arriere[k] && H[k][H[k].length - 1] !== u) { H[k].push(u); if (H[k].length > 50) H[k].shift(); }
        arriere[k] = false; btn(k).disabled = H[k].length < 2;
        ecrit(k, u); accorde(k, l.pathname);
        const p = new URLSearchParams(location.search); p.set(k === 'g' ? 'gauche' : 'droite', u);
        history.replaceState(null, '', '/double?' + p.toString());
      } catch (_) {}
    });
    sel(k).addEventListener('change', e => { if (e.target.value) ouvre(k, e.target.value); });
    btn(k).addEventListener('click', () => retour(k));
  }
  document.getElementById('inverse').onclick = function () {
    let a, b;
    try { a = C.g.contentWindow.location.href; b = C.d.contentWindow.location.href; } catch (_) { a = C.g.src; b = C.d.src; }
    const h = H.g; H.g = H.d; H.d = h;
    const u = x => { try { const l = new URL(x, location.href); return l.pathname + l.search; } catch (_) { return x; } };
    H.g.pop(); H.d.pop(); // l'adresse actuelle est remise par le chargement
    ouvre('g', u(b)); ouvre('d', u(a));
  };
  // séparation réglable
  const zone = document.getElementById('cadres'), sep = document.getElementById('separation');
  const place = pc => { pc = Math.min(85, Math.max(15, pc)); zone.style.gridTemplateColumns = pc + '% 6px 1fr'; ecrit('part', pc); };
  place(parseFloat(lit('part')) || 50);
  document.getElementById('moitie').onclick = () => place(50);
  sep.addEventListener('pointerdown', function (e) {
    e.preventDefault(); zone.classList.add('glisse'); sep.setPointerCapture(e.pointerId);
    const bouge = ev => { const r = zone.getBoundingClientRect(); place((ev.clientX - r.left) / r.width * 100); };
    const fin = () => { zone.classList.remove('glisse'); sep.removeEventListener('pointermove', bouge); sep.removeEventListener('pointerup', fin); };
    sep.addEventListener('pointermove', bouge); sep.addEventListener('pointerup', fin);
  });
})();
"#)) }
        }
    }
    .into_response()
}

/// Visionneuse de PDF (une fenêtre par-dessus la page) : s'ouvre avec les boutons `data-pdf`.
fn visionneuse() -> Markup {
    html! {
        dialog #visionneuse {
            div.barre-visionneuse {
                strong #visionneuse-titre {}
                span.espace {}
                a #visionneuse-telecharger.bouton.petit href="#" { "Télécharger" }
                button #visionneuse-imprimer.petit type="button" { "Imprimer" }
                a #visionneuse-onglet.bouton.petit href="#" target="_blank" rel="noopener" { "Nouvel onglet" }
                button #visionneuse-fermer.petit.principal type="button" { "Fermer" }
            }
            iframe #visionneuse-cadre title="Document PDF" {}
        }
        script { (maud::PreEscaped(r#"
(function () {
  const d = document.getElementById('visionneuse'), f = document.getElementById('visionneuse-cadre');
  if (!d) return;
  function ouvre(url, titre) {
    const vue = url + (url.includes('?') ? '&' : '?') + 'voir=1';
    document.getElementById('visionneuse-titre').textContent = titre || 'Document';
    document.getElementById('visionneuse-telecharger').href = url;
    document.getElementById('visionneuse-onglet').href = vue;
    f.src = vue;
    d.showModal();
  }
  document.addEventListener('click', function (e) {
    const b = e.target.closest('[data-pdf]');
    if (b) { e.preventDefault(); ouvre(b.dataset.pdf, b.dataset.titre); }
  });
  document.getElementById('visionneuse-fermer').onclick = () => d.close();
  d.addEventListener('close', () => { f.src = 'about:blank'; });
  d.addEventListener('click', e => { if (e.target === d) d.close(); });
  document.getElementById('visionneuse-imprimer').onclick = function () {
    try { f.contentWindow.focus(); f.contentWindow.print(); }
    catch (_) { window.open(document.getElementById('visionneuse-onglet').href, '_blank'); }
  };
})();
"#)) }
    }
}

/// Page sans barre latérale (connexion).
pub fn page_seule(titre: &str, contenu: Markup) -> Markup {
    html! {
        (tete(titre))
        body.seul { main { (contenu) } }
    }
}

pub fn titre(t: &str, sous: &str) -> Markup {
    html! { header.titre { h1 { (t) } @if !sous.is_empty() { p { (sous) } } } }
}

/// Choix de l'année (liens) et bouton pour créer l'année suivante.
pub fn choix_annee(page: &str, annees: &[i32], annee: i32, ecrire: bool) -> Markup {
    html! {
        nav.onglets {
            span.gris { "Année :" }
            @for a in annees { a href={ (page) "?annee=" (a) } class=[(*a == annee).then_some("actif")] { (a) } }
            @if ecrire {
                form.en-ligne method="post" action="/annees/ajouter" {
                    input type="hidden" name="retour" value=(page);
                    button.lien type="submit" title="Créer l'année suivante (pour préparer l'avenir)" { "+" }
                }
            }
        }
    }
}

pub fn euros(x: f64) -> String {
    crate::pricing::euros(x)
}

/// Page d'erreur simple dans la mise en page.
pub fn erreur(etat: &App, c: &Connecte, actif: &str, msg: &str) -> Response {
    page(etat, c, actif, "Erreur", html! { div.flash.erreur { (msg) } p { a href="javascript:history.back()" { "← Retour" } } }).into_response()
}

pub fn non_trouve(etat: &App, c: &Connecte, actif: &str) -> Response {
    let mut r = erreur(etat, c, actif, "Introuvable : cet élément n'existe pas ou plus.");
    *r.status_mut() = StatusCode::NOT_FOUND;
    r
}

/// Bouton qui envoie une action (POST), avec confirmation facultative.
pub fn bouton_post(action: &str, texte: &str, classe: &str, confirmation: Option<&str>) -> Markup {
    let conf = confirmation.map(|q| format!("return confirm('{}')", q.replace('\\', "").replace('\'', "’")));
    html! {
        form.en-ligne method="post" action=(action) onsubmit=[conf] {
            button type="submit" class=(classe) { (texte) }
        }
    }
}

/// Lien de téléchargement automatique (`?dl=…`) : seulement vers nos propres fichiers.
pub fn telechargement(dl: Option<&str>) -> Markup {
    let ok = dl.filter(|u| {
        (u.starts_with("/factures/") || u.starts_with("/contrats/") || u.starts_with("/devis/"))
            && u.chars().all(|c| c.is_ascii_alphanumeric() || c == '/')
    });
    html! { @if let Some(u) = ok { iframe hidden src=(u) {} } }
}

/// Lit un envoi de fichier : champs texte et premier fichier (nom, octets).
pub async fn lit_envoi(mut m: axum::extract::Multipart) -> Result<(HashMap<String, String>, Option<(String, Vec<u8>)>), String> {
    let mut champs = HashMap::new();
    let mut fichier = None;
    while let Some(f) = m.next_field().await.map_err(|e| format!("Envoi interrompu : {e}"))? {
        let nom = f.name().unwrap_or("").to_string();
        match f.file_name().map(|s| s.to_string()) {
            Some(nf) if !nf.is_empty() => {
                let octets = f.bytes().await.map_err(|e| format!("Envoi interrompu : {e}"))?;
                if fichier.is_none() && !octets.is_empty() {
                    fichier = Some((nf, octets.to_vec()));
                }
            }
            _ => {
                champs.insert(nom, f.text().await.unwrap_or_default());
            }
        }
    }
    Ok((champs, fichier))
}

/// Fichier joint envoyé avec un formulaire.
pub struct Joint {
    pub nom: String,
    pub octets: Vec<u8>,
}

/// Formulaire (champs répétables comme `axum_extra::Form`) accompagné de fichiers joints.
/// Accepte un envoi multipart/form-data (avec fichiers) ou un formulaire ordinaire (sans fichiers).
pub struct FormJoints<T> {
    pub champs: T,
    pub fichiers: Vec<Joint>,
}

impl<T: serde::de::DeserializeOwned, S: Send + Sync> axum::extract::FromRequest<S> for FormJoints<T> {
    type Rejection = Response;

    async fn from_request(req: axum::extract::Request, etat: &S) -> Result<Self, Self::Rejection> {
        let refuse = |m: String| (StatusCode::BAD_REQUEST, m).into_response();
        let multipart = req.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(|v| v.starts_with("multipart/form-data")).unwrap_or(false);
        if !multipart {
            let axum_extra::extract::Form(champs) = axum_extra::extract::Form::<T>::from_request(req, etat).await.map_err(|e| e.into_response())?;
            return Ok(FormJoints { champs, fichiers: vec![] });
        }
        let mut m = axum::extract::Multipart::from_request(req, etat).await.map_err(|e| e.into_response())?;
        let mut paires: Vec<(String, String)> = vec![];
        let mut fichiers = vec![];
        while let Some(f) = m.next_field().await.map_err(|e| refuse(format!("Envoi interrompu : {e}")))? {
            let nom = f.name().unwrap_or("").to_string();
            match f.file_name().map(|s| s.to_string()) {
                Some(nf) => {
                    let octets = f.bytes().await.map_err(|e| refuse(format!("Envoi interrompu : {e}")))?;
                    if !nf.is_empty() && !octets.is_empty() {
                        // le navigateur peut envoyer un chemin : on ne garde que le nom
                        let nf = nf.rsplit(['/', '\\']).next().unwrap_or(&nf).to_string();
                        fichiers.push(Joint { nom: nf, octets: octets.to_vec() });
                    }
                }
                None => paires.push((nom, f.text().await.unwrap_or_default())),
            }
        }
        let corps = serde_html_form::to_string(&paires).map_err(|e| refuse(e.to_string()))?;
        let champs = serde_html_form::from_str::<T>(&corps).map_err(|e| refuse(format!("Formulaire invalide : {e}")))?;
        Ok(FormJoints { champs, fichiers })
    }
}

/// Téléchargement d'un fichier créé (PDF…).
pub fn fichier(chemin: &std::path::Path, type_mime: &'static str) -> Response {
    fichier_mode(chemin, type_mime, false)
}

/// Option `?voir=1` des PDF : affichés dans la visionneuse au lieu d'être téléchargés.
#[derive(serde::Deserialize, Default)]
pub struct Vue {
    voir: Option<String>,
}

impl Vue {
    pub fn en_ligne(&self) -> bool {
        self.voir.is_some()
    }
}

/// Bouton qui ouvre un PDF dans la visionneuse de l'application.
pub fn bouton_voir(url: &str, titre: &str, classe: &str) -> Markup {
    html! { button type="button" class=(classe) data-pdf=(url) data-titre=(titre) title="Voir le PDF" { "👁 Voir" } }
}

/// Fichier envoyé au navigateur : téléchargé, ou affiché (`en_ligne`, pour la visionneuse).
pub fn fichier_mode(chemin: &std::path::Path, type_mime: &'static str, en_ligne: bool) -> Response {
    let type_mime = match chemin.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("docx") => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Some("doc") => "application/msword",
        Some("pdf") => "application/pdf",
        _ => type_mime,
    };
    match std::fs::read(chemin) {
        Ok(octets) => {
            let nom = chemin.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "document".into());
            let ascii: String = nom.chars().map(|c| if c.is_ascii_alphanumeric() || " .-_".contains(c) { c } else { '_' }).collect();
            let encode: String = nom
                .bytes()
                .map(|b| if b.is_ascii_alphanumeric() || b".-_".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
                .collect();
            let dispo = format!("{}; filename=\"{ascii}\"; filename*=UTF-8''{encode}", if en_ligne { "inline" } else { "attachment" });
            // fichiers envoyés par les utilisateurs : aucun script ne s'y exécute (ex. SVG piégé).
            // Pas pour les PDF : la visionneuse PDF des navigateurs ne s'affiche plus en bac à sable.
            let csp = if type_mime == "application/pdf" { "frame-ancestors 'self'" } else { "sandbox; default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'" };
            (
                [
                    (header::CONTENT_TYPE, HeaderValue::from_static(type_mime)),
                    (header::CONTENT_DISPOSITION, HeaderValue::from_str(&dispo).unwrap_or(HeaderValue::from_static("attachment"))),
                    (header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(csp)),
                ],
                octets,
            )
                .into_response()
        }
        Err(e) => (StatusCode::NOT_FOUND, format!("Fichier introuvable : {e}")).into_response(),
    }
}

/// Logo de l'établissement (public : il apparaît aussi sur l'écran de connexion).
async fn logo(State(etat): State<App>) -> Response {
    let chemin = etat.db(None, |db| metier::logo_chemin(&metier::charge_params(db), "logo"));
    match chemin.and_then(|p| std::fs::read(&p).ok().map(|o| (p, o))) {
        Some((p, octets)) => {
            let mime = match p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
                Some("jpg") | Some("jpeg") => "image/jpeg",
                _ => "image/png",
            };
            ([(header::CONTENT_TYPE, mime)], octets).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}


/// Les tests qui changent des variables d'environnement passent l'un après l'autre.
#[cfg(test)]
pub static ENV_TESTS: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    fn app() -> (Router, App) {
        let mut db = Db::memory().unwrap();
        crate::demo::remplit(&mut db);
        db.role = Some(Role::Admin);
        db.cree_utilisateur("lecteur", "", "Lecture#2026", Role::Lecture).unwrap();
        db.role = Some(Role::Lecture);
        let etat = Etat::new(db);
        (routes(etat.clone()), etat)
    }

    async fn envoie(r: &Router, req: Request<Body>) -> (StatusCode, HeaderMap, String) {
        let rep = r.clone().oneshot(req).await.unwrap();
        let (st, h) = (rep.status(), rep.headers().clone());
        let corps = String::from_utf8_lossy(&rep.into_body().collect().await.unwrap().to_bytes()).to_string();
        (st, h, corps)
    }

    async fn connecte(r: &Router, login: &str, mdp: &str) -> String {
        let corps = format!("login={login}&mdp={}", mdp.replace('#', "%23"));
        let req = Request::post("/connexion").header("content-type", "application/x-www-form-urlencoded").body(Body::from(corps)).unwrap();
        let (st, h, _) = envoie(r, req).await;
        assert_eq!(st, StatusCode::SEE_OTHER, "connexion de {login}");
        h.get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string()
    }

    fn post(uri: &str, cookie: &str, corps: &str) -> Request<Body> {
        Request::post(uri).header("cookie", cookie).header("content-type", "application/x-www-form-urlencoded").body(Body::from(corps.to_string())).unwrap()
    }

    #[tokio::test]
    async fn rien_sans_connexion() {
        let (r, _) = app();
        for uri in ["/devis", "/clients", "/devis/1", "/devis/1/pdf", "/mon-compte"] {
            let (st, h, _) = envoie(&r, Request::get(uri).body(Body::empty()).unwrap()).await;
            assert_eq!(st, StatusCode::SEE_OTHER, "{uri}");
            assert_eq!(h.get(header::LOCATION).unwrap(), "/connexion", "{uri}");
        }
        // un faux jeton ne donne rien non plus
        let (st, _, _) = envoie(&r, Request::get("/devis").header("cookie", format!("{COOKIE}=abc")).body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::SEE_OTHER);
        // requête htmx : redirection par en-tête
        let (st, h, _) = envoie(&r, Request::get("/devis").header("hx-request", "true").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(h.get("hx-redirect").unwrap(), "/connexion");
    }

    #[tokio::test]
    async fn connexion_et_deconnexion() {
        let (r, _) = app();
        let c = connecte(&r, crate::demo::LOGIN, crate::demo::MDP).await;
        let (st, _, corps) = envoie(&r, Request::get("/devis").header("cookie", &c).body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        assert!(corps.contains("SMJB-1-") && corps.contains("Bienvenue"));
        let (st, _, _) = envoie(&r, post("/deconnexion", &c, "")).await;
        assert_eq!(st, StatusCode::SEE_OTHER);
        let (st, _, _) = envoie(&r, Request::get("/devis").header("cookie", &c).body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::SEE_OTHER, "le jeton ne sert plus après la déconnexion");
    }

    #[tokio::test]
    async fn compte_lecture_ne_modifie_rien() {
        let (r, etat) = app();
        let c = connecte(&r, "lecteur", "Lecture#2026").await;
        let (_, _, corps) = envoie(&r, Request::get("/clients/10").header("cookie", &c).body(Body::empty()).unwrap()).await;
        assert!(corps.contains("fieldset disabled") && !corps.contains(">Enregistrer<"));
        let (_, _, corps) = envoie(&r, post("/clients/10", &c, "nom=Pirate")).await;
        assert!(corps.contains("flash erreur"), "écriture refusée par la base");
        let (_, _, _) = envoie(&r, post("/devis/1/supprimer", &c, "")).await;
        let (nom, nb) = etat.db(None, |db| (db.clients().unwrap().into_iter().find(|x| x.id == 10).unwrap().nom, db.devis_list().unwrap().len()));
        assert_eq!(nom, "Compagnie du Petit Pont");
        assert_eq!(nb, 6);
    }

    #[tokio::test]
    async fn devis_cree_calcule_et_pdf() {
        let (r, etat) = app();
        let c = connecte(&r, crate::demo::LOGIN, crate::demo::MDP).await;
        // ajout d'un jour sans enregistrer (htmx)
        let base = "id=0&client_id=12&date_devis=2025-06-15&version=1&motif=102&studio=2&foyer=0&reunion=0&technicien=0&surtaxe=0&remise=0&statut=accepte&jour=2027-02-10";
        let mut req = post("/devis/edition", &c, &format!("{base}&op=ajout_jour"));
        req.headers_mut().insert("hx-request", HeaderValue::from_static("true"));
        let (_, _, corps) = envoie(&r, req).await;
        assert!(corps.contains("2027-02-11"), "jour suivant proposé");
        assert!(!corps.contains("<nav"), "réponse htmx : le formulaire seul");
        let avant = etat.db(None, |db| db.devis_list().unwrap().len());
        assert_eq!(avant, 6, "rien d'enregistré par l'ajout d'un jour");
        // enregistrement avec une ligne en virgule décimale
        let (st, h, _) = envoie(&r, post("/devis/edition", &c, &format!("{base}&ligne_fr=Piano&ligne_de=Klavier&ligne_qte=1&ligne_prix=600%2C50&op=enregistrer"))).await;
        assert_eq!(st, StatusCode::SEE_OTHER);
        let id: i64 = h.get(header::LOCATION).unwrap().to_str().unwrap().trim_start_matches("/devis/").parse().unwrap();
        let x = etat.db(None, |db| db.devis_list().unwrap().into_iter().find(|x| x.id == id).unwrap());
        assert_eq!(x.numero, "SMJB-1-45823-12", "date indépendante des données de démo");
        assert_eq!(x.total, 2200.0 + 600.5);
        assert!(x.date_signature.is_some(), "accepté : signature datée du jour");
        // PDF téléchargé
        let _env = ENV_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("GESTION_LOCATION_SORTIE", std::env::temp_dir().join("gl-tests-docs"));
        let (st, h, _) = envoie(&r, Request::get(format!("/devis/{id}/pdf")).header("cookie", &c).body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(h.get(header::CONTENT_TYPE).unwrap(), "application/pdf");
        // devis verrouillé (événement passé depuis plus d'un mois) : suppression refusée
        let vieux = etat.db(None, |db| {
            let d = crate::metier::Donnees::charge(db).unwrap();
            d.devis.iter().find(|x| d.verrouille(x)).unwrap().id
        });
        envoie(&r, post(&format!("/devis/{vieux}/supprimer"), &c, "")).await;
        assert!(etat.db(None, |db| db.devis_list().unwrap().iter().any(|x| x.id == vieux)));
    }
}

#[cfg(test)]
mod tests_etape2 {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    /// Petit document Word avec deux champs {{…}}.
    fn docx_minimal() -> Vec<u8> {
        use std::io::Write;
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let o: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
            z.start_file("[Content_Types].xml", o).unwrap();
            z.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#).unwrap();
            z.start_file("_rels/.rels", o).unwrap();
            z.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#).unwrap();
            z.start_file("word/document.xml", o).unwrap();
            z.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Convention avec {{Associationent}} pour {{Prix}} euros.</w:t></w:r></w:p></w:body></w:document>"#).unwrap();
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    async fn envoie(r: &Router, req: Request<Body>) -> (StatusCode, HeaderMap, Vec<u8>) {
        let rep = r.clone().oneshot(req).await.unwrap();
        let (st, h) = (rep.status(), rep.headers().clone());
        (st, h, rep.into_body().collect().await.unwrap().to_bytes().to_vec())
    }

    fn texte(b: &[u8]) -> String {
        String::from_utf8_lossy(b).to_string()
    }

    fn multipart(uri: &str, cookie: &str, champs: &[(&str, &str)], fichier: (&str, &[u8])) -> Request<Body> {
        let b = "----limite42";
        let mut corps: Vec<u8> = vec![];
        for (k, v) in champs {
            corps.extend(format!("--{b}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
        }
        corps.extend(format!("--{b}\r\nContent-Disposition: form-data; name=\"fichier\"; filename=\"{}\"\r\nContent-Type: application/octet-stream\r\n\r\n", fichier.0).as_bytes());
        corps.extend(fichier.1);
        corps.extend(format!("\r\n--{b}--\r\n").as_bytes());
        Request::post(uri).header("cookie", cookie).header("content-type", format!("multipart/form-data; boundary={b}")).body(Body::from(corps)).unwrap()
    }

    #[tokio::test]
    async fn factures_contrats_et_tableau() {
        let _env = ENV_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("gl-etape2-{}", std::process::id()));
        std::env::set_var("GESTION_LOCATION_DB", dir.join("donnees").join("x.sqlite"));
        let mut db = Db::memory().unwrap();
        crate::demo::remplit(&mut db);
        db.set_param("dossier_documents", &dir.join("documents").to_string_lossy()).unwrap();
        db.set_param("modele_facture", "").unwrap();
        db.set_param("modele_facture_acompte", "").unwrap();
        db.role = Some(Role::Lecture);
        let etat = Etat::new(db);
        let r = routes(etat.clone());
        let corps = format!("login={}&mdp={}", crate::demo::LOGIN, crate::demo::MDP.replace('#', "%23"));
        let (_, h, _) = envoie(&r, Request::post("/connexion").header("content-type", "application/x-www-form-urlencoded").body(Body::from(corps)).unwrap()).await;
        let ck = h.get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
        let get = |u: &str| Request::get(u).header("cookie", &ck).body(Body::empty()).unwrap();
        let post = |u: &str, c: &str| Request::post(u).header("cookie", &ck).header("content-type", "application/x-www-form-urlencoded").body(Body::from(c.to_string())).unwrap();

        // tableau de bord
        let (st, _, b) = envoie(&r, get("/")).await;
        assert_eq!(st, StatusCode::OK);
        let t = texte(&b);
        assert!(t.contains("À venir") && t.contains("À payer") && t.contains("À suivre"));

        // devis accepté sans facture (Ensemble Vocal Aurore, SMJB-1-…-11 à venir)
        let x = etat.db(None, |db| {
            let d = crate::metier::Donnees::charge(db).unwrap();
            d.devis.iter().find(|x| d.facture_sum(x.id, None) < 0.01 && !d.verrouille(x) && x.premier_jour().unwrap() >= d.today).unwrap().clone()
        });
        let (st, h, _) = envoie(&r, post(&format!("/devis/{}/facture", x.id), "genre=acompte")).await;
        assert_eq!(st, StatusCode::SEE_OTHER);
        let loc = h.get(header::LOCATION).unwrap().to_str().unwrap().to_string();
        assert!(loc.contains("dl=/factures/"), "{loc}");
        let fid: i64 = loc.rsplit("/factures/").next().unwrap().trim_end_matches("/pdf").parse().unwrap();
        let f = etat.db(None, |db| db.factures().unwrap().into_iter().find(|f| f.id == fid).unwrap());
        assert_eq!(f.montant, crate::pricing::arrondi(x.total * 0.25));
        assert!(f.pdf.as_ref().map(|p| std::path::Path::new(p).exists()).unwrap_or(false), "PDF créé");
        // un deuxième acompte est refusé
        envoie(&r, post(&format!("/devis/{}/facture", x.id), "genre=acompte")).await;
        assert_eq!(etat.db(None, |db| db.factures().unwrap().iter().filter(|f| f.devis_id == x.id).count()), 1);
        // PDF téléchargé, puis payée
        let (st, h, b) = envoie(&r, get(&format!("/factures/{fid}/pdf"))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(h.get(header::CONTENT_TYPE).unwrap(), "application/pdf");
        assert!(b.starts_with(b"%PDF"));
        envoie(&r, post(&format!("/factures/{fid}/statut"), "statut=payee")).await;
        let f = etat.db(None, |db| db.factures().unwrap().into_iter().find(|f| f.id == fid).unwrap());
        assert_eq!(f.statut, "payee");
        assert!(f.date_paiement.is_some());
        let (_, _, b) = envoie(&r, get("/factures?filtre=payee")).await;
        assert!(texte(&b).contains(&f.numero));

        // choix du format à la création : modèle Word ou facture du logiciel
        envoie(&r, multipart("/modeles/modele_facture", &ck, &[("retour", "/parametres")], ("Facture.docx", &docx_minimal()))).await;
        assert!(etat.db(None, |db| db.param("modele_facture").unwrap()).ends_with(".docx"));
        etat.db(None, |db| { db.role = Some(Role::Admin); db.set_param("factures_pdf_integre", "1") }).unwrap();
        let (_, _, b) = envoie(&r, get(&format!("/devis/{}", x.id))).await;
        let t = texte(&b);
        assert!(t.contains("Modèle Word (+ PDF)") && t.contains("value=\"logiciel\" form=\"facture\" checked"), "défaut : réglage de la Mise en page");
        let (st, h, _) = envoie(&r, post(&format!("/devis/{}/facture", x.id), "genre=solde&format=word")).await;
        assert_eq!(st, StatusCode::SEE_OTHER, "{h:?}");
        let solde = etat.db(None, |db| db.factures().unwrap().into_iter().find(|f| f.devis_id == x.id && f.genre == "solde").unwrap());
        assert!(solde.docx.as_deref().map(|p| p.ends_with(".docx")).unwrap_or(false), "Word créé malgré le réglage");
        envoie(&r, post(&format!("/factures/{}/statut", solde.id), "statut=annulee")).await;
        envoie(&r, post(&format!("/devis/{}/facture", x.id), "genre=solde&format=logiciel")).await;
        let solde2 = etat.db(None, |db| db.factures().unwrap().into_iter().find(|f| f.devis_id == x.id && f.genre == "solde" && f.statut == "emise").unwrap());
        assert!(solde2.docx.is_none() && solde2.pdf.is_some(), "facture du logiciel");

        // modèle de convention envoyé, puis convention générée (Word seulement : pas de LibreOffice ici)
        let (_, _, _) = envoie(&r, multipart("/modeles/modele_contrat", &ck, &[("retour", "/contrats")], ("Convention.docx", &docx_minimal()))).await;
        let modele = etat.db(None, |db| db.param("modele_contrat").unwrap());
        assert!(modele.ends_with("Convention.docx") && std::path::Path::new(&modele).exists(), "{modele}");
        // un faux fichier est refusé
        envoie(&r, multipart("/modeles/modele_contrat", &ck, &[], ("piege.docx", b"pas un word"))).await;
        assert_eq!(etat.db(None, |db| db.param("modele_contrat").unwrap()), modele);
        let (_, _, b) = envoie(&r, get(&format!("/contrats?devis={}", x.id))).await;
        let t = texte(&b);
        assert!(t.contains("Champs trouvés dans le modèle") && t.contains("Associationent"), "{}", &t[t.len().saturating_sub(3000)..]);
        let (st, h, _) = envoie(&r, post("/contrats/generer", &format!("devis_id={}&cle=Associationent&valeur=Cie+Essai&cle=Prix&valeur=999", x.id))).await;
        assert_eq!(st, StatusCode::SEE_OTHER);
        assert!(h.get(header::LOCATION).unwrap().to_str().unwrap().contains("/contrats?dl=/contrats/"));
        let k = etat.db(None, |db| db.contrats().unwrap().into_iter().find(|k| k.devis_id == x.id).unwrap());
        // choix du format sur la page : texte (Markdown) même si le réglage par défaut est Word
        let (_, _, b) = envoie(&r, get(&format!("/contrats?devis={}&format=md", x.id))).await;
        let t = texte(&b);
        assert!(t.contains("value=\"md\" checked") && t.contains("convention intégrée (texte)") && !t.contains("Archiver aussi en PDF"));
        envoie(&r, post("/contrats/generer", &format!("devis_id={}&format=md&cle=Asso&valeur=Cie+Texte", x.id))).await;
        let km = etat.db(None, |db| db.contrats().unwrap().into_iter().filter(|k| k.devis_id == x.id).max_by_key(|k| k.id).unwrap());
        assert!(km.fichier.ends_with(".pdf") && km.modele == "convention intégrée", "{km:?}");
        assert!(etat.db(None, |db| db.param("convention_integree").unwrap_or_default()) != "1", "le réglage par défaut ne change pas");
        let (_, _, word) = envoie(&r, get(&format!("/contrats/{}/word", k.id))).await;
        assert!(crate::documents::ressemble_docx(&word));
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(word)).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
        assert!(xml.contains("Cie Essai") && xml.contains("999"), "{xml}");
        // signé : le devis reste accepté
        envoie(&r, post(&format!("/contrats/{}/statut", k.id), "statut=signe")).await;
        assert_eq!(etat.db(None, |db| db.contrats().unwrap().into_iter().find(|y| y.id == k.id).unwrap().statut), "signe");
        let (_, _, b) = envoie(&r, get(&format!("/devis/{}", x.id))).await;
        assert!(texte(&b).contains("Signé"));
        let _ = std::fs::remove_dir_all(dir);
    }
    #[tokio::test]
    async fn securite_http_et_envoi_word() {
        let mut db = Db::memory().unwrap();
        crate::demo::remplit(&mut db);
        db.role = Some(Role::Admin);
        db.cree_utilisateur("assistante", "", "Gestion#2026", Role::Gestion).unwrap();
        db.set_param("modele_contrat", "").unwrap();
        db.role = Some(Role::Lecture);
        let etat = Etat::new(db);
        let r = routes(etat.clone());
        let req = Request::post("/connexion").header("content-type", "application/x-www-form-urlencoded").body(Body::from("login=assistante&mdp=Gestion%232026")).unwrap();
        let (_, h, _) = envoie(&r, req).await;
        let gestion = h.get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string();

        // en-têtes de sécurité sur les pages
        let (st, h, _) = envoie(&r, Request::get("/").header("cookie", &gestion).body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(h.get("x-content-type-options").unwrap(), "nosniff");
        assert_eq!(h.get("x-frame-options").unwrap(), "SAMEORIGIN");
        assert!(h.get("content-security-policy").unwrap().to_str().unwrap().contains("frame-ancestors 'self'"));

        // POST venant d'un autre site (ou d'un autre service du même domaine) : refusé
        let piege = |entete: &str, valeur: &str| {
            Request::post("/clients/nouveau-inexistant/supprimer").header("cookie", &gestion).header(entete, valeur).header("host", "location.exemple.at").body(Body::empty()).unwrap()
        };
        for (k, v) in [("sec-fetch-site", "cross-site"), ("sec-fetch-site", "same-site"), ("origin", "https://autre.exemple.at"), ("origin", "null")] {
            let (st, _, _) = envoie(&r, piege(k, v)).await;
            assert_eq!(st, StatusCode::FORBIDDEN, "{k}: {v}");
        }
        // depuis l'application elle-même : accepté
        for (k, v) in [("sec-fetch-site", "same-origin"), ("origin", "https://location.exemple.at")] {
            let (st, _, _) = envoie(&r, piege(k, v)).await;
            assert_ne!(st, StatusCode::FORBIDDEN, "{k}: {v}");
        }
        let mut h = HeaderMap::new();
        h.insert("origin", HeaderValue::from_static("https://location.exemple.at"));
        h.insert("host", HeaderValue::from_static("127.0.0.1:9080"));
        assert!(!origine_ok(&h));
        h.insert("x-forwarded-host", HeaderValue::from_static("location.exemple.at"));
        assert!(origine_ok(&h), "derrière un reverse proxy");

        // envoi de fichiers Word : administrateurs seulement
        let (_, _, b) = envoie(&r, multipart("/modeles/modele_contrat", &gestion, &[], ("Convention.docx", &docx_minimal()))).await;
        assert_eq!(etat.db(None, |db| db.param("modele_contrat")).unwrap_or_default(), "", "{}", texte(&b));
        let (_, _, b) = envoie(&r, Request::get("/contrats").header("cookie", &gestion).body(Body::empty()).unwrap()).await;
        assert!(!texte(&b).contains("action=\"/modeles/modele_contrat\""));

        // cookie Secure derrière un reverse proxy HTTPS
        let corps = "login=assistante&mdp=Gestion%232026";
        let req = Request::post("/connexion").header("content-type", "application/x-www-form-urlencoded").header("x-forwarded-proto", "https").body(Body::from(corps)).unwrap();
        let (_, h, _) = envoie(&r, req).await;
        assert!(h.get(header::SET_COOKIE).unwrap().to_str().unwrap().contains("; Secure"));
    }

    #[tokio::test]
    async fn sessions_fermees_et_adresse_publique() {
        let mut db = Db::memory().unwrap();
        crate::demo::remplit(&mut db);
        db.role = Some(Role::Admin);
        db.cree_utilisateur("assistante", "", "Gestion#2026", Role::Gestion).unwrap();
        db.role = Some(Role::Lecture);
        let etat = Etat::new(db);
        let r = routes(etat.clone());
        let session = |l: &str, m: &str| {
            Request::post("/connexion").header("content-type", "application/x-www-form-urlencoded").body(Body::from(format!("login={l}&mdp={}", m.replace('#', "%23")))).unwrap()
        };
        let ck = |h: &HeaderMap| h.get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
        let get = |u: &str, c: &str| Request::get(u).header("cookie", c).body(Body::empty()).unwrap();
        let admin = ck(&envoie(&r, session(crate::demo::LOGIN, crate::demo::MDP)).await.1);
        let poste1 = ck(&envoie(&r, session("assistante", "Gestion#2026")).await.1);
        let poste2 = ck(&envoie(&r, session("assistante", "Gestion#2026")).await.1);
        assert_eq!(envoie(&r, get("/", &poste1)).await.0, StatusCode::OK);

        // changement de son propre mot de passe : l'autre poste est déconnecté, pas celui-ci
        let req = Request::post("/mon-compte").header("cookie", &poste1).header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from("ancien=Gestion%232026&mdp=Nouveau%232027&mdp2=Nouveau%232027")).unwrap();
        envoie(&r, req).await;
        assert_eq!(envoie(&r, get("/", &poste1)).await.0, StatusCode::OK);
        assert_eq!(envoie(&r, get("/", &poste2)).await.0, StatusCode::SEE_OTHER);

        // mot de passe provisoire donné par l'administrateur : toutes les sessions du compte sont fermées
        let id = etat.db(None, |db| db.utilisateurs().unwrap().into_iter().find(|u| u.login == "assistante").unwrap().id);
        let req = Request::post(format!("/comptes/{id}/mot-de-passe")).header("cookie", &admin).body(Body::empty()).unwrap();
        envoie(&r, req).await;
        assert_eq!(envoie(&r, get("/", &poste1)).await.0, StatusCode::SEE_OTHER);
        assert_eq!(envoie(&r, get("/", &admin)).await.0, StatusCode::OK);

        // liens donnés à l'extérieur : en-tête Host vérifié, https derrière un proxy
        let mut h = HeaderMap::new();
        h.insert(header::HOST, HeaderValue::from_static("compta.sm.at"));
        assert_eq!(adresse_publique(&h), "http://compta.sm.at");
        h.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        assert_eq!(adresse_publique(&h), "https://compta.sm.at");
        h.insert(header::HOST, HeaderValue::from_static("piege.org/x?y=\"\"><a"));
        assert_eq!(adresse_publique(&h), "https://localhost:9080");
    }

}

#[cfg(test)]
mod tests_etape3 {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use chrono::Datelike;
    use tower::ServiceExt;

    async fn envoie(r: &Router, req: Request<Body>) -> (StatusCode, HeaderMap, String) {
        let rep = r.clone().oneshot(req).await.unwrap();
        let (st, h) = (rep.status(), rep.headers().clone());
        (st, h, String::from_utf8_lossy(&rep.into_body().collect().await.unwrap().to_bytes()).to_string())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn charges_bilan_recettes_et_lot() {
        let dir = std::env::temp_dir().join(format!("gl-etape3-{}", std::process::id()));
        let mut db = Db::memory().unwrap();
        crate::demo::remplit(&mut db);
        db.set_param("dossier_documents", &dir.to_string_lossy()).unwrap();
        db.set_param("modele_facture", "").unwrap();
        db.set_param("modele_facture_acompte", "").unwrap();
        db.role = Some(Role::Admin);
        db.cree_utilisateur("lecteur", "", "Lecture#2026", Role::Lecture).unwrap();
        db.role = Some(Role::Lecture);
        let etat = Etat::new(db);
        let r = routes(etat.clone());
        let login = |l: &str, m: &str| {
            Request::post("/connexion").header("content-type", "application/x-www-form-urlencoded").body(Body::from(format!("login={l}&mdp={}", m.replace('#', "%23")))).unwrap()
        };
        let (_, h, _) = envoie(&r, login(crate::demo::LOGIN, crate::demo::MDP)).await;
        let ck = h.get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
        let get = |u: &str| Request::get(u).header("cookie", &ck).body(Body::empty()).unwrap();
        let post = |u: &str, c: &str| Request::post(u).header("cookie", &ck).header("content-type", "application/x-www-form-urlencoded").body(Body::from(c.to_string())).unwrap();
        let an = chrono::Local::now().date_naive().year();

        // charges : ajout (virgule décimale), refus sans montant, suppression
        let avant = etat.db(None, |db| db.charges().unwrap().len());
        envoie(&r, post("/charges", &format!("jour={an}-03-15&intitule=Projecteur&montant=1%20250%2C50&label=Mat%C3%A9riel"))).await;
        envoie(&r, post("/charges", &format!("jour={an}-03-15&intitule=Vide&montant=&label=Autre"))).await;
        let ch = etat.db(None, |db| db.charges().unwrap());
        assert_eq!(ch.len(), avant + 1);
        let p = ch.iter().find(|x| x.intitule == "Projecteur").unwrap();
        assert_eq!(p.montant, 1250.5);
        let (_, _, t) = envoie(&r, get(&format!("/charges?annee={an}"))).await;
        assert!(t.contains("Projecteur") && t.contains("1\u{a0}250,50"));
        envoie(&r, post(&format!("/charges/{}/supprimer", p.id), "")).await;
        assert_eq!(etat.db(None, |db| db.charges().unwrap().len()), avant);

        // bilan : graphique et prévision
        envoie(&r, post("/previsions", &format!("annee={an}&libelle=Festival&montant=5000"))).await;
        let (st, _, t) = envoie(&r, get(&format!("/bilan?annee={an}"))).await;
        assert_eq!(st, StatusCode::OK);
        assert!(t.contains("<svg class=\"graphique\"") && t.contains("Festival") && t.contains("17\u{a0}000"));

        // recettes + CSV
        let (_, h, csv) = envoie(&r, get(&format!("/recettes/csv?annee={an}"))).await;
        assert!(h.get(header::CONTENT_DISPOSITION).unwrap().to_str().unwrap().contains(&format!("Recettes {an}.csv")));
        assert!(csv.starts_with('\u{feff}') && csv.lines().count() >= 2 && csv.contains("SMJB-1-"));

        // lot : factures de solde pour tous les devis acceptés, en arrière-plan
        let ids: Vec<i64> = etat.db(None, |db| db.devis_list().unwrap().into_iter().filter(|x| x.statut == "accepte").map(|x| x.id).collect());
        let corps: String = ids.iter().map(|i| format!("devis={i}&")).collect::<String>() + "facture=solde";
        let (st, _, _) = envoie(&r, post("/lots", &corps)).await;
        assert_eq!(st, StatusCode::SEE_OTHER);
        for _ in 0..100 {
            if etat.lot.lock().unwrap().as_ref().map(|l| l.fini).unwrap_or(false) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        let (fini, ok, journal) = {
            let g = etat.lot.lock().unwrap();
            let l = g.as_ref().unwrap();
            (l.fini, l.journal.iter().filter(|j| j.2).count(), l.journal.len())
        };
        assert!(fini);
        assert_eq!(journal, ids.len());
        assert_eq!(ok, ids.len(), "un solde par devis accepté");
        let (_, _, t) = envoie(&r, get("/lots/etat")).await;
        assert!(t.contains("Résultat") && !t.contains("every 1s"));

        // préférences de format (Paramètres)
        envoie(&r, post("/parametres/formats", "contrat=md&facture=fixe")).await;
        assert_eq!(etat.db(None, |db| (db.param("convention_integree").unwrap(), db.param("factures_pdf_integre").unwrap(), db.param("facture_md_active").unwrap())), ("1".into(), "1".into(), "0".into()));
        let (_, _, t) = envoie(&r, get("/parametres")).await;
        assert!(t.contains("name=\"contrat\" value=\"md\" checked") && t.contains("name=\"facture\" value=\"fixe\" checked"));
        envoie(&r, post("/parametres/formats", "contrat=word&facture=word")).await;
        assert_eq!(etat.db(None, |db| (db.param("convention_integree").unwrap(), db.param("factures_pdf_integre").unwrap())), ("0".into(), "0".into()));

        // lot : conventions en texte (Markdown), sans modèle Word
        let (_, _, t) = envoie(&r, get("/lots")).await;
        assert!(t.contains("name=\"format_contrat\" value=\"md\""));
        let corps: String = ids.iter().take(2).map(|i| format!("devis={i}&")).collect::<String>() + "contrat=1&format_contrat=md&facture=";
        envoie(&r, post("/lots", &corps)).await;
        for _ in 0..100 {
            if etat.lot.lock().unwrap().as_ref().map(|l| l.fini).unwrap_or(false) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        let ks = etat.db(None, |db| db.contrats().unwrap());
        assert_eq!(ks.iter().filter(|k| k.modele == "convention intégrée" && k.fichier.ends_with(".pdf")).count(), 2, "{ks:?}");

        // compte en consultation : pas de lot ni de charge
        let (_, h, _) = envoie(&r, login("lecteur", "Lecture#2026")).await;
        let cl = h.get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
        let (st, h, _) = envoie(&r, Request::get("/lots").header("cookie", &cl).body(Body::empty()).unwrap()).await;
        assert!(st.is_redirection() && h.get(header::LOCATION).unwrap() == "/");
        // ni recettes, ni charges, ni bilan, ni contrats, ni mails ; devis, factures et calendrier restent visibles
        for u in ["/recettes", "/charges", "/bilan", "/contrats", "/contrats/1/pdf", "/mails", "/mails/groupe"] {
            let (st, h, _) = envoie(&r, Request::get(u).header("cookie", &cl).body(Body::empty()).unwrap()).await;
            assert!(st.is_redirection() && h.get(header::LOCATION).unwrap() == "/", "{u}");
        }
        for u in ["/devis", "/factures", "/calendrier", "/clients"] {
            assert_eq!(envoie(&r, Request::get(u).header("cookie", &cl).body(Body::empty()).unwrap()).await.0, StatusCode::OK, "{u}");
        }
        envoie(&r, Request::get("/bilan").header("cookie", &cl).body(Body::empty()).unwrap()).await;
        let (_, _, t) = envoie(&r, Request::get("/").header("cookie", &cl).body(Body::empty()).unwrap()).await;
        assert!(t.contains("pas accès à cette page"));
        assert!(!t.contains("href=\"/recettes\"") && !t.contains("href=\"/contrats\""));
        assert!(!t.contains("Résultat "), "pas de chiffres financiers");
        let n = etat.db(None, |db| db.charges().unwrap().len());
        envoie(&r, Request::post("/charges").header("cookie", &cl).header("content-type", "application/x-www-form-urlencoded").body(Body::from(format!("jour={an}-01-01&intitule=X&montant=10&label=Autre"))).unwrap()).await;
        assert_eq!(etat.db(None, |db| db.charges().unwrap().len()), n);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod tests_etape4 {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    async fn envoie(r: &Router, req: Request<Body>) -> (StatusCode, HeaderMap, Vec<u8>) {
        let rep = r.clone().oneshot(req).await.unwrap();
        let (st, h) = (rep.status(), rep.headers().clone());
        (st, h, rep.into_body().collect().await.unwrap().to_bytes().to_vec())
    }

    async fn session(r: &Router, l: &str, m: &str) -> String {
        let req = Request::post("/connexion").header("content-type", "application/x-www-form-urlencoded").body(Body::from(format!("login={l}&mdp={}", m.replace('#', "%23")))).unwrap();
        let (_, h, _) = envoie(r, req).await;
        h.get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string()
    }

    fn post(ck: &str, u: &str, c: &str) -> Request<Body> {
        Request::post(u).header("cookie", ck).header("content-type", "application/x-www-form-urlencoded").body(Body::from(c.to_string())).unwrap()
    }

    fn png() -> Vec<u8> {
        let mut v = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(4, 4, image::Rgb([140, 31, 41])).write_to(&mut v, image::ImageFormat::Png).unwrap();
        v.into_inner()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn calendrier_et_doubles_reservations() {
        let mut db = Db::memory().unwrap();
        crate::demo::remplit(&mut db);
        db.role = Some(Role::Admin);
        // deux devis acceptés le même jour dans la salle, dont une soirée (code 9)
        let jour = chrono::NaiveDate::from_ymd_opt(2031, 5, 14).unwrap();
        let client = db.clients().unwrap()[0].id;
        let mut a = crate::db::Devis::nouveau(jour - chrono::Duration::days(60));
        a.client_id = client;
        a.studio = 1.0;
        a.jours = vec![jour];
        a.statut = "accepte".into();
        a.numero = crate::pricing::numero_devis(a.version, a.date_devis, a.client_id);
        let ida = db.save_devis(&a).unwrap();
        let mut b = a.clone();
        b.client_id = db.clients().unwrap()[1].id;
        b.numero = crate::pricing::numero_devis(b.version, b.date_devis, b.client_id);
        b.studio = 9.0;
        b.statut = "envoye".into();
        let idb = db.save_devis(&b).unwrap();
        db.role = Some(Role::Lecture);
        let etat = Etat::new(db);
        let r = routes(etat.clone());
        let admin = session(&r, crate::demo::LOGIN, crate::demo::MDP).await;
        let get = |u: &str| Request::get(u).header("cookie", &admin).body(Body::empty()).unwrap();

        let (st, _, b) = envoie(&r, get("/calendrier?mois=2031-05")).await;
        assert_eq!(st, StatusCode::OK);
        let t = String::from_utf8_lossy(&b);
        assert!(t.contains("Mai 2031") && t.contains(&format!("/devis/{ida}")) && t.contains(&format!("/devis/{idb}")));
        assert!(t.contains("occ ferme conflit") && t.contains("occ option conflit") && t.contains("Salle dès 16 h"));
        // la fiche du devis signale la double réservation
        let (_, _, b) = envoie(&r, get(&format!("/devis/{ida}"))).await;
        assert!(String::from_utf8_lossy(&b).contains("Double réservation"));

        // suivi : contrat généré (☐), puis « Signée » depuis la fiche du devis (☑)
        let k = etat.db(None, |db| {
            db.role = Some(Role::Admin);
            db.insert_contrat(&crate::db::Contrat { id: 0, devis_id: ida, modele: "m".into(), fichier: "/x.pdf".into(), date_creation: jour, statut: "genere".into(), pdf: None, signe: None })
        }).unwrap();
        let (_, _, b) = envoie(&r, get("/calendrier?mois=2031-05")).await;
        assert!(String::from_utf8_lossy(&b).contains("☐ Contrat"));
        let (_, _, b) = envoie(&r, get(&format!("/devis/{ida}"))).await;
        assert!(String::from_utf8_lossy(&b).contains(&format!("form=\"signe-{k}\"")));
        let (st, h, _) = envoie(&r, post(&admin, &format!("/contrats/{k}/statut"), &format!("statut=signe&retour=%2Fdevis%2F{ida}"))).await;
        assert_eq!(st, StatusCode::SEE_OTHER);
        assert_eq!(h.get(header::LOCATION).unwrap(), &format!("/devis/{ida}"));
        let (_, _, b) = envoie(&r, get("/calendrier?mois=2031-05")).await;
        assert!(String::from_utf8_lossy(&b).contains("☑ Contrat"));
        // jours fériés et vacances saisis à la main
        envoie(&r, post(&admin, "/calendrier/jours", "genre=vacances&libelle=Pfingstferien&debut=2031-05-12&fin=2031-05-16&mois=2031-05")).await;
        envoie(&r, post(&admin, "/calendrier/jours", "genre=ferie&libelle=Pfingstmontag&debut=2031-05-12&fin=&mois=2031-05")).await;
        let (_, _, b) = envoie(&r, get("/calendrier?mois=2031-05")).await;
        let t = String::from_utf8_lossy(&b);
        assert!(t.contains("special vacances") && t.contains("Pfingstferien") && t.contains("jour we") == t.contains("jour we"));
        assert!(t.contains("vacances ") && t.contains("ferie ") && t.contains("Pfingstmontag"));
        let js = etat.db(None, |db| db.jours_speciaux()).unwrap();
        assert_eq!(js.len(), 2);
        // la saisie se fait dans Paramètres
        let (_, _, b) = envoie(&r, get("/parametres")).await;
        let t = String::from_utf8_lossy(&b);
        assert!(t.contains("id=\"jours-speciaux\"") && t.contains("Pfingstferien"));
        let (_, _, b) = envoie(&r, get("/calendrier?mois=2031-05")).await;
        assert!(!String::from_utf8_lossy(&b).contains("id=\"jours-speciaux\""));
        envoie(&r, post(&admin, &format!("/calendrier/jours/{}/supprimer", js[0].id), "")).await;
        assert_eq!(etat.db(None, |db| db.jours_speciaux()).unwrap().len(), 1);

        // pas de redirection vers un autre site
        let (_, h, _) = envoie(&r, post(&admin, &format!("/contrats/{k}/statut"), "statut=signe&retour=%2F%2Fexemple.org")).await;
        assert_eq!(h.get(header::LOCATION).unwrap(), "/contrats");

        // flux .ics : introuvable sans lien, puis avec le jeton secret
        let ics = |q: &str| Request::get(format!("/calendrier.ics{q}")).header("host", "srv:9080").body(Body::empty()).unwrap();
        assert_eq!(envoie(&r, ics("")).await.0, StatusCode::NOT_FOUND);
        envoie(&r, post(&admin, "/calendrier/lien", "")).await;
        let jeton = etat.db(None, |db| db.param("calendrier_jeton")).unwrap();
        assert_eq!(jeton.len(), 40);
        assert_eq!(envoie(&r, ics("?jeton=faux")).await.0, StatusCode::NOT_FOUND);
        let (st, h, b) = envoie(&r, ics(&format!("?jeton={jeton}"))).await;
        assert_eq!(st, StatusCode::OK);
        assert!(h.get(header::CONTENT_TYPE).unwrap().to_str().unwrap().starts_with("text/calendar"));
        let t = String::from_utf8_lossy(&b).replace("\r\n ", "");
        assert!(t.starts_with("BEGIN:VCALENDAR\r\n") && t.contains("DTSTART;VALUE=DATE:20310514") && t.contains("DTSTART;TZID=Europe/Vienna:20310514T160000"));
        assert!(t.contains("STATUS:CONFIRMED") && t.contains("STATUS:TENTATIVE") && t.contains(&format!("URL:http://srv:9080/devis/{ida}")));
        let (_, _, b) = envoie(&r, get("/calendrier")).await;
        assert!(String::from_utf8_lossy(&b).contains(&format!("calendrier.ics?jeton={jeton}")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn report_annulation_et_certificat() {
        let _env = ENV_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("gl-certif-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("GESTION_LOCATION_DB", dir.join("x.sqlite"));
        let mut db = Db::memory().unwrap();
        crate::demo::remplit(&mut db);
        db.role = Some(Role::Admin);
        db.set_param("dossier_documents", &dir.join("docs").to_string_lossy()).unwrap();
        let jour = chrono::NaiveDate::from_ymd_opt(2031, 6, 10).unwrap();
        let mut x = crate::db::Devis::nouveau(jour - chrono::Duration::days(90));
        x.client_id = db.clients().unwrap()[0].id;
        x.studio = 1.0;
        x.jours = vec![jour];
        x.statut = "accepte".into();
        x.numero = crate::pricing::numero_devis(x.version, x.date_devis, x.client_id);
        x.id = db.save_devis(&x).unwrap();
        let facture = |genre: &str, statut: &str| crate::db::Facture { id: 0, numero: db.numero_facture_devis(&x.numero, genre), devis_id: x.id, genre: genre.into(), date_facture: x.date_devis, echeance: x.date_devis, montant: 100.0, statut: statut.into(), date_paiement: None, notes: String::new(), docx: None, pdf: None, titre: String::new() };
        let fa = facture("acompte", "payee");
        db.insert_facture(&fa).unwrap();
        let fs = facture("solde", "emise");
        db.insert_facture(&fs).unwrap();
        // report : nouvelles dates → dates d'origine gardées
        x.jours = vec![jour + chrono::Duration::days(30)];
        db.save_devis(&x).unwrap();
        assert_eq!(db.dates_initiales(x.id), crate::pricing::date_fr(jour));
        x.jours = vec![jour + chrono::Duration::days(31)];
        db.save_devis(&x).unwrap();
        assert_eq!(db.dates_initiales(x.id), crate::pricing::date_fr(jour), "les dates d'origine ne bougent plus");
        db.role = Some(Role::Lecture);
        let etat = Etat::new(db);
        let r = routes(etat.clone());
        let admin = session(&r, crate::demo::LOGIN, crate::demo::MDP).await;
        let get = |u: String| Request::get(u).header("cookie", &admin).body(Body::empty()).unwrap();

        let (_, _, b) = envoie(&r, get(format!("/devis/{}", x.id))).await;
        let t = String::from_utf8_lossy(&b);
        assert!(t.contains("Report ou annulation") && t.contains("Dates d'origine") && t.contains("Annuler la location"));
        let (_, _, b) = envoie(&r, get(format!("/devis/{}/certificat", x.id))).await;
        assert!(String::from_utf8_lossy(&b).contains("initialement prévue"), "type report par défaut");

        // modèle de certificat enregistré puis proposé
        envoie(&r, post(&admin, &format!("/devis/{}/certificat/modele", x.id), "type=report&texte=Mon+mod%C3%A8le+de+report+%7BAsso%7D")).await;
        let (_, _, b) = envoie(&r, get(format!("/devis/{}/certificat?type=report", x.id))).await;
        assert!(String::from_utf8_lossy(&b).contains("Mon modèle de report {Asso}"), "le modèle enregistré est repris");

        // annulation : devis annulé, solde annulé, acompte conservé
        let (_, h, _) = envoie(&r, post(&admin, &format!("/devis/{}/annuler-location", x.id), "")).await;
        assert_eq!(h.get(header::LOCATION).unwrap(), &format!("/devis/{}/certificat?type=annulation", x.id));
        let d = etat.db(None, |db| crate::metier::Donnees::charge(db)).unwrap();
        assert_eq!(d.devis_by_id(x.id).unwrap().statut, "annule");
        let st: Vec<(String, String)> = d.factures.iter().filter(|f| f.devis_id == x.id).map(|f| (f.genre.clone(), f.statut.clone())).collect();
        assert!(st.contains(&("acompte".into(), "payee".into())) && st.contains(&("solde".into(), "annulee".into())));

        // certificat : PDF créé dans le dossier de la location, rattaché, proposé en pièce jointe
        let texte = "Annulation de {Asso}. Factures : {Factures_Annulees}. Encaissé : {Montant_Encaisse} €.";
        envoie(&r, post(&admin, &format!("/devis/{}/certificat", x.id), &format!("type=annulation&texte={}", texte.replace(' ', "+").replace('{', "%7B").replace('}', "%7D")))).await;
        let d = etat.db(None, |db| crate::metier::Donnees::charge(db)).unwrap();
        let doc = d.documents.iter().find(|doc| doc.devis_id == Some(x.id) && doc.genre == "autre").expect("certificat rattaché");
        assert!(doc.fichier.contains("Certificat administratif") && std::path::Path::new(&doc.fichier).is_file());
        let v = etat.db(None, |db| Ok::<_, String>(crate::certificat::valeurs(db, &d, &x))).unwrap();
        assert!(v["Factures_Annulees"].contains(&fs.numero) && v["Montant_Encaisse"].starts_with("100"));
        assert!(crate::mails::pieces_possibles(&d, &x).iter().any(|(k, _)| k == &format!("doc:{}", doc.id)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn annuler_la_derniere_action() {
        let _env = ENV_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("gl-annul-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let base = dir.join("x.sqlite");
        std::env::set_var("GESTION_LOCATION_DB", &base);
        let mut db = Db::open(&base).unwrap();
        crate::demo::remplit(&mut db);
        db.role = Some(Role::Lecture);
        let etat = Etat::new(db);
        let r = routes(etat.clone());
        let admin = session(&r, crate::demo::LOGIN, crate::demo::MDP).await;
        let f = etat.db(None, |db| db.factures().unwrap().into_iter().find(|f| f.statut == "emise").expect("facture émise de démo"));
        let statut = |etat: &App| etat.db(None, |db| db.factures().unwrap().into_iter().find(|x| x.id == f.id).unwrap().statut);

        // une action sans effet ne laisse pas de copie
        envoie(&r, post(&admin, "/factures/999999/statut", "statut=payee")).await;
        assert!(crate::sauvegardes::etapes().is_empty());

        envoie(&r, post(&admin, &format!("/factures/{}/statut", f.id), "statut=payee")).await;
        assert_eq!(statut(&etat), "payee");
        let (_, _, b) = envoie(&r, Request::get("/annuler").header("cookie", &admin).body(Body::empty()).unwrap()).await;
        let info = String::from_utf8_lossy(&b).to_string();
        assert!(info.contains("Statut de la facture") && info.contains(&f.numero), "{info}");

        envoie(&r, post(&admin, "/annuler", "retour=/factures")).await;
        assert_eq!(statut(&etat), "emise");
        assert!(crate::sauvegardes::etapes().is_empty(), "l'étape défaite est retirée");
        let (st, _, _) = envoie(&r, Request::get("/factures").header("cookie", &admin).body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sauvegardes_et_restauration() {
        let _env = ENV_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("gl-sauv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let base = dir.join("x.sqlite");
        std::env::set_var("GESTION_LOCATION_DB", &base);
        let mut db = Db::open(&base).unwrap();
        crate::demo::remplit(&mut db);
        db.role = Some(Role::Lecture);
        let etat = Etat::new(db);
        let r = routes(etat.clone());
        let admin = session(&r, crate::demo::LOGIN, crate::demo::MDP).await;
        let nb = |etat: &App| etat.db(None, |db| db.clients().unwrap().len());
        let avant = nb(&etat);

        // sauvegarde sur le serveur, puis un client en plus
        envoie(&r, post(&admin, "/parametres/sauvegardes", "")).await;
        let s = crate::sauvegardes::liste();
        assert_eq!(s.len(), 1);
        assert!(s[0].nom.starts_with("manuelle-"));
        etat.db(None, |db| db.save_client(&crate::db::Client { nom: "Ajouté après".into(), ..Default::default() })).unwrap();
        assert_eq!(nb(&etat), avant + 1);
        let (_, _, b) = envoie(&r, Request::get("/parametres").header("cookie", &admin).body(Body::empty()).unwrap()).await;
        let page = String::from_utf8_lossy(&b);
        assert!(page.contains(&s[0].nom) && page.contains("Avant d'importer"));

        // restauration : le client ajouté disparaît, l'état d'avant est gardé
        envoie(&r, post(&admin, "/parametres/sauvegardes/restaurer", &format!("nom={}", s[0].nom))).await;
        assert_eq!(nb(&etat), avant);
        assert!(crate::sauvegardes::liste().iter().any(|x| x.nom.starts_with("avant-restauration-")));
        // toujours connecté, la base rouverte fonctionne
        let (st, _, _) = envoie(&r, Request::get("/clients").header("cookie", &admin).body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);

        // envoi d'un fichier : un faux est refusé, la base reste intacte
        let bd = "----x";
        let multipart = |contenu: &[u8]| {
            let mut corps = format!("--{bd}\r\nContent-Disposition: form-data; name=\"fichier\"; filename=\"s.sqlite\"\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
            corps.extend(contenu);
            corps.extend(format!("\r\n--{bd}--\r\n").as_bytes());
            Request::post("/parametres/restaurer").header("cookie", &admin).header("content-type", format!("multipart/form-data; boundary={bd}")).body(Body::from(corps)).unwrap()
        };
        envoie(&r, multipart(b"pas une base")).await;
        assert_eq!(nb(&etat), avant);
        // une vraie sauvegarde téléchargée est restaurée
        let (_, _, sauv) = envoie(&r, Request::get("/parametres/sauvegarde").header("cookie", &admin).body(Body::empty()).unwrap()).await;
        etat.db(None, |db| db.save_client(&crate::db::Client { nom: "Encore un".into(), ..Default::default() })).unwrap();
        envoie(&r, multipart(&sauv)).await;
        assert_eq!(nb(&etat), avant);
        // nom de fichier hors du dossier refusé
        assert!(crate::sauvegardes::chemin("../x.sqlite").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn tarifs_parametres_et_comptes() {
        let _env = ENV_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("gl-etape4-{}", std::process::id()));
        std::env::set_var("GESTION_LOCATION_DB", dir.join("x.sqlite"));
        let mut db = Db::memory().unwrap();
        crate::demo::remplit(&mut db);
        db.role = Some(Role::Admin);
        db.cree_utilisateur("assistante", "", "Gestion#2026", Role::Gestion).unwrap();
        db.role = Some(Role::Lecture);
        let etat = Etat::new(db);
        let r = routes(etat.clone());
        let admin = session(&r, crate::demo::LOGIN, crate::demo::MDP).await;
        let gestion = session(&r, "assistante", "Gestion#2026").await;

        // tarifs : l'administrateur modifie, la gestion ne peut pas
        envoie(&r, post(&admin, "/tarifs", "categorie=studio&code=1&libelle=1+jour&prix=1300")).await;
        envoie(&r, post(&gestion, "/tarifs", "categorie=studio&code=1&libelle=1+jour&prix=1")).await;
        let prix = etat.db(None, |db| db.tarifs().unwrap().into_iter().find(|t| t.categorie == "studio" && t.code == 1.0).unwrap().prix);
        assert_eq!(prix, 1300.0);
        envoie(&r, post(&admin, "/tarifs", "categorie=reunion&code=0%2C5&libelle=Demi&prix=130")).await;
        assert!(etat.db(None, |db| db.tarifs().unwrap().iter().any(|t| t.categorie == "reunion" && t.code == 0.5 && t.prix == 130.0)));
        envoie(&r, post(&admin, "/tarifs/regles", "prix_tapis=250&surtaxe_unite=100&remise_unite=100&acompte_pct=30&validite_mois=3&delai_paiement=30")).await;
        assert_eq!(etat.db(None, |db| db.param("acompte_pct")).as_deref(), Some("30"));
        envoie(&r, post(&admin, "/motifs", "code=114&fr=Atelier&de=Werkstatt")).await;
        assert!(etat.db(None, |db| db.motifs().unwrap().iter().any(|m| m.code == 114 && m.de == "Werkstatt")));

        // paramètres : réservés à l'administrateur
        let (_, _, b) = envoie(&r, Request::get("/parametres").header("cookie", &gestion).body(Body::empty()).unwrap()).await;
        assert!(String::from_utf8_lossy(&b).contains("Réservé aux administrateurs"));
        envoie(&r, post(&admin, "/parametres/textes", "etab_nom=Studio+Test&nom_lieu=Salle+Test&ville=Wien&expediteur=A%0D%0AB&conditions=&tva=&pied=Pied&banque=&iban=AT00&bic=")).await;
        assert_eq!(etat.db(None, |db| db.param("expediteur")).as_deref(), Some("A\nB"));
        // logo envoyé, puis servi
        let b = "----x";
        let mut corps = format!("--{b}\r\nContent-Disposition: form-data; name=\"fichier\"; filename=\"logo.png\"\r\nContent-Type: image/png\r\n\r\n").into_bytes();
        corps.extend(png());
        corps.extend(format!("\r\n--{b}--\r\n").as_bytes());
        envoie(&r, Request::post("/parametres/logo/logo").header("cookie", &admin).header("content-type", format!("multipart/form-data; boundary={b}")).body(Body::from(corps)).unwrap()).await;
        let (st, h, _) = envoie(&r, Request::get("/logo").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(h.get(header::CONTENT_TYPE).unwrap(), "image/png");
        // sauvegarde téléchargée
        let (st, _, b) = envoie(&r, Request::get("/parametres/sauvegarde").header("cookie", &admin).body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK);
        assert!(b.starts_with(b"SQLite format 3"));
        let (_, _, b) = envoie(&r, Request::get("/parametres/sauvegarde").header("cookie", &gestion).body(Body::empty()).unwrap()).await;
        assert!(!b.starts_with(b"SQLite"));

        // comptes : création, rôle, nouveau mot de passe, dernier administrateur protégé, suppression
        envoie(&r, post(&admin, "/comptes", "login=Benevole&nom=B&mdp=Benevole%232026&role=lecture")).await;
        let u = etat.db(None, |db| db.utilisateurs().unwrap().into_iter().find(|u| u.login == "benevole").unwrap());
        assert_eq!(u.role, Role::Lecture);
        envoie(&r, post(&admin, &format!("/comptes/{}", u.id), "nom=Bénévole&role=gestion&actif=1")).await;
        assert_eq!(etat.db(None, |db| db.utilisateurs().unwrap().into_iter().find(|x| x.id == u.id).unwrap().role), Role::Gestion);
        envoie(&r, post(&admin, &format!("/comptes/{}/mot-de-passe", u.id), "")).await;
        assert!(etat.db(None, |db| db.connexion("benevole", "Benevole#2026")).is_err(), "ancien mot de passe remplacé");
        let moi = etat.db(None, |db| db.utilisateurs().unwrap().into_iter().find(|x| x.login == crate::demo::LOGIN).unwrap().id);
        envoie(&r, post(&admin, &format!("/comptes/{moi}"), "nom=D&role=gestion")).await;
        assert_eq!(etat.db(None, |db| db.utilisateurs().unwrap().into_iter().find(|x| x.id == moi).unwrap().role), Role::Admin, "dernier administrateur");
        envoie(&r, post(&admin, &format!("/comptes/{}/supprimer", u.id), "")).await;
        assert!(!etat.db(None, |db| db.utilisateurs().unwrap().iter().any(|x| x.login == "benevole")));
        envoie(&r, post(&gestion, "/comptes", "login=pirate&mdp=Pirate%232026&role=admin")).await;
        assert!(!etat.db(None, |db| db.utilisateurs().unwrap().iter().any(|x| x.login == "pirate")));
        // compte désactivé : session fermée
        let ass = etat.db(None, |db| db.utilisateurs().unwrap().into_iter().find(|x| x.login == "assistante").unwrap().id);
        envoie(&r, post(&admin, &format!("/comptes/{ass}"), "nom=&role=gestion")).await;
        let (st, h, _) = envoie(&r, Request::get("/devis").header("cookie", &gestion).body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::SEE_OTHER);
        assert!(h.get(header::LOCATION).unwrap().to_str().unwrap().contains("desactive"));
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod tests_mise_en_page {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[tokio::test]
    async fn trame_apercu_et_enregistrement() {
        let mut db = Db::memory().unwrap();
        crate::demo::remplit(&mut db);
        db.role = Some(Role::Admin);
        db.cree_utilisateur("assistante", "", "Gestion#2026", Role::Gestion).unwrap();
        db.role = Some(Role::Lecture);
        let etat = Etat::new(db);
        let r = routes(etat.clone());
        let session = |l: &str, m: &str| {
            Request::post("/connexion").header("content-type", "application/x-www-form-urlencoded").body(Body::from(format!("login={l}&mdp={}", m.replace('#', "%23")))).unwrap()
        };
        let ck = |rep: &axum::response::Response| rep.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
        let admin = ck(&r.clone().oneshot(session(crate::demo::LOGIN, crate::demo::MDP)).await.unwrap());
        let gestion = ck(&r.clone().oneshot(session("assistante", "Gestion#2026")).await.unwrap());

        // aperçu des réglages en cours (non enregistrés)
        for doc in ["facture", "devis"] {
            let u = format!("/mise-en-page/apercu?doc={doc}&envoye=1&trame_couleur=%23205080&trame_logo_droite=1&trame_echelle=110&trame_titre_facture=Note+d%27honoraires");
            let rep = r.clone().oneshot(Request::get(u).header("cookie", &admin).body(Body::empty()).unwrap()).await.unwrap();
            assert_eq!(rep.status(), StatusCode::OK);
            let b = rep.into_body().collect().await.unwrap().to_bytes();
            assert!(b.starts_with(b"%PDF"), "{doc}");
        }
        assert_eq!(etat.db(None, |db| db.param("trame_couleur")), None, "l'aperçu n'enregistre rien");

        // enregistrement : cases décochées comprises
        let corps = "envoye=1&trame_couleur=%23205080&trame_fond_titres=%23eeeeee&trame_logo_droite=1&trame_logo_hauteur=20&trame_echelle=105&trame_titre_facture=Rechnung&trame_titre_devis=Angebot&trame_libelle_expediteur=De&trame_libelle_destinataire=%C3%80&trame_intro_facture=&trame_texte_reglement=Avant+le+%7Becheance%7D&trame_conclusion_facture=Merci&trame_tva=1";
        let rep = r.clone().oneshot(Request::post("/mise-en-page").header("cookie", &admin).header("content-type", "application/x-www-form-urlencoded").body(Body::from(corps)).unwrap()).await.unwrap();
        assert_eq!(rep.status(), StatusCode::SEE_OTHER);
        let t = etat.db(None, |db| crate::metier::Donnees::charge(db).unwrap().entete().trame);
        assert_eq!(t.titre_facture, "Rechnung");
        assert!(t.logo_droite && t.tva && !t.banque && !t.bandeau && !t.pied);
        assert_eq!(t.logo_hauteur, 20.0);
        assert!((t.couleur.2 - 0x80 as f32 / 255.0).abs() < 1e-6);

        // réservé aux administrateurs
        let rep = r.clone().oneshot(Request::post("/mise-en-page/defaut").header("cookie", &gestion).body(Body::empty()).unwrap()).await.unwrap();
        let b = rep.into_body().collect().await.unwrap().to_bytes();
        assert!(String::from_utf8_lossy(&b).contains("Réservé aux administrateurs"));
        assert_eq!(etat.db(None, |db| db.param("trame_titre_facture")).as_deref(), Some("Rechnung"));
        // retour à l'origine
        r.clone().oneshot(Request::post("/mise-en-page/defaut").header("cookie", &admin).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(etat.db(None, |db| db.param("trame_titre_facture")).as_deref(), Some("Facture / Rechnung"));
    }
}

#[cfg(test)]
mod tests_mails {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use std::io::{BufRead, BufReader, Write};
    use tower::ServiceExt;

    /// Petit serveur SMTP d'essai : accepte `n` connexions et renvoie pour chacune (destinataires, contenu).
    pub fn faux_smtp_n(n: usize) -> (u16, std::sync::mpsc::Receiver<(Vec<String>, String)>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for _ in 0..n {
                let Ok((s, _)) = l.accept() else { return };
                let mut w = s.try_clone().unwrap();
                let mut r = BufReader::new(s);
                let mut rcpt = vec![];
                let mut data = String::new();
                w.write_all(b"220 essai ESMTP\r\n").unwrap();
                let mut ligne = String::new();
                loop {
                    ligne.clear();
                    if r.read_line(&mut ligne).unwrap_or(0) == 0 {
                        break;
                    }
                    let cmd = ligne.trim_end().to_ascii_uppercase();
                    if cmd.starts_with("EHLO") || cmd.starts_with("HELO") {
                        w.write_all(b"250-essai\r\n250 8BITMIME\r\n").unwrap();
                    } else if cmd.starts_with("RCPT TO") {
                        rcpt.push(ligne.trim_end()[8..].to_string());
                        w.write_all(b"250 OK\r\n").unwrap();
                    } else if cmd == "DATA" {
                        w.write_all(b"354 go\r\n").unwrap();
                        loop {
                            ligne.clear();
                            r.read_line(&mut ligne).unwrap();
                            if ligne == ".\r\n" {
                                break;
                            }
                            data.push_str(&ligne);
                        }
                        w.write_all(b"250 recu\r\n").unwrap();
                    } else if cmd == "QUIT" {
                        w.write_all(b"221 au revoir\r\n").unwrap();
                        break;
                    } else {
                        w.write_all(b"250 OK\r\n").unwrap();
                    }
                }
                tx.send((rcpt, data)).unwrap();
            }
        });
        (port, rx)
    }

    fn faux_smtp() -> (u16, std::sync::mpsc::Receiver<(Vec<String>, String)>) {
        faux_smtp_n(1)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn mail_redige_envoye_et_eml() {
        let _env = ENV_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("gl-mails-{}", std::process::id()));
        let (port, recu) = faux_smtp();
        let mut db = Db::memory().unwrap();
        crate::demo::remplit(&mut db);
        for (k, v) in [
            ("dossier_documents", dir.to_string_lossy().to_string()),
            ("modele_facture", String::new()),
            ("modele_facture_acompte", String::new()),
            ("mail_adresse", "location@exemple.org".into()),
            ("mail_nom", "Studio Essai".into()),
            ("mail_copie", "1".into()),
            ("smtp_hote", "127.0.0.1".into()),
            ("smtp_port", port.to_string()),
            ("smtp_securite", "aucune".into()),
        ] {
            db.set_param(k, &v).unwrap();
        }
        db.cree_utilisateur("lecteur", "", "Lecture#2026", Role::Lecture).unwrap();
        db.role = Some(Role::Lecture);
        let etat = Etat::new(db);
        let r = routes(etat.clone());
        let session = |l: &str, m: &str| {
            Request::post("/connexion").header("content-type", "application/x-www-form-urlencoded").body(Body::from(format!("login={l}&mdp={}", m.replace('#', "%23")))).unwrap()
        };
        let ck = |rep: &axum::response::Response| rep.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
        let admin = ck(&r.clone().oneshot(session(crate::demo::LOGIN, crate::demo::MDP)).await.unwrap());
        let lecteur = ck(&r.clone().oneshot(session("lecteur", "Lecture#2026")).await.unwrap());
        let texte = |rep: axum::response::Response| async move { String::from_utf8_lossy(&rep.into_body().collect().await.unwrap().to_bytes()).to_string() };

        // devis brouillon (Festival Exemple, client 13)
        let x = etat.db(None, |db| db.devis_list().unwrap().into_iter().find(|x| x.statut == "brouillon").unwrap());
        let rep = r.clone().oneshot(Request::get(format!("/devis/{}/mail?modele=devis", x.id)).header("cookie", &admin).body(Body::empty()).unwrap()).await.unwrap();
        let t = texte(rep).await;
        assert!(t.contains("paul@festival.example"), "adresse du client proposée");
        assert!(t.contains(&format!("Devis {} — ", x.numero)), "objet rempli depuis le modèle");
        assert!(t.contains("Bonjour Paul Durand"), "repère {{Contact}} remplacé");
        // compte en consultation : pas d'envoi
        let rep = r.clone().oneshot(Request::get(format!("/devis/{}/mail", x.id)).header("cookie", &lecteur).body(Body::empty()).unwrap()).await.unwrap();
        assert!(rep.status().is_redirection() && rep.headers().get(header::LOCATION).unwrap() == "/", "pas d'accès aux mails");

        // envoi SMTP avec le devis en pièce jointe et une copie cachée
        let corps = format!("modele=1&a=paul%40festival.example&cc=&objet=Votre+devis+{}&corps=Bonjour%0D%0A%0D%0AVoici+le+devis.&piece=devis&action=envoyer", x.numero);
        let req = Request::post(format!("/devis/{}/mail", x.id)).header("cookie", &admin).header("content-type", "application/x-www-form-urlencoded").body(Body::from(corps)).unwrap();
        let rep = r.clone().oneshot(req).await.unwrap();
        assert_eq!(rep.status(), StatusCode::SEE_OTHER, "{}", texte(rep).await);
        let (rcpt, data) = recu.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert!(rcpt.iter().any(|a| a.contains("paul@festival.example")));
        assert!(rcpt.iter().any(|a| a.contains("location@exemple.org")), "copie cachée à soi-même : {rcpt:?}");
        assert!(data.contains(&format!("Subject: Votre devis {}", x.numero)));
        assert!(data.contains(&format!("filename=\"Devis {}.pdf\"", x.numero)));
        assert!(!data.contains("Bcc:"));
        let (statut, envois) = etat.db(None, |db| (db.devis_list().unwrap().into_iter().find(|y| y.id == x.id).unwrap().statut, db.envois(Some(x.id)).unwrap()));
        assert_eq!(statut, "envoye", "devis envoyé : le brouillon passe en « Envoyé »");
        assert_eq!(envois.len(), 1);
        assert_eq!(envois[0].mode, "smtp");

        // fichier .eml avec une facture en pièce jointe
        let (y, f) = etat.db(None, |db| {
            let d = crate::metier::Donnees::charge(db).unwrap();
            let f = d.factures.iter().find(|f| f.statut == "emise").unwrap().clone();
            (f.devis_id, f)
        });
        let corps = format!("modele=4&a=client%40exemple.org&cc=autre%40exemple.org&objet=Rappel&corps=Bonjour&piece=facture%3A{}&action=eml", f.id);
        let req = Request::post(format!("/devis/{y}/mail")).header("cookie", &admin).header("content-type", "application/x-www-form-urlencoded").body(Body::from(corps)).unwrap();
        let rep = r.clone().oneshot(req).await.unwrap();
        assert_eq!(rep.headers().get(header::CONTENT_TYPE).unwrap(), "message/rfc822");
        let eml = texte(rep).await;
        assert!(eml.starts_with("X-Unsent: 1\r\n") && eml.contains("Cc: autre@exemple.org"));
        assert!(eml.contains(&format!("Facture {}.pdf", f.numero)), "{eml}");
        assert_eq!(etat.db(None, |db| db.envois(Some(y)).unwrap()[0].mode.clone()), "eml");

        // multipart : pièces cochées + fichiers ajoutés depuis l'ordinateur
        let bd = "----bord";
        let mut corps = Vec::new();
        for (k, v) in [("modele", "4".to_string()), ("a", "client@exemple.org".into()), ("objet", "Plan".into()), ("corps", "Bonjour".into()), ("piece", format!("facture:{}", f.id)), ("action", "eml".into())] {
            corps.extend(format!("--{bd}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
        }
        for (nom, contenu) in [("Plan de salle.pdf", &b"%PDF-1.4 plan"[..]), ("C:\\Users\\x\\règlement.docx", &b"PK docx"[..])] {
            corps.extend(format!("--{bd}\r\nContent-Disposition: form-data; name=\"joint\"; filename=\"{nom}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
            corps.extend(contenu);
            corps.extend(b"\r\n");
        }
        corps.extend(format!("--{bd}--\r\n").as_bytes());
        let req = Request::post(format!("/devis/{y}/mail")).header("cookie", &admin).header("content-type", format!("multipart/form-data; boundary={bd}")).body(Body::from(corps)).unwrap();
        let eml = texte(r.clone().oneshot(req).await.unwrap()).await;
        assert!(eml.contains(&format!("Facture {}.pdf", f.numero)), "{eml}");
        assert!(eml.contains("Plan de salle.pdf") && eml.contains("application/vnd.openxmlformats-officedocument.wordprocessingml.document"), "{eml}");
        assert!(!eml.contains("Users"));
        let j = etat.db(None, |db| db.envois(Some(y)).unwrap()[0].pieces.clone());
        assert!(j.contains("Plan de salle.pdf") && j.contains(".docx"), "{j}");

        // page des champs : convention, factures, mails
        let rep = r.clone().oneshot(Request::get(format!("/champs?devis={y}")).header("cookie", &admin).body(Body::empty()).unwrap()).await.unwrap();
        let t = texte(rep).await;
        assert!(t.contains("«Numero_Facture»") && t.contains("{Validite}") && t.contains("{Signature}") && t.contains("{Dates}"));
        let rep = r.clone().oneshot(Request::get("/champs").header("cookie", &lecteur).body(Body::empty()).unwrap()).await.unwrap();
        assert!(rep.status().is_redirection(), "pas pour la consultation");

        // ressources : fiche technique FR et DE, la version DE part avec un mail en allemand
        let envoi_fichier = |nom: &str, langue: &str, fichier: &str, contenu: &[u8]| {
            let mut corps = Vec::new();
            for (k, v) in [("nom", nom), ("langue", langue)] {
                corps.extend(format!("--{bd}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
            }
            corps.extend(format!("--{bd}\r\nContent-Disposition: form-data; name=\"fichier\"; filename=\"{fichier}\"\r\nContent-Type: application/pdf\r\n\r\n").as_bytes());
            corps.extend(contenu);
            corps.extend(format!("\r\n--{bd}--\r\n").as_bytes());
            Request::post("/parametres/ressources").header("cookie", &admin).header("content-type", format!("multipart/form-data; boundary={bd}")).body(Body::from(corps)).unwrap()
        };
        r.clone().oneshot(envoi_fichier("Fiche technique", "fr", "Fiche technique FR.pdf", b"%PDF fr")).await.unwrap();
        r.clone().oneshot(envoi_fichier("Fiche technique", "de", "Technisches Datenblatt.pdf", b"%PDF de")).await.unwrap();
        let rs = etat.db(None, |db| crate::ressources::liste(db).unwrap());
        assert!(rs.iter().any(|x| x.nom == "Sitzplan") && rs.iter().any(|x| x.nom == "To-do list"), "emplacements proposés");
        assert_eq!(rs.iter().filter(|x| x.a_fichier()).count(), 2);
        let corps = format!("modele=4&langue=de&a=client%40exemple.org&objet=X&corps=Y&piece=res%3AFiche+technique&action=eml");
        let req = Request::post(format!("/devis/{y}/mail")).header("cookie", &admin).header("content-type", "application/x-www-form-urlencoded").body(Body::from(corps)).unwrap();
        let eml = texte(r.clone().oneshot(req).await.unwrap()).await;
        assert!(eml.contains("Technisches Datenblatt.pdf") && !eml.contains("Fiche technique FR.pdf"), "{eml}");
        let (_, _, page) = {
            let rep = r.clone().oneshot(Request::get(format!("/devis/{y}/mail")).header("cookie", &admin).body(Body::empty()).unwrap()).await.unwrap();
            (0, 0, texte(rep).await)
        };
        assert!(page.contains("res:Fiche technique") && page.contains("FR · DE") && !page.contains("res:Sitzplan"));

        // erreur : adresse invalide, le formulaire revient avec le message
        let req = Request::post(format!("/devis/{y}/mail")).header("cookie", &admin).header("content-type", "application/x-www-form-urlencoded").body(Body::from("modele=4&a=pas-une-adresse&objet=X&corps=Y&action=eml")).unwrap();
        let t = texte(r.clone().oneshot(req).await.unwrap()).await;
        assert!(t.contains("Adresse invalide : pas-une-adresse"));

        // page Mails : journal et modèles
        let t = texte(r.clone().oneshot(Request::get("/mails").header("cookie", &admin).body(Body::empty()).unwrap()).await.unwrap()).await;
        assert!(t.contains("Relance de paiement") && t.contains("Zahlungserinnerung") && t.contains("Payment reminder") && t.contains("préparé (.eml)") && t.contains("envoyé"));
        let _ = std::fs::remove_dir_all(dir);
    }
}


#[cfg(test)]
mod tests_mailing {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[tokio::test(flavor = "multi_thread")]
    async fn langues_et_envoi_groupe() {
        let (port, recu) = super::tests_mails::faux_smtp_n(3);
        let mut db = Db::memory().unwrap();
        crate::demo::remplit(&mut db);
        for (k, v) in [
            ("mail_adresse", "location@exemple.org".to_string()),
            ("mail_copie", "0".into()),
            ("smtp_hote", "127.0.0.1".into()),
            ("smtp_port", port.to_string()),
            ("smtp_securite", "aucune".into()),
        ] {
            db.set_param(k, &v).unwrap();
        }
        db.role = Some(Role::Lecture);
        let etat = Etat::new(db);
        let r = routes(etat.clone());
        let req = Request::post("/connexion")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from(format!("login={}&mdp={}", crate::demo::LOGIN, crate::demo::MDP.replace('#', "%23"))))
            .unwrap();
        let rep = r.clone().oneshot(req).await.unwrap();
        let ck = rep.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
        let post = |u: &str, c: &str| Request::post(u).header("cookie", &ck).header("content-type", "application/x-www-form-urlencoded").body(Body::from(c.to_string())).unwrap();
        let get = |u: &str| Request::get(u).header("cookie", &ck).body(Body::empty()).unwrap();
        let texte = |rep: axum::response::Response| async move { String::from_utf8_lossy(&rep.into_body().collect().await.unwrap().to_bytes()).to_string() };

        // langue enregistrée dans le dossier client, gardée par un enregistrement sans langue (import)
        r.clone().oneshot(post("/clients/11", "nom=Ensemble+Vocal+Aurore&contact=Lukas+Berger&email=chor%40aurore.example&langue=de")).await.unwrap();
        r.clone().oneshot(post("/clients/14", "nom=Cin%C3%A9-club+du+Quartier&contact=Anna+Weiss&email=cine%40club.example&langue=en")).await.unwrap();
        etat.db(None, |db| {
            let mut k = db.clients().unwrap().into_iter().find(|k| k.id == 11).unwrap();
            k.langue = String::new();
            db.save_client(&k).unwrap();
        });
        assert_eq!(etat.db(None, |db| db.clients().unwrap().into_iter().find(|k| k.id == 11).unwrap().langue), "de");

        // mail d'un devis : modèle dans la langue du client, puis changement de langue
        let x = etat.db(None, |db| db.devis_list().unwrap().into_iter().find(|x| x.client_id == 11 && x.statut == "accepte").unwrap());
        let t = texte(r.clone().oneshot(get(&format!("/devis/{}/mail?modele=devis", x.id))).await.unwrap()).await;
        assert!(t.contains("Guten Tag Lukas Berger") && t.contains(&format!("Angebot {}", x.numero)), "modèle allemand");
        let t = texte(r.clone().oneshot(get(&format!("/devis/{}/mail?modele=devis&langue=fr", x.id))).await.unwrap()).await;
        assert!(t.contains("Bonjour Lukas Berger"), "version française demandée");
        let t = texte(r.clone().oneshot(get(&format!("/devis/{}/mail?modele=devis&langue=en", x.id))).await.unwrap()).await;
        assert!(t.contains("Dear Lukas Berger"));

        // envoi groupé à trois clients : chacun dans sa langue (l'allemand est vide : repli sur le français)
        let t = texte(r.clone().oneshot(get("/mails/groupe?langue=")).await.unwrap()).await;
        assert!(t.contains("Envoi groupé") && t.contains("chor@aurore.example"));
        let corps = "client=10&client=11&client=14&objet_fr=Nouvelle+saison+%E2%80%94+{Asso}&corps_fr=Bonjour+{Contact}&objet_de=&corps_de=&objet_en=New+season&corps_en=Dear+{Contact}&action=envoyer";
        let rep = r.clone().oneshot(post("/mails/groupe", corps)).await.unwrap();
        assert_eq!(rep.status(), StatusCode::SEE_OTHER);
        let mut messages = vec![];
        for _ in 0..3 {
            messages.push(recu.recv_timeout(std::time::Duration::from_secs(15)).unwrap());
        }
        let pour = |a: &str| messages.iter().find(|(rc, _)| rc.iter().any(|x| x.contains(a))).map(|(_, d)| d.clone()).unwrap();
        assert!(pour("contact@petitpont.example").contains("Bonjour Claire Martin"));
        assert!(pour("chor@aurore.example").contains("Bonjour Lukas Berger"), "allemand vide : français");
        assert!(pour("cine@club.example").contains("Dear Anna Weiss") && pour("cine@club.example").contains("Subject: New season"));
        assert!(messages.iter().all(|(rc, _)| rc.len() == 1), "chacun reçoit son propre mail");
        for _ in 0..50 {
            if etat.mailing.lock().unwrap().as_ref().map(|l| l.fini).unwrap_or(false) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        assert_eq!(etat.mailing.lock().unwrap().as_ref().unwrap().journal.iter().filter(|j| j.2).count(), 3);
        assert_eq!(etat.db(None, |db| db.envois(None).unwrap().iter().filter(|e| e.devis_id.is_none() && e.mode == "smtp").count()), 3);

        // version .eml : une archive avec un fichier par langue, clients en copie cachée
        let corps = "client=10&client=11&client=14&objet_fr=Info&corps_fr=Bonjour+{Contact}&objet_en=Info&corps_en=Dear+{Contact}&action=eml";
        let rep = r.clone().oneshot(post("/mails/groupe", corps)).await.unwrap();
        assert_eq!(rep.headers().get(header::CONTENT_TYPE).unwrap(), "application/zip");
        let octets = rep.into_body().collect().await.unwrap().to_bytes();
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(octets.to_vec())).unwrap();
        assert_eq!(z.len(), 3, "FR, DE, EN");
        let mut en = String::new();
        std::io::Read::read_to_string(&mut z.by_name("Envoi groupé EN.eml").unwrap(), &mut en).unwrap();
        assert!(en.contains("Bcc: cine@club.example") && en.contains("Dear Sir or Madam"));
    }
}

#[cfg(test)]
mod tests_visionneuse {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[tokio::test]
    async fn pdf_affiche_ou_telecharge() {
        let _env = ENV_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("gl-visionneuse-{}", std::process::id()));
        let mut db = Db::memory().unwrap();
        crate::demo::remplit(&mut db);
        db.set_param("dossier_documents", &dir.to_string_lossy()).unwrap();
        db.set_param("modele_facture", "").unwrap();
        db.set_param("modele_facture_acompte", "").unwrap();
        db.role = Some(Role::Lecture);
        let etat = Etat::new(db);
        let r = routes(etat.clone());
        let req = Request::post("/connexion")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from(format!("login={}&mdp={}", crate::demo::LOGIN, crate::demo::MDP.replace('#', "%23"))))
            .unwrap();
        let rep = r.clone().oneshot(req).await.unwrap();
        let ck = rep.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
        let get = |u: String| Request::get(u).header("cookie", &ck).body(Body::empty()).unwrap();
        let fid = etat.db(None, |db| db.factures().unwrap()[0].id);
        let did = etat.db(None, |db| db.devis_list().unwrap()[0].id);
        for (u, inline) in [
            (format!("/factures/{fid}/pdf?voir=1"), true),
            (format!("/factures/{fid}/pdf"), false),
            (format!("/devis/{did}/pdf?voir=1"), true),
        ] {
            let rep = r.clone().oneshot(get(u.clone())).await.unwrap();
            assert_eq!(rep.status(), StatusCode::OK, "{u}");
            let dispo = rep.headers().get(header::CONTENT_DISPOSITION).unwrap().to_str().unwrap().to_string();
            assert_eq!(dispo.starts_with("inline"), inline, "{u} : {dispo}");
            assert!(rep.into_body().collect().await.unwrap().to_bytes().starts_with(b"%PDF"));
        }
        // la page des factures propose la visionneuse
        let t = String::from_utf8_lossy(&r.clone().oneshot(get("/factures".into())).await.unwrap().into_body().collect().await.unwrap().to_bytes()).to_string();
        assert!(t.contains(&format!("data-pdf=\"/factures/{fid}/pdf\"")) && t.contains("<dialog id=\"visionneuse\""));
        let _ = std::fs::remove_dir_all(dir);
    }
}

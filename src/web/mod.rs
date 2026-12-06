//! Serveur web : état partagé, sessions, mise en page commune et routes.

mod clients;
mod connexion;
mod devis;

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
}

pub type App = Arc<Etat>;

impl Etat {
    pub fn new(db: Db) -> App {
        Arc::new(Etat { db: Mutex::new(db), sessions: Mutex::new(HashMap::new()) })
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
        .route("/", get(|| async { Redirect::to("/devis") }))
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
        .route("/devis/{id}/pdf", get(devis::pdf))
        .route("/devis/{id}/statut", post(devis::statut))
        .route("/devis/{id}/supprimer", get(devis::confirme_suppression).post(devis::supprime))
        .with_state(etat)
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

const PAGES: [(&str, &str, &str, bool); 12] = [
    ("tableau", "Tableau de bord", "/", false),
    ("clients", "Dossier clients", "/clients", true),
    ("devis", "Devis", "/devis", true),
    ("factures", "Factures", "", false),
    ("contrats", "Contrats", "", false),
    ("lots", "Créer en lot", "", false),
    ("recettes", "Recettes par année", "", false),
    ("charges", "Charges", "", false),
    ("bilan", "Bilan & prévisionnel", "", false),
    ("tarifs", "Tarifs & motifs", "", false),
    ("parametres", "Paramètres", "", false),
    ("comptes", "Comptes utilisateurs", "", false),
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
        script src="/htmx.min.js" {}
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
                a.marque href="/" {
                    @if logo { img src="/logo" alt=""; } @else { span.pastille {} }
                    span { strong { (etab) } br; small { "Locations · devis · factures" } }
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
                div.compte {
                    a href="/mon-compte" class=[(actif == "mon-compte").then_some("actif")] { (nom) } " · " (c.role().libelle())
                    form method="post" action="/deconnexion" { button.lien type="submit" { "Se déconnecter" } }
                }
            }
            main {
                @if let Some((m, err)) = flash {
                    div class={ "flash " @if err { "erreur" } @else { "ok" } } { (m) }
                }
                (contenu)
            }
        }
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

/// Téléchargement d'un fichier créé (PDF…).
pub fn fichier(chemin: &std::path::Path, type_mime: &'static str) -> Response {
    match std::fs::read(chemin) {
        Ok(octets) => {
            let nom = chemin.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "document".into());
            let ascii: String = nom.chars().map(|c| if c.is_ascii_alphanumeric() || " .-_".contains(c) { c } else { '_' }).collect();
            let encode: String = nom
                .bytes()
                .map(|b| if b.is_ascii_alphanumeric() || b".-_".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
                .collect();
            let dispo = format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{encode}");
            (
                [(header::CONTENT_TYPE, HeaderValue::from_static(type_mime)), (header::CONTENT_DISPOSITION, HeaderValue::from_str(&dispo).unwrap_or(HeaderValue::from_static("attachment")))],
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
        let base = "id=0&client_id=12&date_devis=2026-12-06&version=1&motif=102&studio=2&foyer=0&reunion=0&technicien=0&surtaxe=0&remise=0&statut=accepte&jour=2027-02-10";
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
        assert_eq!(x.numero, "SMJB-1-46362-12");
        assert_eq!(x.total, 2200.0 + 600.5);
        assert!(x.date_signature.is_some(), "accepté : signature datée du jour");
        // PDF téléchargé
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

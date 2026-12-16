//! Connexion, création du premier administrateur, déconnexion, « Mon compte ».

use super::{cookie, page, page_seule, titre, App, Connecte, COOKIE};
use crate::comptes::{Role, MDP_MIN};
use crate::metier;
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use maud::{html, Markup};
use serde::Deserialize;

#[derive(Deserialize, Default)]
pub struct Motif {
    verrou: Option<String>,
    desactive: Option<String>,
    sortie: Option<String>,
}

#[derive(Deserialize, Default)]
pub struct FormConnexion {
    #[serde(default)]
    login: String,
    #[serde(default)]
    nom: String,
    #[serde(default)]
    mdp: String,
    #[serde(default)]
    mdp2: String,
}

fn ecran(etat: &App, f: &FormConnexion, erreur: Option<(&str, bool)>) -> Markup {
    let (premier, etab, logo) = etat.db(None, |db| {
        let p = metier::charge_params(db);
        (db.nb_utilisateurs() == 0, metier::etablissement(&p), metier::logo_chemin(&p, "logo").is_some())
    });
    page_seule(
        "Connexion",
        html! {
            form.carte.connexion method="post" action="/connexion" {
                @if logo {
                    div.marque.logo-seul { img src="/logo" alt=(etab); }
                } @else {
                    div.marque { span.pastille {} h1 { (etab) } }
                }
                @if premier {
                    h2 { "Première utilisation : créez le compte administrateur" }
                    p.aide { "Il pourra ensuite créer les autres comptes et choisir leurs droits." }
                } @else {
                    h2 { "Connexion" }
                }
                label { "Identifiant" input name="login" value=(f.login) autocomplete="username" required autofocus; }
                @if premier {
                    label { "Nom affiché (facultatif)" input name="nom" value=(f.nom); }
                }
                label { "Mot de passe" input type="password" name="mdp" autocomplete=(if premier { "new-password" } else { "current-password" }) required; }
                @if premier {
                    label { "Confirmer le mot de passe" input type="password" name="mdp2" autocomplete="new-password" required; }
                    p.aide { "Au moins " (MDP_MIN) " caractères, avec lettres et chiffres." }
                }
                button.principal type="submit" { @if premier { "Créer le compte et entrer" } @else { "Se connecter" } }
                @if let Some((m, grave)) = erreur {
                    p class={ "message " @if grave { "rouge" } @else { "gris" } } { (m) }
                }
            }
        },
    )
}

pub async fn ecran_connexion(State(etat): State<App>, Query(q): Query<Motif>) -> Markup {
    let msg = if q.verrou.is_some() {
        Some(("Session verrouillée après une période sans activité. Reconnectez-vous.", false))
    } else if q.desactive.is_some() {
        Some(("Ce compte a été désactivé ou supprimé.", true))
    } else if q.sortie.is_some() {
        Some(("Vous êtes déconnecté.", false))
    } else {
        None
    };
    ecran(&etat, &FormConnexion::default(), msg)
}

pub async fn valide(State(etat): State<App>, headers: HeaderMap, Form(f): Form<FormConnexion>) -> Response {
    let r = etat.db(None, |db| {
        if db.nb_utilisateurs() == 0 {
            if f.mdp != f.mdp2 {
                return Err("Les deux mots de passe ne sont pas identiques.".to_string());
            }
            db.cree_utilisateur(&f.login, &f.nom, &f.mdp, Role::Admin).and_then(|_| db.connexion(&f.login, &f.mdp))
        } else {
            db.connexion(&f.login, &f.mdp)
        }
    });
    match r {
        Ok(u) => {
            let token = etat.ouvre_session(u);
            let secure = if super::derriere_https(&headers) { "; Secure" } else { "" };
            let c = format!("{COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict{secure}");
            ([(header::SET_COOKIE, c)], Redirect::to("/")).into_response()
        }
        Err(e) => {
            let f = FormConnexion { login: f.login, nom: f.nom, ..Default::default() };
            ecran(&etat, &f, Some((&e, true))).into_response()
        }
    }
}

pub async fn deconnexion(State(etat): State<App>, headers: HeaderMap) -> Response {
    if let Some(t) = cookie(&headers) {
        etat.ferme_session(&t);
    }
    let c = format!("{COOKIE}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0");
    ([(header::SET_COOKIE, c)], Redirect::to("/connexion?sortie=1")).into_response()
}

fn ecran_compte(etat: &App, c: &Connecte, erreur: Option<&str>) -> Markup {
    page(
        etat,
        c,
        "mon-compte",
        "Mon compte",
        html! {
            (titre("Mon compte", ""))
            div.carte.etroit {
                p { "Identifiant : " strong { (c.user.login) } " · Rôle : " strong { (c.role().libelle()) } " (" (c.role().description()) ")" }
                h3 { "Changer mon mot de passe" }
                form method="post" action="/mon-compte" {
                    label { "Mot de passe actuel" input type="password" name="ancien" autocomplete="current-password" required; }
                    label { "Nouveau mot de passe" input type="password" name="mdp" autocomplete="new-password" required; }
                    label { "Confirmer" input type="password" name="mdp2" autocomplete="new-password" required; }
                    p.aide { "Au moins " (MDP_MIN) " caractères, avec lettres et chiffres." }
                    @if let Some(e) = erreur { p.message.rouge { (e) } }
                    button.principal type="submit" { "Enregistrer le nouveau mot de passe" }
                }
            }
        },
    )
}

pub async fn mon_compte(State(etat): State<App>, c: Connecte) -> Markup {
    ecran_compte(&etat, &c, None)
}

#[derive(Deserialize)]
pub struct FormMdp {
    ancien: String,
    mdp: String,
    mdp2: String,
}

pub async fn change_mdp(State(etat): State<App>, c: Connecte, Form(f): Form<FormMdp>) -> Response {
    let r = if f.mdp != f.mdp2 {
        Err("Les deux mots de passe ne sont pas identiques.".to_string())
    } else {
        etat.db(Some(c.role()), |db| db.change_mdp(c.user.id, Some(&f.ancien), &f.mdp))
    };
    match r {
        Ok(()) => {
            // ses autres sessions (autre ordinateur, téléphone…) sont fermées ; celle-ci reste ouverte
            etat.ferme_sessions_de(c.user.id, Some(&c.token));
            etat.flash(&c.token, "Mot de passe changé. Vos autres sessions ont été fermées.", false);
            Redirect::to("/mon-compte").into_response()
        }
        Err(e) => ecran_compte(&etat, &c, Some(&e)).into_response(),
    }
}

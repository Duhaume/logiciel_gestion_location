//! Dossier clients : liste avec recherche, fiche, création, modification, suppression.

use super::{non_trouve, page, titre, App, Connecte};
use crate::db::Client;
use crate::docx;
use crate::metier::Donnees;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use maud::{html, Markup};
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Deserialize, Default)]
pub struct Recherche {
    #[serde(default)]
    q: String,
}

pub async fn liste(State(etat): State<App>, c: Connecte, Query(r): Query<Recherche>) -> Response {
    let d = match etat.db(Some(c.role()), |db| Donnees::charge(db)) {
        Ok(d) => d,
        Err(e) => return super::erreur(&etat, &c, "clients", &e),
    };
    let q = docx::norm(&r.q);
    let list: Vec<&Client> = d
        .clients
        .iter()
        .filter(|cl| q.is_empty() || docx::norm(&format!("{} {} {} {} {}", cl.id, cl.nom, cl.contact, cl.email, cl.ville)).contains(&q))
        .collect();
    let nb: HashMap<i64, usize> = d.devis.iter().fold(HashMap::new(), |mut m, x| {
        *m.entry(x.client_id).or_default() += 1;
        m
    });
    page(
        &etat,
        &c,
        "clients",
        "Clients",
        html! {
            (titre("Dossier clients", "Associations, entreprises et contacts."))
            div.barre {
                input type="search" name="q" value=(r.q) placeholder="Rechercher un nom, un contact, une ville…"
                    hx-get="/clients" hx-trigger="input changed delay:250ms, search" hx-target="#liste" hx-select="#liste" hx-swap="outerHTML" hx-replace-url="true" autofocus;
                @if c.peut_ecrire() { a.bouton.principal href="/clients/nouveau" { "+ Nouveau client" } }
            }
            div #liste {
                p.gris { (list.len()) " client(s)" }
                table {
                    thead { tr { th.num { "N°" } th { "Association / entreprise" } th { "Contact" } th { "Email" } th { "Téléphone" } th { "Ville" } th { "Langue" } th.num { "Devis" } } }
                    tbody {
                        @for cl in &list {
                            tr.cliquable onclick={ "location.href='/clients/" (cl.id) "'" } {
                                td.num { (cl.id) }
                                td { a href={ "/clients/" (cl.id) } { (cl.nom) } }
                                td { (cl.contact) }
                                td { (cl.email) }
                                td { (cl.telephone) }
                                td { (cl.ville) " " (cl.pays) }
                                td { span.langue { (cl.langue().to_uppercase()) } }
                                td.num { (nb.get(&cl.id).copied().unwrap_or(0)) }
                            }
                        }
                    }
                }
            }
        },
    )
    .into_response()
}

fn formulaire(etat: &App, c: &Connecte, cl: &Client, prochain: i64, nb_devis: usize, erreur: Option<&str>) -> Markup {
    let titre_page = if cl.id == 0 { format!("Nouveau client (N° {prochain})") } else { format!("Client N° {} — {}", cl.id, cl.nom) };
    let lecture = !c.peut_ecrire();
    page(
        etat,
        c,
        "clients",
        &titre_page,
        html! {
            p { a href="/clients" { "← Liste des clients" } }
            h1 { (titre_page) }
            @if let Some(e) = erreur { div.flash.erreur { (e) } }
            form.carte method="post" action={ "/clients/" (cl.id) } {
                fieldset disabled[lecture] {
                    h3 { "Organisation" }
                    div.grille2 {
                        label { "Association / entreprise *" input name="nom" value=(cl.nom) required placeholder="ex. Compagnie du Petit Pont"; }
                        label { "Personne de contact" input name="contact" value=(cl.contact) placeholder="Prénom Nom"; }
                    }
                    h3 { "Coordonnées" }
                    div.grille2 {
                        label { "Email" input type="email" name="email" value=(cl.email) placeholder="nom@exemple.org"; }
                        label { "Téléphone" input type="tel" name="telephone" value=(cl.telephone) placeholder="+43 …"; }
                    }
                    h3 { "Adresse" }
                    label { "Rue et numéro" input name="adresse" value=(cl.adresse); }
                    div.grille3 {
                        label { "Code postal" input name="code_postal" value=(cl.code_postal); }
                        label { "Ville" input name="ville" value=(cl.ville); }
                        label { "Pays" input name="pays" value=(cl.pays) placeholder="AT"; }
                    }
                    h3 { "Langue des mails" }
                    div.barre {
                        @for (code, libelle) in crate::db::LANGUES {
                            label.case { input type="radio" name="langue" value=(code) checked[cl.langue() == code]; (libelle) }
                        }
                    }
                    h3 { "Notes" }
                    label { "Détail (activité, remarques…)" textarea name="notes" rows="3" { (cl.notes) } }
                }
                @if nb_devis > 0 { p.gris { (nb_devis) " devis pour ce client" } }
                div.actions {
                    @if !lecture { button.principal type="submit" { "Enregistrer" } }
                    @if cl.id != 0 && !lecture { a.bouton href={ "/devis/nouveau?client=" (cl.id) } { "Nouveau devis pour ce client" } }
                    a.bouton href="/clients" { "Fermer" }
                }
            }
            @if cl.id != 0 && !lecture {
                form method="post" action={ "/clients/" (cl.id) "/supprimer" } onsubmit={ "return confirm('Supprimer le client « " (cl.nom.replace('\'', "’")) " » ?')" } {
                    button.danger type="submit" { "Supprimer ce client" }
                }
            }
        },
    )
}

pub async fn nouveau(State(etat): State<App>, c: Connecte) -> Markup {
    let prochain = etat.db(None, |db| db.next_client_id());
    formulaire(&etat, &c, &Client::default(), prochain, 0, None)
}

pub async fn fiche(State(etat): State<App>, c: Connecte, Path(id): Path<i64>) -> Response {
    let r = etat.db(Some(c.role()), |db| -> Result<_, String> { Ok((db.clients()?, db.devis_list()?)) });
    match r {
        Ok((clients, devis)) => match clients.into_iter().find(|x| x.id == id) {
            Some(cl) => {
                let nb = devis.iter().filter(|x| x.client_id == id).count();
                formulaire(&etat, &c, &cl, 0, nb, None).into_response()
            }
            None => non_trouve(&etat, &c, "clients"),
        },
        Err(e) => super::erreur(&etat, &c, "clients", &e),
    }
}

#[derive(Deserialize)]
pub struct FormClient {
    nom: String,
    #[serde(default)]
    contact: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    telephone: String,
    #[serde(default)]
    adresse: String,
    #[serde(default)]
    code_postal: String,
    #[serde(default)]
    ville: String,
    #[serde(default)]
    pays: String,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    langue: String,
}

pub async fn enregistre(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, Form(f): Form<FormClient>) -> Response {
    let cl = Client {
        id,
        nom: f.nom.trim().into(),
        contact: f.contact.trim().into(),
        email: f.email.trim().into(),
        telephone: f.telephone.trim().into(),
        adresse: f.adresse.trim().into(),
        code_postal: f.code_postal.trim().into(),
        ville: f.ville.trim().into(),
        pays: f.pays.trim().into(),
        notes: f.notes,
        langue: if ["fr", "de", "en"].contains(&f.langue.as_str()) { f.langue.clone() } else { "fr".into() },
    };
    let r = if cl.nom.is_empty() {
        Err("Le nom de l'association / entreprise est obligatoire.".to_string())
    } else if !cl.email.is_empty() && !cl.email.contains('@') {
        Err("L'adresse email ne semble pas valide.".to_string())
    } else {
        etat.db(Some(c.role()), |db| db.save_client(&cl))
    };
    match r {
        Ok(nid) => {
            etat.flash(&c.token, format!("Client N° {nid} enregistré."), false);
            Redirect::to(&format!("/clients/{nid}")).into_response()
        }
        Err(e) => {
            let prochain = etat.db(None, |db| db.next_client_id());
            formulaire(&etat, &c, &cl, prochain, 0, Some(&e)).into_response()
        }
    }
}

pub async fn supprime(State(etat): State<App>, c: Connecte, Path(id): Path<i64>) -> Response {
    match etat.db(Some(c.role()), |db| db.delete_client(id)) {
        Ok(()) => {
            etat.flash(&c.token, "Client supprimé.", false);
            Redirect::to("/clients").into_response()
        }
        Err(e) => {
            etat.flash(&c.token, e, true);
            Redirect::to(&format!("/clients/{id}")).into_response()
        }
    }
}

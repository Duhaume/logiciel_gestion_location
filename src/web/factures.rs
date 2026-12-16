//! Factures : liste et encaissements, création depuis un devis, Word / PDF, renvoi d'un Word modifié.

use super::{euros, fichier, lit_envoi, non_trouve, page, telechargement, titre, App, Connecte};
use crate::db::Facture;
use crate::documents::{self, ressemble_docx};
use crate::metier::{genre_facture, statut_facture, Donnees};
use crate::pricing;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use maud::html;
use serde::Deserialize;

fn charge(etat: &App, c: &Connecte) -> Result<Donnees, Response> {
    etat.db(Some(c.role()), |db| Donnees::charge(db)).map_err(|e| super::erreur(etat, c, "factures", &e))
}

#[derive(Deserialize, Default)]
pub struct Filtre {
    filtre: Option<String>,
    dl: Option<String>,
}

pub async fn liste(State(etat): State<App>, c: Connecte, Query(q): Query<Filtre>) -> Response {
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let filtre = q.filtre.clone().unwrap_or_default();
    let total: f64 = d.factures.iter().filter(|f| f.statut != "annulee").map(|f| f.montant).sum();
    let paye: f64 = d.factures.iter().filter(|f| f.statut == "payee").map(|f| f.montant).sum();
    let list: Vec<&Facture> = d.factures.iter().filter(|f| filtre.is_empty() || f.statut == filtre).collect();
    let ecrire = c.peut_ecrire();
    let modele_nom = |k: &str| {
        let v = d.p(k);
        std::path::Path::new(&v).file_name().map(|f| f.to_string_lossy().to_string()).filter(|_| !v.is_empty())
    };
    page(
        &etat,
        &c,
        "factures",
        "Factures",
        html! {
            (titre("Factures", "Acomptes, soldes et encaissements. Une facture se crée depuis la fiche d'un devis."))
            @if c.role() == crate::comptes::Role::Admin {
                p { a.bouton.petit href="/factures/modele" { "✎ Modèle de facture (texte / Markdown)" } }
            }
            (telechargement(q.dl.as_deref()))
            div.cartes {
                div.chiffre { small { "Facturé" } strong.rouge { (euros(total)) } }
                div.chiffre { small { "Encaissé" } strong.vert { (euros(paye)) } }
                div.chiffre { small { "À encaisser" } strong.orange { (euros(total - paye)) } }
            }
            nav.onglets {
                @for (k, t) in [("", "Toutes"), ("emise", "À encaisser"), ("payee", "Payées"), ("annulee", "Annulées")] {
                    a href={ "/factures?filtre=" (k) } class=[(filtre == k).then_some("actif")] { (t) }
                }
            }
            @if list.is_empty() { p.gris { "Aucune facture." } } @else {
            table {
                thead { tr { th { "N° facture" } th title="Référence interne (n° de titre…), non imprimée sur la facture" { "TIT (interne)" } th { "Date" } th { "Type" } th { "Devis" } th { "Client" } th.num { "Montant" } th { "Échéance" } th { "Statut" } th { "Actions" } } }
                tbody {
                    @for f in &list {
                        @let x = d.devis_by_id(f.devis_id);
                        @let (st, cl) = statut_facture(&f.statut);
                        @let retard = f.statut == "emise" && f.echeance < d.today;
                        tr {
                            td.mono { (f.numero) }
                            td {
                                @if ecrire {
                                    form.titre method="post" action={ "/factures/" (f.id) "/titre" } {
                                        input name="titre" value=(f.titre) placeholder="TIT …" size="10" onchange="this.form.submit()" title="Référence interne, non imprimée — Entrée pour enregistrer";
                                    }
                                } @else { span.mono { (f.titre) } }
                            }
                            td { (pricing::date_fr(f.date_facture)) }
                            td { (genre_facture(&f.genre)) }
                            td { @if let Some(x) = x { a.mono href={ "/devis/" (x.id) } { (x.numero) } } }
                            td { (x.map(|x| d.client_nom(x.client_id)).unwrap_or_default()) }
                            td.num { (euros(f.montant)) }
                            td class=[retard.then_some("rouge")] { (pricing::date_fr(f.echeance)) }
                            td { span class={ "statut " (cl) } { (st) @if f.statut == "payee" { " " (f.date_paiement.map(pricing::date_fr).unwrap_or_default()) } } }
                            td { div.actions-ligne {
                                (super::bouton_voir(&format!("/factures/{}/pdf", f.id), &format!("Facture {}", f.numero), "petit"))
                                a.bouton.petit href={ "/factures/" (f.id) "/pdf" } title="Télécharger le PDF (refait si le Word a été modifié)" { "PDF" }
                                a.bouton.petit href={ "/factures/" (f.id) "/word" } title="Télécharger le Word pour le modifier" { "Word" }
                                @if c.peut_envoyer_word() && f.statut != "annulee" {
                                    details.envoi {
                                        summary.bouton.petit title="Renvoyer le Word modifié" { "↑" }
                                        form method="post" action={ "/factures/" (f.id) "/word" } enctype="multipart/form-data" {
                                            input type="file" name="fichier" accept=".docx" required;
                                            button.principal.petit type="submit" { "Remplacer le Word" }
                                        }
                                    }
                                }
                                @if ecrire {
                                    @if f.statut == "emise" { (statut_bouton(f.id, "payee", "✔ Payée", "petit", None)) }
                                    @if f.statut == "payee" { (statut_bouton(f.id, "emise", "Non payée", "petit", None)) }
                                    @if f.statut != "annulee" {
                                        (statut_bouton(f.id, "annulee", "Annuler", "petit danger", Some(&format!("Annuler la facture {} ({}) ?", f.numero, genre_facture(&f.genre).to_lowercase()))))
                                    }
                                }
                            } }
                        }
                    }
                }
            }
            }
            div.carte.modeles {
                h3 { "Modèles Word des factures" }
                p.gris { "Sans modèle, la facture est créée directement en PDF"
                    @if c.role() == crate::comptes::Role::Admin { ", avec la " a href="/mise-en-page" { "mise en page des documents" } }
                    "." }
                @for (cle, libelle) in [("modele_facture_acompte", "Facture d'acompte"), ("modele_facture", "Facture de solde / totale")] {
                    div.ligne-modele {
                        span { strong { (libelle) " : " } (modele_nom(cle).unwrap_or_else(|| "aucun".into())) }
                        @if c.peut_envoyer_word() {
                            form method="post" action={ "/modeles/" (cle) } enctype="multipart/form-data" {
                                input type="hidden" name="retour" value="/factures";
                                input type="file" name="fichier" accept=".docx,.doc" required;
                                button.petit type="submit" { "Envoyer un modèle" }
                            }
                        }
                    }
                }
            }
        },
    )
    .into_response()
}

fn statut_bouton(id: i64, statut: &str, texte: &str, classe: &str, conf: Option<&str>) -> maud::Markup {
    let conf = conf.map(|q| format!("return confirm('{}')", q.replace('\'', "’")));
    html! {
        form.en-ligne method="post" action={ "/factures/" (id) "/statut" } onsubmit=[conf] {
            input type="hidden" name="statut" value=(statut);
            button type="submit" class=(classe) { (texte) }
        }
    }
}

#[derive(Deserialize)]
pub struct FormGenre {
    genre: String,
    /// « 1 » : facture déjà payée (mention PAYÉE)
    #[serde(default)]
    payee: String,
    #[serde(default)]
    date_paiement: String,
    /// « word » ou « logiciel » ; absent : réglage de la Mise en page
    #[serde(default)]
    format: String,
}

/// Crée une facture depuis un devis, puis ses fichiers (Word + PDF) ; le PDF est téléchargé.
pub async fn cree(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, Form(g): Form<FormGenre>) -> Response {
    let r = etat.db(Some(c.role()), |db| -> Result<Facture, String> {
        let d = Donnees::charge(db)?;
        let x = d.devis_by_id(id).ok_or("Ce devis n'existe plus.")?;
        let paye_le = (g.payee == "1").then(|| chrono::NaiveDate::parse_from_str(g.date_paiement.trim(), "%Y-%m-%d").unwrap_or(d.today));
        documents::enregistre_facture_opt(db, &d, x, &g.genre, paye_le)
    });
    let f = match r {
        Ok(f) => f,
        Err(e) => {
            etat.flash(&c.token, e, true);
            return Redirect::to(&format!("/devis/{id}")).into_response();
        }
    };
    // fichiers : hors verrou de la base (LibreOffice peut prendre quelques secondes)
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let mut msg = format!("Facture {} créée ({}{}).", f.numero, euros(f.montant), if f.statut == "payee" { ", payée" } else { "" });
    let mut erreur = false;
    let choix = match g.format.as_str() {
        "word" => Some(true),
        "logiciel" => Some(false),
        _ => None,
    };
    match documents::fichiers_facture_choix(&d, &f, choix) {
        Ok((word, pdf, notes)) => {
            let w = word.map(|w| w.to_string_lossy().to_string());
            let _ = etat.db(Some(c.role()), |db| db.set_facture_fichiers(f.id, w.as_deref(), Some(&pdf.to_string_lossy())));
            for n in notes {
                msg.push_str(&format!(" {n}"));
            }
        }
        Err(e) => {
            msg.push_str(&format!(" Fichiers non créés : {e}"));
            erreur = true;
        }
    }
    etat.flash(&c.token, msg, erreur);
    let dl = if erreur { String::new() } else { format!("?dl=/factures/{}/pdf", f.id) };
    Redirect::to(&format!("/devis/{id}{dl}")).into_response()
}

#[derive(Deserialize)]
pub struct FormTitre {
    #[serde(default)]
    titre: String,
}

/// Référence interne (n° de titre TIT…) : simple indication, non imprimée sur la facture.
pub async fn reference_tit(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, headers: axum::http::HeaderMap, Form(f): Form<FormTitre>) -> Response {
    match etat.db(Some(c.role()), |db| db.set_facture_titre(id, &f.titre)) {
        Ok(()) => etat.flash(&c.token, if f.titre.trim().is_empty() { "Référence TIT effacée.".to_string() } else { format!("Référence « {} » enregistrée.", f.titre.trim()) }, false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    // retour à la page d'où vient la saisie (liste des factures ou fiche du devis)
    let retour = headers.get(axum::http::header::REFERER).and_then(|v| v.to_str().ok()).and_then(|r| r.find("/factures").or_else(|| r.find("/devis/")).map(|i| r[i..].to_string()));
    Redirect::to(retour.as_deref().unwrap_or("/factures")).into_response()
}

fn trouve(d: &Donnees, id: i64) -> Option<Facture> {
    d.factures.iter().find(|f| f.id == id).cloned()
}

/// PDF de la facture : refait si le Word a été modifié depuis, créé s'il n'existe pas encore.
pub async fn pdf(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, Query(v): Query<super::Vue>) -> Response {
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let Some(f) = trouve(&d, id) else { return non_trouve(&etat, &c, "factures") };
    let chemin = match documents::pdf_a_jour(f.docx.as_deref(), f.pdf.as_deref()) {
        Ok(Some(p)) => Ok(p),
        Ok(None) => documents::fichiers_facture(&d, &f).map(|(w, p, _)| {
            let w = w.map(|w| w.to_string_lossy().to_string());
            let _ = etat.db(None, |db| db.set_facture_fichiers(f.id, w.as_deref(), None));
            p
        }),
        Err(e) => Err(format!("Le Word a été modifié mais le PDF n'a pas pu être refait : {e}")),
    };
    match chemin {
        Ok(p) => {
            let _ = etat.db(None, |db| db.set_facture_fichiers(f.id, None, Some(&p.to_string_lossy())));
            super::fichier_mode(&p, "application/pdf", v.en_ligne())
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

/// Word de la facture (créé depuis le modèle s'il n'existe pas encore).
pub async fn word(State(etat): State<App>, c: Connecte, Path(id): Path<i64>) -> Response {
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let Some(f) = trouve(&d, id) else { return non_trouve(&etat, &c, "factures") };
    if let Some(p) = f.docx.as_ref().map(std::path::PathBuf::from).filter(|p| p.exists()) {
        return fichier(&p, "application/octet-stream");
    }
    match documents::export_facture_word(&d, &f) {
        Ok(Some(p)) => {
            let _ = etat.db(None, |db| db.set_facture_fichiers(f.id, Some(&p.to_string_lossy()), None));
            fichier(&p, "application/octet-stream")
        }
        Ok(None) => {
            etat.flash(&c.token, "Pas de modèle Word de facture : envoyez-en un en bas de la page Factures.", true);
            Redirect::to("/factures").into_response()
        }
        Err(e) => {
            etat.flash(&c.token, e, true);
            Redirect::to("/factures").into_response()
        }
    }
}

/// Remplace le Word d'une facture par la version modifiée envoyée ; le PDF sera refait à la prochaine ouverture.
pub async fn remplace_word(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, m: Multipart) -> Response {
    let r = async {
        if !c.peut_envoyer_word() {
            return Err("Envoi de fichiers Word réservé aux administrateurs.".to_string());
        }
        let (_, f) = lit_envoi(m).await?;
        let (_, octets) = f.ok_or("Choisissez le fichier Word modifié.")?;
        if !ressemble_docx(&octets) {
            return Err("Ce fichier n'est pas un document Word .docx.".into());
        }
        let d = etat.db(Some(c.role()), |db| Donnees::charge(db))?;
        let fa = trouve(&d, id).ok_or("Cette facture n'existe plus.")?;
        let x = d.devis_by_id(fa.devis_id).ok_or("devis introuvable")?;
        let cible = fa.docx.clone().map(std::path::PathBuf::from).unwrap_or_else(|| {
            documents::dossier_location(&d, x).join(format!("{}.docx", documents::nom_facture(&d, &fa)))
        });
        if let Some(p) = cible.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        std::fs::write(&cible, &octets).map_err(|e| format!("Fichier non enregistré : {e}"))?;
        etat.db(Some(c.role()), |db| db.set_facture_fichiers(id, Some(&cible.to_string_lossy()), None))?;
        Ok(format!("Word de la facture {} remplacé : le PDF sera refait à sa prochaine ouverture.", fa.numero))
    }
    .await;
    match r {
        Ok(m) => etat.flash(&c.token, m, false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to("/factures").into_response()
}

#[derive(Deserialize)]
pub struct FormStatut {
    statut: String,
    #[serde(default)]
    retour: String,
}

pub async fn statut(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, Form(f): Form<FormStatut>) -> Response {
    let r = etat.db(Some(c.role()), |db| -> Result<String, String> {
        let d = Donnees::charge(db)?;
        let fa = trouve(&d, id).ok_or("Cette facture n'existe plus.")?;
        match f.statut.as_str() {
            "payee" => db.set_facture_statut(id, "payee", Some(d.today)).map(|_| format!("Facture {} marquée payée.", fa.numero)),
            "emise" => db.set_facture_statut(id, "emise", None).map(|_| format!("Facture {} : à encaisser.", fa.numero)),
            "annulee" => db.set_facture_statut(id, "annulee", None).map(|_| format!("Facture {} annulée.", fa.numero)),
            _ => Err("Statut inconnu.".into()),
        }
    });
    match r {
        Ok(m) => etat.flash(&c.token, m, false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    let retour = if f.retour.starts_with("/devis/") { f.retour } else { "/factures".into() };
    Redirect::to(&retour).into_response()
}

/// Document d'archive (historique) relié à un devis.
pub async fn document(State(etat): State<App>, c: Connecte, Path(id): Path<i64>) -> Response {
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    match d.documents.iter().find(|x| x.id == id) {
        Some(doc) => fichier(std::path::Path::new(&doc.fichier), "application/octet-stream"),
        None => non_trouve(&etat, &c, "devis"),
    }
}

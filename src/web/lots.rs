//! Créer en lot : contrats et factures (Word + PDF) pour plusieurs devis d'un coup.
//! Le travail tourne en arrière-plan ; la page suit l'avancement toutes les secondes.

use super::{euros, page, titre, App, Connecte};
use crate::comptes::Role;
use crate::db::{Contrat, Devis};
use crate::documents;
use crate::metier::{genre_facture, page_permise, statut_devis, Donnees};
use crate::pricing;
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use maud::{html, Markup};
use serde::Deserialize;

/// Création en lot (en cours ou terminée).
pub struct Lot {
    pub par: String,
    pub total: usize,
    pub fait: usize,
    /// (n° devis, client, réussi, message)
    pub journal: Vec<(String, String, bool, String)>,
    pub arret: bool,
    pub fini: bool,
}

#[derive(Deserialize, Default)]
pub struct Filtres {
    /// « tous », « avenir », ou une année
    periode: Option<String>,
    /// présent quand le formulaire de filtres a été envoyé (les cases décochées ne sont pas transmises)
    f: Option<String>,
    acceptes: Option<String>,
    sans_contrat: Option<String>,
    sans_facture: Option<String>,
}

fn devis_du_lot<'a>(d: &'a Donnees, f: &Filtres) -> Vec<&'a Devis> {
    let today = d.today;
    let periode = f.periode.clone().unwrap_or_else(|| "avenir".into());
    let acceptes = f.f.is_none() || f.acceptes.is_some();
    let mut v: Vec<&Devis> = d
        .devis
        .iter()
        .filter(|x| !acceptes || x.statut == "accepte")
        .filter(|x| x.statut != "annule" && x.statut != "refuse")
        .filter(|x| match periode.as_str() {
            "avenir" => x.dernier_jour().unwrap_or(x.date_devis) >= today,
            "tous" => true,
            a => a.parse::<i32>().map(|a| x.exercice() == a).unwrap_or(true),
        })
        .filter(|x| f.sans_contrat.is_none() || !d.contrats.iter().any(|k| k.devis_id == x.id))
        .filter(|x| f.sans_facture.is_none() || d.facture_sum(x.id, None) < 0.01)
        .collect();
    v.sort_by_key(|x| (x.premier_jour().unwrap_or(x.date_devis), x.numero.clone()));
    v
}

fn refuse(etat: &App, c: &Connecte) -> Option<Response> {
    (!page_permise(c.role(), "lots")).then(|| super::erreur(etat, c, "lots", "Votre compte est en consultation seule : création en lot impossible."))
}

/// État du lot (fragment rechargé toutes les secondes tant que le lot tourne).
fn etat_lot(etat: &App) -> Markup {
    let g = etat.lot.lock().unwrap_or_else(|e| e.into_inner());
    let Some(l) = g.as_ref() else { return html! { div #lot-etat {} } };
    let reussis = l.journal.iter().filter(|j| j.2).count();
    let echecs = l.journal.len() - reussis;
    html! {
        div #lot-etat.carte hx-get=[(!l.fini).then_some("/lots/etat")] hx-trigger=[(!l.fini).then_some("every 1s")] hx-swap="outerHTML" {
            h3 {
                @if l.fini { "Résultat" } @else { "Création en cours…" }
                span.gris { " " (l.fait) " / " (l.total) " devis · lancé par " (l.par) }
            }
            progress max=(l.total.max(1)) value=(l.fait) {}
            @if l.fini {
                p class=(if echecs > 0 { "orange" } else { "vert" }) {
                    @if l.arret { "Arrêté. " } (reussis) " document(s) créé(s), " (echecs) " non créé(s)."
                }
                p { a href="/contrats" { "Voir les contrats" } " · " a href="/factures" { "Voir les factures" } }
            } @else {
                form.en-ligne method="post" action="/lots/arreter" { button.petit.danger type="submit" { "Arrêter" } }
            }
            ul.journal {
                @for (num, client, ok, m) in l.journal.iter().rev() {
                    li class=(if *ok { "vert" } else { "orange" }) { (if *ok { "✔ " } else { "⚠ " }) span.mono { (num) } " " strong { (client) } " — " span.gris { (m) } }
                }
            }
        }
    }
}

pub async fn etat(State(etat): State<App>, _c: Connecte) -> Markup {
    etat_lot(&etat)
}

pub async fn ecran(State(etat): State<App>, c: Connecte, Query(f): Query<Filtres>) -> Response {
    if let Some(r) = refuse(&etat, &c) {
        return r;
    }
    let d = match etat.db(Some(c.role()), |db| Donnees::charge(db)) {
        Ok(d) => d,
        Err(e) => return super::erreur(&etat, &c, "lots", &e),
    };
    let liste = devis_du_lot(&d, &f);
    let periode = f.periode.clone().unwrap_or_else(|| "avenir".into());
    let acceptes = f.f.is_none() || f.acceptes.is_some();
    let en_cours = etat.lot.lock().map(|g| g.as_ref().map(|l| !l.fini).unwrap_or(false)).unwrap_or(false);
    page(
        &etat,
        &c,
        "lots",
        "Créer en lot",
        html! {
            (titre("Créer en lot", "Contrats et factures (Word + PDF) pour plusieurs devis d'un coup : début d'année, série de factures…"))
            (etat_lot(&etat))
            div.carte {
                h3 { "1. Choisir les devis" }
                form.barre method="get" action="/lots" {
                    input type="hidden" name="f" value="1";
                    select name="periode" onchange="this.form.submit()" {
                        option value="tous" selected[periode == "tous"] { "Toutes les périodes" }
                        option value="avenir" selected[periode == "avenir"] { "À venir (non passés)" }
                        @for a in d.annees() { option value=(a) selected[periode == a.to_string()] { "Année " (a) } }
                    }
                    label.case { input type="checkbox" name="acceptes" value="1" checked[acceptes] onchange="this.form.submit()"; "Seulement les devis acceptés" }
                    label.case { input type="checkbox" name="sans_contrat" value="1" checked[f.sans_contrat.is_some()] onchange="this.form.submit()"; "Seulement ceux sans contrat" }
                    label.case { input type="checkbox" name="sans_facture" value="1" checked[f.sans_facture.is_some()] onchange="this.form.submit()"; "Seulement ceux sans facture" }
                    noscript { button type="submit" { "Filtrer" } }
                }
            }
            form #lot method="post" action="/lots" {
                div.carte {
                    p.gris {
                        (liste.len()) " devis proposés · "
                        button.lien type="button" onclick="document.querySelectorAll('#lot input[name=devis]').forEach(c=>c.checked=true)" { "tout cocher" }
                        " · "
                        button.lien type="button" onclick="document.querySelectorAll('#lot input[name=devis]').forEach(c=>c.checked=false)" { "tout décocher" }
                    }
                    @if liste.is_empty() { p.gris { "Aucun devis ne correspond." } } @else {
                    table {
                        thead { tr { th {} th { "N° devis" } th { "Client" } th { "Motif" } th { "1er jour" } th.num { "Total" } th { "Statut" } th { "Contrat" } th.num { "Facturé" } } }
                        tbody {
                            @for x in &liste {
                                @let n = d.contrats.iter().filter(|k| k.devis_id == x.id).count();
                                @let fa = d.facture_sum(x.id, None);
                                tr {
                                    td { input type="checkbox" name="devis" value=(x.id) aria-label={ "Choisir " (x.numero) }; }
                                    td { a.mono href={ "/devis/" (x.id) } { (x.numero) } }
                                    td { (d.client_nom(x.client_id)) }
                                    td { (d.motif_fr(x.motif_code)) }
                                    td { (x.premier_jour().map(pricing::date_fr).unwrap_or_default()) }
                                    td.num { (euros(x.total)) }
                                    td { span class={ "statut " (statut_devis(&x.statut).1) } { (statut_devis(&x.statut).0) } }
                                    td { @if n > 0 { span.vert { "✔ fait" } } @else { span.gris { "—" } } }
                                    td.num class=(if fa > 0.0 { "vert" } else { "gris" }) { (euros(fa)) }
                                }
                            }
                        }
                    }
                    }
                }
                div.carte {
                    h3 { "2. Que créer pour chaque devis coché ?" }
                    label.case { input type="checkbox" name="contrat" value="1" checked; "Contrat (convention)" }
                    @let texte = documents::convention_integree(&d);
                    div.barre {
                        span.gris { "Format du contrat :" }
                        label.case { input type="radio" name="format_contrat" value="md" checked[texte]; "Texte (Markdown) → PDF" }
                        label.case { input type="radio" name="format_contrat" value="word" checked[!texte]; "Modèle Word" }
                        label.case { input type="checkbox" name="pdf" value="1" checked; "(Word : archiver aussi en PDF)" }
                    }
                    div.barre {
                        span { "Facture :" }
                        @for (k, t) in [("", "aucune"), ("acompte", "d'acompte"), ("solde", "de solde"), ("totale", "totale")] {
                            label.case { input type="radio" name="facture" value=(k) checked[k == "acompte"]; (t) }
                        }
                    }
                    @if documents::modele_facture_word(&d, "acompte") || documents::modele_facture_word(&d, "solde") {
                        @let integre = d.p("factures_pdf_integre") == "1";
                        div.barre {
                            span.gris { "Format des factures :" }
                            label.case { input type="radio" name="format_facture" value="logiciel" checked[integre]; "Facture du logiciel (PDF)" }
                            label.case { input type="radio" name="format_facture" value="word" checked[!integre]; "Modèle Word (+ PDF)" }
                        }
                    }
                    p.aide { "Les documents sont rangés dans le dossier de chaque location. Les devis déjà facturés ou sans montant sont signalés et passés." }
                }
                div.actions { button.principal type="submit" disabled[en_cours] { "Créer pour les devis cochés" } }
            }
        },
    )
    .into_response()
}

#[derive(Deserialize, Default)]
pub struct FormLot {
    #[serde(default)]
    devis: Vec<i64>,
    contrat: Option<String>,
    #[serde(default)]
    facture: String,
    pdf: Option<String>,
    #[serde(default)]
    format_contrat: String,
    #[serde(default)]
    format_facture: String,
}

pub async fn lance(State(etat): State<App>, c: Connecte, axum_extra::extract::Form(f): axum_extra::extract::Form<FormLot>) -> Response {
    if let Some(r) = refuse(&etat, &c) {
        return r;
    }
    let contrat = f.contrat.is_some();
    let texte = match f.format_contrat.as_str() {
        "md" => true,
        "word" => false,
        _ => etat.db(None, |db| db.param("convention_integree")).as_deref() == Some("1"),
    };
    let word_facture = match f.format_facture.as_str() {
        "word" => Some(true),
        "logiciel" => Some(false),
        _ => None,
    };
    let genre = if ["acompte", "solde", "totale"].contains(&f.facture.as_str()) { f.facture.clone() } else { String::new() };
    let erreur = if f.devis.is_empty() {
        Some("Cochez au moins un devis.".to_string())
    } else if !contrat && genre.is_empty() {
        Some("Choisissez un contrat et/ou une facture à créer.".into())
    } else if contrat
        && !texte
        && etat.db(None, |db| db.param("modele_contrat")).unwrap_or_default().trim().is_empty()
    {
        Some("Envoyez d'abord le modèle Word de la convention (page Contrats).".into())
    } else {
        None
    };
    if let Some(e) = erreur {
        etat.flash(&c.token, e, true);
        return Redirect::to("/lots").into_response();
    }
    {
        let mut g = etat.lot.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_ref().map(|l| !l.fini).unwrap_or(false) {
            drop(g);
            etat.flash(&c.token, "Une création en lot est déjà en cours.", true);
            return Redirect::to("/lots").into_response();
        }
        let par = if c.user.nom.is_empty() { c.user.login.clone() } else { c.user.nom.clone() };
        *g = Some(Lot { par, total: f.devis.len(), fait: 0, journal: vec![], arret: false, fini: false });
    }
    let (e2, role, ids, pdf) = (etat.clone(), c.role(), f.devis.clone(), f.pdf.is_some());
    tokio::task::spawn_blocking(move || traite(&e2, role, &ids, contrat, &genre, pdf, texte, word_facture));
    Redirect::to("/lots").into_response()
}

pub async fn arrete(State(etat): State<App>, _c: Connecte) -> Response {
    if let Some(l) = etat.lot.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        l.arret = true;
    }
    Redirect::to("/lots").into_response()
}

fn note(etat: &App, num: &str, client: &str, ok: bool, m: String) {
    if let Some(l) = etat.lot.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        l.journal.push((num.into(), client.into(), ok, m));
    }
}

/// Traitement du lot (hors du moteur async) : un devis après l'autre.
#[allow(clippy::too_many_arguments)]
fn traite(etat: &App, role: Role, ids: &[i64], contrat: bool, genre: &str, pdf: bool, texte: bool, word_facture: Option<bool>) {
    for id in ids {
        if etat.lot.lock().map(|g| g.as_ref().map(|l| l.arret).unwrap_or(true)).unwrap_or(true) {
            break;
        }
        let Ok(d) = etat.db(Some(role), |db| Donnees::charge(db)) else { break };
        if let Some(x) = d.devis_by_id(*id) {
            let client = d.client_nom(x.client_id);
            if contrat {
                let r = documents::genere_contrat_mode(&d, x, &documents::valeurs_contrat(&d, x), pdf, texte).and_then(|cree| {
                    let k = Contrat {
                        id: 0,
                        devis_id: x.id,
                        modele: if texte { "convention intégrée".into() } else { d.p("modele_contrat") },
                        fichier: cree.word.to_string_lossy().to_string(),
                        date_creation: d.today,
                        statut: "genere".into(),
                        pdf: None,
                        signe: None,
                    };
                    etat.db(Some(role), |db| -> Result<(), String> {
                        let kid = db.insert_contrat(&k)?;
                        if let Some(p) = &cree.pdf {
                            db.set_contrat_pdf(kid, &p.to_string_lossy())?;
                        }
                        Ok(())
                    })?;
                    match cree.erreur_pdf {
                        Some(e) => Err(format!("Word créé mais pas le PDF : {e}")),
                        None => Ok(cree.message),
                    }
                });
                match r {
                    Ok(m) => note(etat, &x.numero, &client, true, format!("Contrat : {m}")),
                    Err(e) => note(etat, &x.numero, &client, false, format!("Contrat : {e}")),
                }
            }
            if !genre.is_empty() {
                let r = etat
                    .db(Some(role), |db| Donnees::charge(db).and_then(|d2| documents::enregistre_facture(db, &d2, d2.devis_by_id(*id).ok_or("devis introuvable")?, genre)))
                    .and_then(|f| {
                        let d3 = etat.db(Some(role), |db| Donnees::charge(db))?;
                        let (w, p, _) = documents::fichiers_facture_choix(&d3, &f, word_facture)?;
                        let w = w.map(|w| w.to_string_lossy().to_string());
                        etat.db(Some(role), |db| db.set_facture_fichiers(f.id, w.as_deref(), Some(&p.to_string_lossy())))?;
                        Ok(format!("Facture {} {} ({})", genre_facture(genre).to_lowercase(), f.numero, euros(f.montant)))
                    });
                match r {
                    Ok(m) => note(etat, &x.numero, &client, true, m),
                    Err(e) => note(etat, &x.numero, &client, false, format!("Facture {} : {e}", genre_facture(genre).to_lowercase())),
                }
            }
        }
        if let Some(l) = etat.lot.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            l.fait += 1;
        }
    }
    if let Some(l) = etat.lot.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        l.fini = true;
    }
}

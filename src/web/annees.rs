//! Pages par année : recettes (avec export CSV), charges, bilan et prévisionnel.

use super::{bouton_post, choix_annee, euros, page, titre, App, Connecte};
use crate::db::{Charge, Devis, Prevision};
use crate::metier::{self, lit_date, lit_nombre, Donnees};
use crate::pricing;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use chrono::Datelike;
use maud::{html, Markup, PreEscaped};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Default)]
pub struct Annee {
    annee: Option<i32>,
}

fn charge(etat: &App, c: &Connecte, actif: &str) -> Result<Donnees, Response> {
    etat.db(Some(c.role()), |db| Donnees::charge(db)).map_err(|e| super::erreur(etat, c, actif, &e))
}

fn annee_de(d: &Donnees, q: &Annee) -> i32 {
    q.annee.filter(|a| (1990..=2200).contains(a)).unwrap_or(d.today.year())
}

fn chiffre(libelle: &str, valeur: &str, classe: &str, note: &str) -> Markup {
    html! { div.chiffre { small { (libelle) } strong class=(classe) { (valeur) } @if !note.is_empty() { span.gris { (note) } } } }
}

#[derive(Deserialize)]
pub struct Retour {
    retour: String,
}

/// Crée l'année suivante et revient sur la page d'où vient la demande.
pub async fn ajoute(State(etat): State<App>, c: Connecte, Form(r): Form<Retour>) -> Response {
    let retour = if ["/recettes", "/charges", "/bilan"].contains(&r.retour.as_str()) { r.retour } else { "/recettes".into() };
    match etat.db(Some(c.role()), |db| Donnees::charge(db).and_then(|d| metier::ajoute_annee(db, &d))) {
        Ok(a) => {
            etat.flash(&c.token, format!("Année {a} créée : elle apparaît dans les devis, la création en lot, les recettes, les charges et le bilan."), false);
            Redirect::to(&format!("{retour}?annee={a}")).into_response()
        }
        Err(e) => {
            etat.flash(&c.token, e, true);
            Redirect::to(&retour).into_response()
        }
    }
}

// ================================================================== recettes

fn recettes_annee(d: &Donnees, an: i32) -> Vec<&Devis> {
    let mut list: Vec<&Devis> = d.devis.iter().filter(|x| x.statut == "accepte" && x.exercice() == an).collect();
    list.sort_by_key(|x| x.premier_jour());
    list
}

pub async fn recettes(State(etat): State<App>, c: Connecte, Query(q): Query<Annee>) -> Response {
    let d = match charge(&etat, &c, "recettes") {
        Ok(d) => d,
        Err(r) => return r,
    };
    let an = annee_de(&d, &q);
    let list = recettes_annee(&d, an);
    let total: f64 = list.iter().map(|x| x.total).sum();
    let acomptes: f64 = list.iter().map(|x| d.calc(x).acompte).sum();
    let encaisse: f64 = list.iter().map(|x| d.paye_sum(x.id)).sum();
    page(
        &etat,
        &c,
        "recettes",
        "Recettes",
        html! {
            (titre("Recettes par année", "Locations acceptées dont le premier jour tombe dans l'année (comme les feuilles 2023 à 2027)."))
            (choix_annee("/recettes", &d.annees(), an, c.peut_ecrire()))
            div.cartes {
                (chiffre(&format!("Total {an}"), &euros(total), "rouge", &format!("{} location(s)", list.len())))
                (chiffre(&format!("Acomptes ({} %)", d.regles.acompte_pct), &euros(acomptes), "", ""))
                (chiffre("Encaissé", &euros(encaisse), "vert", ""))
                (chiffre("Reste à encaisser", &euros(total - encaisse), "orange", ""))
            }
            div.actions { a.bouton href={ "/recettes/csv?annee=" (an) } { "Exporter en CSV (Excel)" } }
            @if list.is_empty() { p.gris { "Aucune location acceptée pour " (an) "." } } @else {
            table {
                thead { tr { th { "N° devis" } th { "Client" } th { "Motif" } th { "Lieu" } th { "1er jour" } th.num { "Prix" } th.num { "Acompte" } th.num { "Encaissé" } } }
                tbody {
                    @for x in &list {
                        @let k = d.calc(x);
                        @let p = d.paye_sum(x.id);
                        tr {
                            td { a.mono href={ "/devis/" (x.id) } { (x.numero) } }
                            td { (d.client_nom(x.client_id)) }
                            td { (d.motif_fr(x.motif_code)) }
                            td { (k.lieu_fr) }
                            td title=(pricing::texte_dates(x).0) { (x.premier_jour().map(pricing::date_fr).unwrap_or_default()) }
                            td.num { (euros(x.total)) }
                            td.num { (euros(k.acompte)) }
                            td.num class=(if p + 0.01 >= x.total { "vert" } else { "orange" }) { (euros(p)) }
                        }
                    }
                }
            }
            }
        },
    )
    .into_response()
}

/// Export CSV (séparateur « ; », BOM UTF-8 : s'ouvre directement dans Excel).
pub async fn recettes_csv(State(etat): State<App>, c: Connecte, Query(q): Query<Annee>) -> Response {
    let d = match charge(&etat, &c, "recettes") {
        Ok(d) => d,
        Err(r) => return r,
    };
    let an = annee_de(&d, &q);
    let propre = |s: String| s.replace([';', '\n', '\r'], " ");
    let mut s = String::from("\u{feff}N° devis;Client;Motif;Lieu;Premier jour;Dernier jour;Prix;Acompte;Encaissé;Reste\n");
    for x in recettes_annee(&d, an) {
        let k = d.calc(x);
        let p = d.paye_sum(x.id);
        s.push_str(&format!(
            "{};{};{};{};{};{};{};{};{};{}\n",
            x.numero,
            propre(d.client_nom(x.client_id)),
            propre(d.motif_fr(x.motif_code)),
            propre(k.lieu_fr.clone()),
            x.premier_jour().map(pricing::date_fr).unwrap_or_default(),
            x.dernier_jour().map(pricing::date_fr).unwrap_or_default(),
            format!("{:.2}", x.total).replace('.', ","),
            format!("{:.2}", k.acompte).replace('.', ","),
            format!("{:.2}", p).replace('.', ","),
            format!("{:.2}", x.total - p).replace('.', ","),
        ));
    }
    (
        [(header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"Recettes {an}.csv\""))],
        s,
    )
        .into_response()
}

// ================================================================== charges

pub async fn charges(State(etat): State<App>, c: Connecte, Query(q): Query<Annee>) -> Response {
    let d = match charge(&etat, &c, "charges") {
        Ok(d) => d,
        Err(r) => return r,
    };
    let an = annee_de(&d, &q);
    let list: Vec<&Charge> = d.charges.iter().filter(|x| x.jour.year() == an).collect();
    let total: f64 = list.iter().map(|x| x.montant).sum();
    let ecrire = c.peut_ecrire();
    let jour_defaut = if an == d.today.year() { d.today } else { chrono::NaiveDate::from_ymd_opt(an, 1, 1).unwrap_or(d.today) };
    page(
        &etat,
        &c,
        "charges",
        "Charges",
        html! {
            (titre("Charges", "Dépenses de l'établissement : ménage, entretien, matériel, salaires…"))
            @if ecrire {
                div.carte {
                    h3 { "Nouvelle dépense" }
                    form.barre method="post" action="/charges" {
                        input type="date" name="jour" value=(jour_defaut.format("%Y-%m-%d")) required;
                        input name="intitule" placeholder="Intitulé" required size="30";
                        input.moyen name="montant" placeholder="Montant €" inputmode="decimal" required;
                        select name="label" { @for l in &d.labels { option value=(l) selected[l == "Autre"] { (l) } } }
                        button.principal type="submit" { "Enregistrer" }
                    }
                    form.barre method="post" action="/charges/label" {
                        input name="nom" placeholder="Nouveau label…" required;
                        button.petit type="submit" { "Ajouter le label" }
                    }
                }
            }
            (choix_annee("/charges", &d.annees(), an, ecrire))
            p {
                strong { "Total " (an) " : " (euros(total)) }
                @for l in &d.labels {
                    @let s: f64 = list.iter().filter(|x| &x.label == l).map(|x| x.montant).sum();
                    @if s > 0.0 { span.gris { " · " (l) " : " (euros(s)) } }
                }
            }
            @if list.is_empty() { p.gris { "Aucune dépense en " (an) "." } } @else {
            table {
                thead { tr { th { "Date" } th { "Intitulé" } th.num { "Montant" } th { "Label" } th {} } }
                tbody {
                    @for x in &list {
                        tr {
                            td { (pricing::date_fr(x.jour)) }
                            td { (x.intitule) }
                            td.num { (euros(x.montant)) }
                            td { (x.label) }
                            td { @if ecrire { (bouton_post(&format!("/charges/{}/supprimer", x.id), "Supprimer", "petit danger", Some(&format!("Supprimer la dépense « {} » ({}) ?", x.intitule, euros(x.montant))))) } }
                        }
                    }
                }
            }
            }
        },
    )
    .into_response()
}

#[derive(Deserialize)]
pub struct FormCharge {
    jour: String,
    intitule: String,
    montant: String,
    label: String,
}

pub async fn ajoute_charge(State(etat): State<App>, c: Connecte, Form(f): Form<FormCharge>) -> Response {
    let jour = lit_date(&f.jour);
    let montant = lit_nombre(&f.montant).filter(|m| *m > 0.0);
    let r = match (jour, montant) {
        (Some(jour), Some(montant)) if !f.intitule.trim().is_empty() => etat
            .db(Some(c.role()), |db| db.insert_charge(&Charge { id: 0, jour, intitule: f.intitule.trim().into(), montant, label: f.label.clone() }))
            .map(|_| jour.year()),
        _ => Err("Indiquez une date, un intitulé et un montant.".into()),
    };
    match r {
        Ok(an) => {
            etat.flash(&c.token, "Dépense enregistrée.", false);
            Redirect::to(&format!("/charges?annee={an}")).into_response()
        }
        Err(e) => {
            etat.flash(&c.token, e, true);
            Redirect::to("/charges").into_response()
        }
    }
}

#[derive(Deserialize)]
pub struct FormLabel {
    nom: String,
}

pub async fn ajoute_label(State(etat): State<App>, c: Connecte, Form(f): Form<FormLabel>) -> Response {
    match etat.db(Some(c.role()), |db| db.add_charge_label(f.nom.trim())) {
        Ok(()) => etat.flash(&c.token, format!("Label « {} » ajouté.", f.nom.trim()), false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to("/charges").into_response()
}

pub async fn supprime_charge(State(etat): State<App>, c: Connecte, Path(id): Path<i64>) -> Response {
    match etat.db(Some(c.role()), |db| db.delete_charge(id)) {
        Ok(()) => etat.flash(&c.token, "Dépense supprimée.", false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to("/charges").into_response()
}

// ================================================================== bilan

/// Barres recettes / charges par mois (SVG dessiné ici, pas de bibliothèque).
fn graphique(rec: &[f64; 12], chg: &[f64; 12]) -> Markup {
    let max = rec.iter().chain(chg.iter()).cloned().fold(1.0, f64::max);
    let (l, h, base) = (900.0, 200.0, 170.0);
    let w = (l - 40.0) / 12.0;
    let mois = ["janv", "févr", "mars", "avr", "mai", "juin", "juil", "août", "sept", "oct", "nov", "déc"];
    let mut s = format!(r#"<svg class="graphique" viewBox="0 0 {l} {h}" role="img" aria-label="Recettes et charges par mois">"#);
    for i in 0..12 {
        let x = 20.0 + i as f64 * w;
        let hr = rec[i] / max * 150.0;
        let hc = chg[i] / max * 150.0;
        s.push_str(&format!(
            r#"<rect class="rec" x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="2"><title>{} : recettes {}</title></rect>"#,
            x + w * 0.14, base - hr, w * 0.34, hr, mois[i], euros(rec[i])
        ));
        s.push_str(&format!(
            r#"<rect class="chg" x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="2"><title>{} : charges {}</title></rect>"#,
            x + w * 0.52, base - hc, w * 0.34, hc, mois[i], euros(chg[i])
        ));
        s.push_str(&format!(r#"<text x="{:.1}" y="190" text-anchor="middle">{}</text>"#, x + w / 2.0, mois[i]));
    }
    s.push_str(&format!(r#"<line x1="15" x2="{}" y1="{base}" y2="{base}" /></svg>"#, l - 15.0));
    html! { (PreEscaped(s)) p.legende { span.rec { "■" } " recettes  " span.chg { "■" } " charges" } }
}

pub async fn bilan(State(etat): State<App>, c: Connecte, Query(q): Query<Annee>) -> Response {
    let d = match charge(&etat, &c, "bilan") {
        Ok(d) => d,
        Err(r) => return r,
    };
    let an = annee_de(&d, &q);
    let acceptes = recettes_annee(&d, an);
    let recettes: f64 = acceptes.iter().map(|x| x.total).sum();
    let charges: f64 = d.charges.iter().filter(|x| x.jour.year() == an).map(|x| x.montant).sum();
    let encaisse: f64 = d.factures.iter().filter(|f| f.statut == "payee" && f.date_paiement.map(|p| p.year() == an).unwrap_or(false)).map(|f| f.montant).sum();
    let prevs: Vec<&Prevision> = d.previsions.iter().filter(|p| p.annee == an as i64).collect();
    let prev: f64 = prevs.iter().map(|p| p.montant).sum();
    let mut rec = [0.0f64; 12];
    let mut chg = [0.0f64; 12];
    for x in &acceptes {
        if let Some(j) = x.premier_jour() {
            rec[j.month0() as usize] += x.total;
        }
    }
    for x in d.charges.iter().filter(|x| x.jour.year() == an) {
        chg[x.jour.month0() as usize] += x.montant;
    }
    let mut par_motif: BTreeMap<String, (usize, f64)> = BTreeMap::new();
    for x in &acceptes {
        let e = par_motif.entry(d.motif(x.motif_code).map(|m| m.fr.clone()).unwrap_or_else(|| "—".into())).or_default();
        e.0 += 1;
        e.1 += x.total;
    }
    let ecrire = c.peut_ecrire();
    page(
        &etat,
        &c,
        "bilan",
        "Bilan",
        html! {
            (titre("Bilan & prévisionnel", "Recettes, charges et résultat de l'année, comparés au prévisionnel."))
            (choix_annee("/bilan", &d.annees(), an, ecrire))
            div.cartes {
                (chiffre("Recettes (locations)", &euros(recettes), "rouge", &format!("{} location(s)", acceptes.len())))
                (chiffre("Charges", &euros(charges), "orange", ""))
                (chiffre("Résultat", &euros(recettes - charges), if recettes >= charges { "vert" } else { "rouge" }, ""))
                (chiffre("Encaissé dans l'année", &euros(encaisse), "vert", ""))
                (chiffre("Prévisionnel", &euros(prev), "", &if prev > 0.0 { format!("réalisé à {:.0} %", recettes / prev * 100.0) } else { String::new() }))
            }
            div.carte {
                h3 { "Mois par mois — " (an) }
                (graphique(&rec, &chg))
            }
            div.deux-colonnes {
                div {
                    div.carte {
                        h3 { "Recettes par motif" }
                        @if par_motif.is_empty() { p.gris { "Aucune location acceptée." } }
                        table.mini { @for (k, (n, s)) in &par_motif { tr { td { (k) } td.num { (n) } td.num { (euros(*s)) } } } }
                    }
                    div.carte {
                        h3 { "Charges par label" }
                        table.mini {
                            @for l in &d.labels {
                                @let s: f64 = d.charges.iter().filter(|x| x.jour.year() == an && &x.label == l).map(|x| x.montant).sum();
                                tr { td { (l) } td.num { (euros(s)) } }
                            }
                        }
                    }
                }
                div.carte {
                    h3 { "Prévisionnel " (an) }
                    @if prevs.is_empty() { p.gris { "Aucune prévision." } }
                    table.mini {
                        @for p in &prevs {
                            tr {
                                td { (p.libelle) }
                                td.num { (euros(p.montant)) }
                                td { @if ecrire { (bouton_post(&format!("/previsions/{}/supprimer?annee={an}", p.id), "Supprimer", "petit danger", None)) } }
                            }
                        }
                    }
                    @if ecrire {
                        form.barre method="post" action="/previsions" {
                            input type="hidden" name="annee" value=(an);
                            input name="libelle" placeholder="Location prévue…";
                            input.moyen name="montant" placeholder="Montant €" inputmode="decimal" required;
                            button.petit type="submit" { "Ajouter" }
                        }
                    }
                }
            }
        },
    )
    .into_response()
}

#[derive(Deserialize)]
pub struct FormPrevision {
    annee: i64,
    #[serde(default)]
    libelle: String,
    montant: String,
}

pub async fn ajoute_prevision(State(etat): State<App>, c: Connecte, Form(f): Form<FormPrevision>) -> Response {
    let r = match lit_nombre(&f.montant).filter(|m| *m > 0.0) {
        Some(montant) => {
            let libelle = if f.libelle.trim().is_empty() { "Prévision".to_string() } else { f.libelle.trim().to_string() };
            etat.db(Some(c.role()), |db| db.insert_prevision(&Prevision { id: 0, annee: f.annee, libelle, montant }))
        }
        None => Err("Indiquez un montant.".into()),
    };
    if let Err(e) = r {
        etat.flash(&c.token, e, true);
    }
    Redirect::to(&format!("/bilan?annee={}", f.annee)).into_response()
}

pub async fn supprime_prevision(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, Query(q): Query<Annee>) -> Response {
    if let Err(e) = etat.db(Some(c.role()), |db| db.delete_prevision(id)) {
        etat.flash(&c.token, e, true);
    }
    Redirect::to(&format!("/bilan{}", q.annee.map(|a| format!("?annee={a}")).unwrap_or_default())).into_response()
}

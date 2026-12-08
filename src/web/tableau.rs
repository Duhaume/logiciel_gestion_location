//! Tableau de bord : chiffres de l'année, locations à venir, événements passés à payer, choses à suivre.

use super::{euros, page, titre, App, Connecte};
use crate::db::Devis;
use crate::metier::{genre_facture, Donnees};
use crate::pricing;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use chrono::{Datelike, NaiveDate};
use maud::html;

pub async fn ecran(State(etat): State<App>, c: Connecte) -> Response {
    let d = match etat.db(Some(c.role()), |db| Donnees::charge(db)) {
        Ok(d) => d,
        Err(e) => return super::erreur(&etat, &c, "tableau", &e),
    };
    let today = d.today;
    let an = today.year();
    let acceptes: Vec<&Devis> = d.devis.iter().filter(|x| x.statut == "accepte" && x.exercice() == an).collect();
    let ca: f64 = acceptes.iter().map(|x| x.total).sum();
    let attente: Vec<&Devis> = d.devis.iter().filter(|x| x.statut == "envoye" || x.statut == "brouillon").collect();
    let a_encaisser: f64 = d.factures.iter().filter(|f| f.statut == "emise").map(|f| f.montant).sum();
    let en_retard = d.factures.iter().filter(|f| f.statut == "emise" && f.echeance < today).count();
    let charges: f64 = d.charges.iter().filter(|x| x.jour.year() == an).map(|x| x.montant).sum();

    // locations à venir : prochaine date de chaque devis accepté
    let mut prochains: Vec<(NaiveDate, &Devis)> = d
        .devis
        .iter()
        .filter(|x| x.statut == "accepte")
        .filter_map(|x| x.jours.iter().filter(|j| **j >= today).min().map(|j| (*j, x)))
        .collect();
    prochains.sort_by_key(|p| p.0);

    // événements passés pas encore entièrement payés (les plus anciens d'abord)
    let mut a_payer: Vec<(NaiveDate, f64, &Devis)> = d
        .devis
        .iter()
        .filter(|x| x.statut == "accepte" && x.total > 0.0)
        .filter_map(|x| {
            let fin = x.dernier_jour()?;
            let reste = x.total - d.paye_sum(x.id);
            (fin < today && reste > 0.01).then_some((fin, reste, x))
        })
        .collect();
    a_payer.sort_by_key(|p| p.0);
    let total_a_payer: f64 = a_payer.iter().map(|p| p.1).sum();

    // à suivre : (classe, texte, lien)
    let mut todo: Vec<(&str, String, String)> = vec![];
    if d.p("expediteur").contains("votre.adresse@exemple.org") || d.p("pied").contains("à compléter") {
        todo.push(("rouge", "Compléter l'en-tête et le pied de page des devis et factures (Paramètres)".into(), String::new()));
    }
    for f in d.factures.iter().filter(|f| f.statut == "emise") {
        if let Some(x) = d.devis_by_id(f.devis_id) {
            let late = f.echeance < today;
            let quand = if late { format!("en retard depuis le {}", pricing::date_fr(f.echeance)) } else { format!("échéance {}", pricing::date_fr(f.echeance)) };
            todo.push((
                if late { "rouge" } else { "orange" },
                format!("Facture {} ({}) — {} — {} · {quand}{}", f.numero, genre_facture(&f.genre), d.client_nom(x.client_id), euros(f.montant), if late { " · ✉ relancer" } else { "" }),
                if late && c.peut_ecrire() { format!("/devis/{}/mail?modele=relance&facture={}", x.id, f.id) } else { "/factures?filtre=emise".into() },
            ));
        }
    }
    for x in d.devis.iter().filter(|x| x.statut == "accepte") {
        let a_venir = x.premier_jour().map(|j| j >= today).unwrap_or(false);
        if a_venir && d.facture_sum(x.id, None) < 0.01 {
            todo.push(("orange", format!("Devis {} accepté sans facture d'acompte — {}", x.numero, d.client_nom(x.client_id)), format!("/devis/{}", x.id)));
        }
        if a_venir && !d.contrats.iter().any(|k| k.devis_id == x.id) {
            todo.push(("gris", format!("Contrat à générer pour {} — {}", x.numero, d.client_nom(x.client_id)), if crate::metier::page_permise(c.role(), "contrats") { format!("/contrats?devis={}", x.id) } else { format!("/devis/{}", x.id) }));
        }
    }
    for x in d.devis.iter().filter(|x| x.statut == "envoye") {
        let fin = pricing::add_months(x.date_devis, d.regles.validite_mois);
        if fin < today {
            todo.push(("gris", format!("Devis {} expiré le {} (sans réponse)", x.numero, pricing::date_fr(fin)), format!("/devis/{}", x.id)));
        }
    }

    page(
        &etat,
        &c,
        "tableau",
        "Tableau de bord",
        html! {
            (titre("Tableau de bord", "Vue d'ensemble des locations, du chiffre d'affaires et des encaissements."))
            div.cartes {
                @if crate::metier::page_permise(c.role(), "recettes") {
                div.chiffre { small { "Recettes " (an) } strong.rouge { (euros(ca)) } span.gris { (acceptes.len()) " location(s) acceptée(s)" } }
                }
                div.chiffre { small { "Devis en attente" } strong.orange { (attente.len()) } span.gris { (euros(attente.iter().map(|x| x.total).sum())) } }
                div.chiffre { small { "À encaisser" } strong class=(if en_retard > 0 { "rouge" } else { "vert" }) { (euros(a_encaisser)) } span.gris { (en_retard) " facture(s) en retard" } }
                div.chiffre { small { "À payer (passés)" } strong class=(if total_a_payer > 0.0 { "rouge" } else { "vert" }) { (euros(total_a_payer)) } span.gris { (a_payer.len()) " événement(s) non soldé(s)" } }
                @if crate::metier::page_permise(c.role(), "bilan") {
                    div.chiffre { small { "Résultat " (an) } strong.vert { (euros(ca - charges)) } span.gris { "charges : " (euros(charges)) } }
                }
            }
            @if c.peut_ecrire() {
                div.actions {
                    a.bouton.principal href="/devis/nouveau" { "+ Nouveau devis" }
                    a.bouton href="/clients/nouveau" { "+ Nouveau client" }
                }
            }
            div.trois-colonnes {
                section {
                    h2 { "À venir" }
                    p.gris { "Paiement et contrat de chaque location" }
                    @if prochains.is_empty() { p.gris { "Aucune location à venir." } }
                    @for (j, x) in prochains.iter().take(15) {
                        @let (tp, cp) = d.etat_paiement(x);
                        @let (tc, cc) = d.etat_contrat(x);
                        a.vignette href={ "/devis/" (x.id) } {
                            div.haut { strong.rouge { (pricing::date_fr(*j)) } " " strong { (d.client_nom(x.client_id)) } span.droite { (euros(x.total)) } }
                            div { small.gris { "Paiement : " } small class=(cp) { (tp) } small.gris { " · Contrat : " } small class=(cc) { (tc) } }
                            small.gris { (x.numero) " · " (pricing::lieu(x, &d.regles.nom_lieu).0) " · " (d.motif_fr(x.motif_code)) }
                        }
                    }
                }
                section {
                    h2 { "À payer" }
                    p.gris { "Événements passés non soldés · " (euros(total_a_payer)) }
                    @if a_payer.is_empty() { p.vert { "Tout est payé." } }
                    @for (fin, reste, x) in a_payer.iter().take(40) {
                        @let verrou = d.verrouille(x);
                        @let (tp, cp) = d.etat_paiement(x);
                        a.vignette href={ "/devis/" (x.id) } {
                            div.haut { strong class=(if verrou { "rouge" } else { "orange" }) { (pricing::date_fr(*fin)) } " " strong { (d.client_nom(x.client_id)) } strong.droite.rouge { "reste " (euros(*reste)) } }
                            div { small class=(cp) { (tp) } @if verrou { small.rouge { " · 🔒 passé depuis plus d'un mois" } } }
                            small.gris { (x.numero) " · total " (euros(x.total)) }
                        }
                    }
                }
                section {
                    h2 { "À suivre" }
                    @if todo.is_empty() { p.vert { "Rien en attente." } }
                    ul.suivre {
                        @for (cl, t, lien) in todo.iter().take(40) {
                            li class=(cl) { @if lien.is_empty() { (t) } @else { a href=(lien) { (t) } } }
                        }
                    }
                }
            }
        },
    )
    .into_response()
}

//! Page « Champs et variables » : tous les repères utilisables dans la convention, les modèles Word
//! des factures et les mails, avec leur valeur sur un exemple.

use super::{page, titre, App, Connecte};
use crate::convention;
use crate::db::{Devis, Facture};
use crate::documents;
use crate::mails;
use crate::metier::Donnees;
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Response};
use maud::{html, Markup};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Default)]
pub struct Choix {
    #[serde(default)]
    devis: Option<i64>,
}

/// Complète les valeurs vides avec celles de l'exemple (client fictif).
fn complete(mut v: BTreeMap<String, String>, base: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    for (k, b) in base {
        let vide = v.get(k).map(|x| x.trim().is_empty()).unwrap_or(true);
        if vide && !b.trim().is_empty() {
            v.insert(k.clone(), b.clone());
        }
    }
    v
}

fn tableau(valeurs: &BTreeMap<String, String>, ecriture: &str) -> Markup {
    html! {
        @for th in convention::THEMES {
            @let liste: Vec<_> = valeurs.iter().filter(|(k, _)| convention::theme(k) == th).collect();
            @if !liste.is_empty() {
                h4 { (th) }
                table.champs {
                    @for (k, v) in liste {
                        tr {
                            td { code.champ { (ecriture.replace("Champ", k)) } }
                            td.gris { (v) }
                        }
                    }
                }
            }
        }
    }
}

pub async fn ecran(State(etat): State<App>, c: Connecte, Query(q): Query<Choix>) -> Response {
    let d = match etat.db(Some(c.role()), |db| Donnees::charge(db)) {
        Ok(d) => d,
        Err(e) => return super::erreur(&etat, &c, "champs", &e),
    };
    let r = mails::Reglages::depuis(&d.params);
    let choisi: Option<Devis> = q.devis.and_then(|id| d.devis_by_id(id)).cloned();
    let (client, x) = match &choisi {
        Some(x) => (d.client(x.client_id).cloned().unwrap_or_default(), x.clone()),
        None => super::mise_en_page::exemple(&d),
    };
    let base = super::convention::valeurs_exemple(&d, &x, &client);
    // facture d'exemple : celle du devis choisi, sinon une facture de solde fictive
    let f = d.factures.iter().filter(|f| f.devis_id == x.id && f.statut != "annulee").max_by_key(|f| f.id).cloned().unwrap_or_else(|| Facture {
        id: 0,
        numero: x.numero.clone(),
        devis_id: x.id,
        genre: "solde".into(),
        date_facture: d.today,
        echeance: d.today + chrono::Duration::days(d.regles.delai_paiement_jours),
        montant: d.calc(&x).total - d.calc(&x).acompte,
        statut: "emise".into(),
        date_paiement: None,
        notes: String::new(),
        docx: None,
        pdf: None,
        titre: String::new(),
    });
    let v_facture = complete(documents::valeurs_facture(&d, &f, &x), &base);
    let mut v_mail = complete(mails::valeurs(&d, &x, None, &r), &base);
    if choisi.is_none() {
        v_mail.insert("Numero_Facture".into(), f.numero.clone());
        v_mail.insert("Montant_Facture".into(), crate::web::euros(f.montant));
    }
    let v_groupe = mails::valeurs_client(&d, &client, &r);
    let mut devis: Vec<&Devis> = d.devis.iter().collect();
    devis.sort_by_key(|x| std::cmp::Reverse(x.premier_jour().unwrap_or(x.date_devis)));
    devis.truncate(80);
    page(
        &etat,
        &c,
        "champs",
        "Champs et variables",
        html! {
            (titre("Champs et variables", "Tous les repères remplacés automatiquement dans les documents et les mails, avec leur valeur sur un exemple."))
            form.barre method="get" action="/champs" {
                label.en-ligne { "Exemple : "
                    select name="devis" onchange="this.form.submit()" {
                        option value="" { "devis fictif" }
                        @for y in &devis { option value=(y.id) selected[q.devis == Some(y.id)] { (y.numero) " — " (d.client_nom(y.client_id)) } }
                    }
                }
            }
            nav.onglets {
                a href="#convention" { "Convention" }
                a href="#factures" { "Factures (Word)" }
                a href="#mails" { "Mails" }
                a href="#groupe" { "Mails groupés" }
            }
            div.deux-colonnes {
                div.carte #convention {
                    h3 { "Convention" }
                    p.gris { "Texte de la convention : " code { "{Champ}" } ", " code { "{{Champ}}" } " ou " code { "«Champ»" } ". Modèle Word : champ de publipostage «Champ»." }
                    p.gris { code.champ { "{Signature_Image}" } " — image de la signature (Paramètres → Logos et signature), seule sur sa ligne ou dans une case de tableau. Texte de la convention et certificats uniquement." }
                    (tableau(&base, "{Champ}"))
                }
                div {
                    div.carte #factures {
                        h3 { "Factures (modèle Word)" }
                        p.gris { "Champs de publipostage «Champ» du modèle Word des factures (les factures intégrées n'en ont pas besoin)." }
                        (tableau(&v_facture, "«Champ»"))
                    }
                    div.carte #mails {
                        h3 { "Mails d'un devis" }
                        p.gris { "Dans l'objet et le message des modèles de mail : " code { "{Champ}" } "." }
                        (tableau(&v_mail, "{Champ}"))
                    }
                    div.carte #groupe {
                        h3 { "Mails groupés" }
                        p.gris { "Envoi à plusieurs clients (sans devis) : seuls ces repères sont disponibles." }
                        (tableau(&v_groupe, "{Champ}"))
                    }
                }
            }
        },
    )
    .into_response()
}

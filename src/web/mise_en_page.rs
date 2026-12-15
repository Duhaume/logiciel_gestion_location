//! Éditeur de la trame de mise en page des factures (et des devis, qui partagent l'en-tête) :
//! couleurs, logo, titres, textes, blocs affichés — avec aperçu PDF en direct.

use super::{page, titre, App, Connecte};
use crate::comptes::Role;
use crate::db::{Client, Devis, Facture, Ligne};
use crate::metier::Donnees;
use crate::pdf::{self, Trame, TRAME_CLES};
use crate::pricing;
use axum::extract::{Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use maud::{html, Markup, PreEscaped};
use std::collections::HashMap;

/// Réglages oui / non : une case décochée n'est pas envoyée par le navigateur.
const CASES: [&str; 6] = ["trame_bandeau", "trame_nom_etab", "trame_banque", "trame_tva", "trame_pied", "trame_justifie"];

fn refuse(etat: &App, c: &Connecte) -> Option<Response> {
    (c.role() != Role::Admin).then(|| super::erreur(etat, c, "mise-en-page", "Réservé aux administrateurs."))
}

/// Valeurs envoyées par le formulaire, cases décochées comprises (« 0 »).
fn valeurs_formulaire(f: &HashMap<String, String>) -> HashMap<String, String> {
    let mut v: HashMap<String, String> = f.iter().filter(|(k, _)| k.starts_with("trame_")).map(|(k, x)| (k.clone(), x.replace("\r\n", "\n"))).collect();
    for k in CASES {
        v.entry(k.to_string()).or_insert_with(|| "0".into());
    }
    v
}

fn texte(nom: &str, libelle: &str, valeur: &str, aide: &str) -> Markup {
    html! { label { (libelle) input name=(nom) value=(valeur); @if !aide.is_empty() { span.aide { (aide) } } } }
}

fn zone(nom: &str, libelle: &str, valeur: &str, aide: &str) -> Markup {
    html! { label { (libelle) textarea name=(nom) rows="2" { (valeur) } @if !aide.is_empty() { span.aide { (aide) } } } }
}

fn case(nom: &str, libelle: &str, valeur: &str) -> Markup {
    html! { label.case { input type="checkbox" name=(nom) value="1" checked[valeur == "1"]; (libelle) } }
}

pub async fn ecran(State(etat): State<App>, c: Connecte) -> Response {
    if let Some(r) = refuse(&etat, &c) {
        return r;
    }
    let d = match etat.db(Some(c.role()), |db| Donnees::charge(db)) {
        Ok(d) => d,
        Err(e) => return super::erreur(&etat, &c, "mise-en-page", &e),
    };
    let v = |k: &str| d.params.get(k).cloned().unwrap_or_else(|| TRAME_CLES.iter().find(|(c, _)| *c == k).map(|(_, x)| x.to_string()).unwrap_or_default());
    let modele_word = !d.p("modele_facture").trim().is_empty() || !d.p("modele_facture_acompte").trim().is_empty();
    page(
        &etat,
        &c,
        "mise-en-page",
        "Mise en page",
        html! {
            (titre("Mise en page des documents", "La trame des factures (et l'en-tête des devis) : couleurs, logo, titres, textes et blocs affichés. L'aperçu se met à jour pendant la saisie."))
            div.editeur {
                form #trame method="post" action="/mise-en-page" {
                    input type="hidden" name="envoye" value="1";
                    div.carte {
                        h3 { "En-tête" }
                        div.grille2 {
                            label { "Couleur principale" input type="color" name="trame_couleur" value=(v("trame_couleur")); span.aide { "bandeau, encadré « À payer »" } }
                            label { "Fond des titres de tableau" input type="color" name="trame_fond_titres" value=(v("trame_fond_titres")); }
                        }
                        div.barre {
                            span { "En-tête :" }
                            label.case { input type="radio" name="trame_entete_centre" value="0" checked[v("trame_entete_centre") != "1"]; "classique (logos d'un côté, titre de l'autre)" }
                            label.case { input type="radio" name="trame_entete_centre" value="1" checked[v("trame_entete_centre") == "1"]; "centré (logo à gauche, second logo à droite, titre centré dessous, sans lieu ni date en haut)" }
                        }
                        div.barre {
                            span { "Logo :" }
                            label.case { input type="radio" name="trame_logo_droite" value="0" checked[v("trame_logo_droite") != "1"]; "à gauche" }
                            label.case { input type="radio" name="trame_logo_droite" value="1" checked[v("trame_logo_droite") == "1"]; "à droite" }
                        }
                        div.barre {
                            span { "Second logo :" }
                            label.case { input type="radio" name="trame_logo2_haut" value="0" checked[v("trame_logo2_haut") != "1"]; "en pied de page" }
                            label.case { input type="radio" name="trame_logo2_haut" value="1" checked[v("trame_logo2_haut") == "1"]; "en haut, à côté du premier" }
                        }
                        div.grille2 {
                            label { "Hauteur des logos : " output #h-logo { (v("trame_logo_hauteur")) } " mm"
                                input type="range" name="trame_logo_hauteur" min="8" max="30" step="1" value=(v("trame_logo_hauteur")) oninput="document.getElementById('h-logo').value=this.value"; }
                            label { "Taille des textes : " output #t-texte { (v("trame_echelle")) } " %"
                                input type="range" name="trame_echelle" min="85" max="115" step="5" value=(v("trame_echelle")) oninput="document.getElementById('t-texte').value=this.value"; }
                        }
                        (case("trame_bandeau", "Bandeau de couleur en haut de page", &v("trame_bandeau")))
                        (case("trame_nom_etab", "Nom de l'établissement sous le logo (jamais avec deux logos en haut)", &v("trame_nom_etab")))
                        p.aide { "Le logo et le nom se règlent dans " a href="/parametres" { "Paramètres" } "." }
                    }
                    div.carte {
                        h3 { "Titres" }
                        div.grille2 {
                            (texte("trame_titre_facture", "Titre des factures", &v("trame_titre_facture"), ""))
                            (texte("trame_titre_devis", "Titre des devis", &v("trame_titre_devis"), ""))
                            (texte("trame_libelle_expediteur", "Bloc expéditeur", &v("trame_libelle_expediteur"), ""))
                            (texte("trame_libelle_destinataire", "Bloc destinataire", &v("trame_libelle_destinataire"), ""))
                        }
                    }
                    div.carte {
                        h3 { "Textes de la facture" }
                        (zone("trame_intro_facture", "Avant le tableau", &v("trame_intro_facture"), "facultatif, ex. « Madame, Monsieur, veuillez trouver ci-dessous… »"))
                        (zone("trame_texte_reglement", "Règlement", &v("trame_texte_reglement"), "repères remplacés : {echeance}, {echeance_de}, {numero}, {montant}"))
                        (zone("trame_conclusion_facture", "Après le règlement", &v("trame_conclusion_facture"), "facultatif, ex. « Merci de votre confiance. / Vielen Dank für Ihr Vertrauen. »"))
                    }
                    div.carte {
                        h3 { "Blocs affichés" }
                        (case("trame_banque", "Coordonnées bancaires (banque, IBAN, BIC)", &v("trame_banque")))
                        (case("trame_tva", "Mention TVA", &v("trame_tva")))
                        (case("trame_pied", "Pied de page (texte, et second logo s'il est en bas)", &v("trame_pied")))
                        (case("trame_justifie", "Texte justifié (convention, certificats, factures en texte)", &v("trame_justifie")))
                        @if modele_word {
                            h3 { "Modèles Word" }
                            input type="hidden" name="factures_option" value="1";
                            label.case { input type="checkbox" name="factures_pdf_integre" value="1" checked[d.p("factures_pdf_integre") == "1"]; "Créer les factures avec cette mise en page, sans les modèles Word" }
                            p.aide { "Le texte des factures peut aussi être réglé en Markdown : " a href="/factures/modele" { "modèle de facture" } "." }
                            p.aide { "Sinon, les factures suivent les modèles Word choisis dans Paramètres et cette trame ne sert qu'aux devis." }
                        }
                    }
                    div.actions {
                        button.principal type="submit" { "Enregistrer la mise en page" }
                    }
                }
                div.apercu {
                    div.barre {
                        strong { "Aperçu" }
                        label.case { input type="radio" name="doc" value="facture" checked; "facture" }
                        label.case { input type="radio" name="doc" value="devis"; "devis" }
                        span.gris { "(exemple fictif)" }
                    }
                    iframe #apercu src="/mise-en-page/apercu?doc=facture" title="Aperçu du document" {}
                }
            }
            form.discret method="post" action="/mise-en-page/defaut" onsubmit="return confirm('Revenir à la mise en page d\\'origine ?')" {
                button.lien type="submit" { "Revenir à la mise en page d'origine" }
            }
            script { (PreEscaped(r#"
(function () {
  const f = document.getElementById('trame'), i = document.getElementById('apercu');
  let t;
  function maj() {
    const q = new URLSearchParams(new FormData(f));
    q.set('doc', document.querySelector('input[name=doc]:checked').value);
    i.src = '/mise-en-page/apercu?' + q.toString();
  }
  f.addEventListener('input', () => { clearTimeout(t); t = setTimeout(maj, 600); });
  f.addEventListener('change', () => { clearTimeout(t); t = setTimeout(maj, 200); });
  document.querySelectorAll('input[name=doc]').forEach(r => r.addEventListener('change', maj));
})();
"#)) }
        },
    )
    .into_response()
}

pub async fn enregistre(State(etat): State<App>, c: Connecte, Form(f): Form<HashMap<String, String>>) -> Response {
    if let Some(r) = refuse(&etat, &c) {
        return r;
    }
    let v = valeurs_formulaire(&f);
    let r = etat.db(Some(c.role()), |db| -> Result<(), String> {
        for (k, _) in TRAME_CLES {
            if let Some(x) = v.get(k) {
                db.set_param(k, x)?;
            }
        }
        if f.contains_key("factures_option") {
            db.set_param("factures_pdf_integre", if f.contains_key("factures_pdf_integre") { "1" } else { "0" })?;
        }
        Ok(())
    });
    match r {
        Ok(()) => etat.flash(&c.token, "Mise en page enregistrée : elle s'applique aux prochains PDF créés.", false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to("/mise-en-page").into_response()
}

pub async fn defaut(State(etat): State<App>, c: Connecte) -> Response {
    if let Some(r) = refuse(&etat, &c) {
        return r;
    }
    let r = etat.db(Some(c.role()), |db| -> Result<(), String> {
        for (k, x) in TRAME_CLES {
            db.set_param(k, x)?;
        }
        Ok(())
    });
    match r {
        Ok(()) => etat.flash(&c.token, "Mise en page d'origine rétablie.", false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to("/mise-en-page").into_response()
}

/// Aperçu PDF avec les réglages en cours de saisie (rien n'est enregistré), sur un exemple fictif.
/// Client et devis fictifs (calculés avec les vrais tarifs) pour les aperçus.
pub fn exemple(d: &Donnees) -> (Client, Devis) {
    let today = d.today;
    let client = Client {
        id: 99,
        nom: "Compagnie Exemple".into(),
        contact: "Claire Martin".into(),
        adresse: "Hauptstrasse 12".into(),
        code_postal: "1090".into(),
        ville: "Wien".into(),
        pays: "AT".into(),
        email: "contact@exemple.org".into(),
        ..Default::default()
    };
    let mut x = Devis::nouveau(today);
    x.client_id = 99;
    x.numero = pricing::numero_devis(1, today, 99);
    x.motif_code = d.motifs.first().map(|m| m.code);
    x.studio = 2.0;
    x.reunion = 1.0;
    x.tapis = true;
    x.jours = vec![today + chrono::Duration::days(30), today + chrono::Duration::days(31)];
    x.repetitions = vec![today + chrono::Duration::days(29)];
    x.lignes = vec![Ligne { id: 0, fr: "Piano".into(), de: "Klavier".into(), quantite: 1.0, prix_unitaire: 600.0 }];
    (client, x)
}

pub async fn apercu(State(etat): State<App>, c: Connecte, Query(q): Query<HashMap<String, String>>) -> Response {
    if c.role() != Role::Admin {
        return StatusCode::FORBIDDEN.into_response();
    }
    let d = match etat.db(Some(c.role()), |db| Donnees::charge(db)) {
        Ok(d) => d,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    };
    let saisis = if q.contains_key("envoye") { valeurs_formulaire(&q) } else { HashMap::new() };
    let mut e = d.entete();
    e.trame = Trame::depuis(|k| saisis.get(k).cloned().or_else(|| d.params.get(k).cloned()));

    let (client, x) = exemple(&d);
    let today = d.today;
    let calc = d.calc(&x);
    let tmp = std::env::temp_dir().join(format!("apercu-{}-{}.pdf", std::process::id(), c.user.id));
    let r = if q.get("doc").map(|s| s.as_str()) == Some("devis") {
        pdf::devis_pdf(&tmp, &e, &x, &client, d.motif(x.motif_code), &calc, &d.regles)
    } else {
        let f = Facture {
            id: 0,
            numero: format!("{}000000", today.format("%Y")),
            devis_id: 0,
            genre: "solde".into(),
            date_facture: today,
            echeance: today + chrono::Duration::days(d.regles.delai_paiement_jours),
            montant: calc.total - calc.acompte,
            statut: "emise".into(),
            date_paiement: None,
            notes: String::new(),
            docx: None,
            pdf: None,
            titre: String::new(),
        };
        pdf::facture_pdf(&tmp, &e, &f, &x, &client, d.motif(x.motif_code), &calc, calc.acompte)
    };
    let octets = r.and_then(|_| std::fs::read(&tmp).map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&tmp);
    match octets {
        Ok(o) => ([(header::CONTENT_TYPE, "application/pdf"), (header::CONTENT_DISPOSITION, "inline; filename=\"apercu.pdf\""), (header::CACHE_CONTROL, "no-store")], o).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("Aperçu impossible : {e}")).into_response(),
    }
}

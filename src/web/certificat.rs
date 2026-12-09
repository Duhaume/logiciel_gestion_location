//! Certificat administratif d'une location (report, annulation, autre) et annulation d'une location.

use super::{page, titre, App, Connecte};
use crate::certificat;
use crate::comptes::Role;
use crate::convention;
use crate::metier::Donnees;
use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use maud::{html, PreEscaped};
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Deserialize, Default)]
pub struct Type {
    #[serde(default, rename = "type")]
    genre: String,
}

fn charge(etat: &App, c: &Connecte, id: i64) -> Result<(Donnees, crate::db::Devis), Response> {
    let d = etat.db(Some(c.role()), |db| Donnees::charge(db)).map_err(|e| super::erreur(etat, c, "devis", &e))?;
    let x = d.devis_by_id(id).cloned().ok_or_else(|| super::non_trouve(etat, c, "devis"))?;
    Ok((d, x))
}

pub async fn ecran(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, Query(q): Query<Type>) -> Response {
    if !c.peut_ecrire() {
        return super::erreur(&etat, &c, "devis", "Consultation seule.");
    }
    let (d, x) = match charge(&etat, &c, id) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let t = certificat::type_valide(if q.genre.is_empty() { if x.statut == "annule" { "annulation" } else { "report" } } else { &q.genre });
    let md = certificat::modele(&d, t);
    let valeurs = etat.db(None, |db| Ok::<_, String>(certificat::valeurs(db, &d, &x))).unwrap_or_default();
    let speciaux = ["Dates_Initiales", "Dates", "Factures_Annulees", "Montant_Encaisse", "Acompte_Paye", "Date_Certificat", "Asso", "Contact", "Lieu", "Nb_Devis"];
    page(
        &etat,
        &c,
        "devis",
        "Certificat administratif",
        html! {
            (titre("Certificat administratif", &format!("Devis {} — {}", x.numero, d.client_nom(x.client_id))))
            nav.onglets {
                @for (k, nom) in certificat::TYPES {
                    a.actif[k == t] href={ "/devis/" (x.id) "/certificat?type=" (k) } { (nom) }
                }
                a href={ "/devis/" (x.id) } { "← Retour au devis" }
            }
            div.editeur {
                form #certif method="post" action={ "/devis/" (x.id) "/certificat/apercu" } target="apercu" {
                    input type="hidden" name="type" value=(t);
                    div.carte {
                        label { "Texte (Markdown) — les champs {…} sont remplis à la création"
                            textarea #md name="texte" rows="26" spellcheck="true" { (md) } }
                        div.actions {
                            button.principal type="submit" formaction={ "/devis/" (x.id) "/certificat" } formtarget="_self"
                                onclick="return confirm('Créer le certificat en PDF et le ranger avec les documents de cette location ?')" { "Créer le certificat (PDF)" }
                            @if c.role() == Role::Admin {
                                button type="submit" formaction={ "/devis/" (x.id) "/certificat/modele" } formtarget="_self" title="Ce texte sera proposé pour les prochains certificats de ce type" { "Enregistrer comme modèle « " (certificat::TYPES.iter().find(|(k, _)| *k == t).map(|(_, n)| *n).unwrap_or("")) " »" }
                            }
                        }
                    }
                }
                div.apercu { iframe #apercu name="apercu" title="Aperçu du certificat" {} }
            }
            div.carte {
                h3 { "Valeurs pour ce devis" }
                table.champs {
                    @for k in speciaux {
                        tr { td { code.champ { "{" (k) "}" } } td.gris { (valeurs.get(k).cloned().unwrap_or_default()) } }
                    }
                }
                p.aide { code.champ { "{Signature_Image}" } " : image de la signature (Paramètres → Logos et signature)" @if d.logo_chemin("signature").is_none() { strong { " — aucune image enregistrée pour l'instant" } } "." }
                p.aide { "Tous les autres champs de la convention sont aussi utilisables : " a href={ "/champs?devis=" (x.id) } { "voir la liste" } "." }
            }
            script { (PreEscaped(r#"
(function(){
  const f = document.getElementById('certif');
  let t = null;
  const go = () => { const a = f.action; f.requestSubmit ? f.requestSubmit() : f.submit(); };
  f.addEventListener('input', () => { clearTimeout(t); t = setTimeout(go, 900); });
  go();
})();
"#)) }
        },
    )
    .into_response()
}

pub async fn apercu(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, Form(f): Form<HashMap<String, String>>) -> Response {
    if !c.peut_ecrire() {
        return StatusCode::FORBIDDEN.into_response();
    }
    let (d, x) = match charge(&etat, &c, id) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let client = d.client(x.client_id).cloned().unwrap_or_default();
    let valeurs = etat.db(None, |db| Ok::<_, String>(certificat::valeurs(db, &d, &x))).unwrap_or_default();
    let texte = convention::remplit(f.get("texte").map(|s| s.as_str()).unwrap_or(""), &valeurs);
    let tmp = std::env::temp_dir().join(format!("apercu-certif-{}-{}.pdf", std::process::id(), c.user.id));
    let r = crate::pdf::convention_pdf(&tmp, &d.entete(), "Certificat administratif", &x.numero, d.today, &client, &convention::analyse(&texte), false);
    let octets = r.and_then(|_| std::fs::read(&tmp).map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&tmp);
    match octets {
        Ok(o) => ([(header::CONTENT_TYPE, "application/pdf"), (header::CONTENT_DISPOSITION, "inline; filename=\"certificat.pdf\""), (header::CACHE_CONTROL, "no-store")], o).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("Aperçu impossible : {e}")).into_response(),
    }
}

pub async fn cree(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, Form(f): Form<HashMap<String, String>>) -> Response {
    let r = (|| {
        if !c.peut_ecrire() {
            return Err("Consultation seule.".to_string());
        }
        etat.db(Some(c.role()), |db| {
            let d = Donnees::charge(db)?;
            let x = d.devis_by_id(id).cloned().ok_or("Devis introuvable.")?;
            let p = certificat::cree(db, &d, &x, f.get("texte").map(|s| s.as_str()).unwrap_or(""))?;
            Ok(format!("Certificat créé : {}", p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()))
        })
    })();
    match r {
        Ok(m) => etat.flash(&c.token, m, false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to(&format!("/devis/{id}#suivi-location")).into_response()
}

pub async fn enregistre_modele(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, Form(f): Form<HashMap<String, String>>) -> Response {
    let t = certificat::type_valide(f.get("type").map(|s| s.as_str()).unwrap_or(""));
    let texte = f.get("texte").cloned().unwrap_or_default().replace("\r\n", "\n");
    match etat.db(Some(c.role()), |db| {
        db.admin()?;
        db.set_param(&format!("certificat_{t}_md"), &texte)
    }) {
        Ok(()) => etat.flash(&c.token, "Modèle de certificat enregistré.", false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to(&format!("/devis/{id}/certificat?type={t}")).into_response()
}

/// Annule la location : devis « Annulé », factures de solde / totales non payées annulées.
/// Les acomptes restent (acquis) ; puis ouverture du certificat d'annulation.
pub async fn annule_location(State(etat): State<App>, c: Connecte, Path(id): Path<i64>) -> Response {
    let r: Result<String, String> = etat.db(Some(c.role()), |db| {
        let d = Donnees::charge(db)?;
        let x = d.devis_by_id(id).cloned().ok_or("Devis introuvable.")?;
        let mut n = 0;
        for f in d.factures.iter().filter(|f| f.devis_id == x.id && f.statut == "emise" && f.genre != "acompte") {
            db.set_facture_statut(f.id, "annulee", None)?;
            n += 1;
        }
        db.set_devis_statut(x.id, "annule", d.today)?;
        Ok(format!("Location annulée ({n} facture(s) non payée(s) annulée(s), acompte conservé). Établissez maintenant le certificat administratif."))
    });
    match r {
        Ok(m) => {
            etat.flash(&c.token, m, false);
            Redirect::to(&format!("/devis/{id}/certificat?type=annulation")).into_response()
        }
        Err(e) => {
            etat.flash(&c.token, e, true);
            Redirect::to(&format!("/devis/{id}")).into_response()
        }
    }
}

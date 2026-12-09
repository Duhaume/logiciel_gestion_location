//! Éditeur de la facture en texte (Markdown) : même principe que la convention, aperçu PDF en direct.

use super::{lit_envoi, page, titre, App, Connecte};
use crate::comptes::Role;
use crate::db::{Devis, Facture};
use crate::facture_md;
use crate::metier::Donnees;
use axum::extract::{Multipart, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use maud::{html, PreEscaped};
use std::collections::HashMap;

fn refuse(etat: &App, c: &Connecte) -> Option<Response> {
    (c.role() != Role::Admin).then(|| super::erreur(etat, c, "factures", "Réservé aux administrateurs."))
}

/// Facture d'exemple : une facture existante choisie, sinon une facture de solde fictive sur le devis d'exemple.
fn exemple(d: &Donnees, id: Option<i64>, genre: &str) -> (crate::db::Client, Devis, Facture) {
    if let Some(f) = id.and_then(|id| d.factures.iter().find(|f| f.id == id)) {
        if let Some(x) = d.devis_by_id(f.devis_id) {
            return (d.client(x.client_id).cloned().unwrap_or_default(), x.clone(), f.clone());
        }
    }
    let (client, x) = super::mise_en_page::exemple(d);
    let calc = d.calc(&x);
    let genre = if ["acompte", "solde", "totale"].contains(&genre) { genre } else { "solde" };
    let montant = match genre {
        "acompte" => calc.acompte,
        "solde" => calc.total - calc.acompte,
        _ => calc.total,
    };
    let f = Facture {
        id: 0,
        numero: format!("{}-{}", x.numero, match genre { "acompte" => "A", "solde" => "S", _ => "T" }),
        devis_id: x.id,
        genre: genre.into(),
        date_facture: d.today,
        echeance: d.today + chrono::Duration::days(d.regles.delai_paiement_jours),
        montant,
        statut: "emise".into(),
        date_paiement: None,
        notes: String::new(),
        docx: None,
        pdf: None,
        titre: String::new(),
    };
    (client, x, f)
}

fn valeurs(d: &Donnees, client: &crate::db::Client, x: &Devis, f: &Facture) -> std::collections::BTreeMap<String, String> {
    let mut v = facture_md::valeurs(d, f, x);
    // client fictif de l'exemple : ses coordonnées
    for (k, b) in super::convention::valeurs_exemple(d, x, client) {
        if v.get(&k).map(|s| s.trim().is_empty()).unwrap_or(true) {
            v.insert(k, b);
        }
    }
    v
}

pub async fn ecran(State(etat): State<App>, c: Connecte) -> Response {
    if let Some(r) = refuse(&etat, &c) {
        return r;
    }
    let d = match etat.db(Some(c.role()), |db| Donnees::charge(db)) {
        Ok(d) => d,
        Err(e) => return super::erreur(&etat, &c, "factures", &e),
    };
    let md = facture_md::modele(&d);
    let (client, x, f) = exemple(&d, None, "solde");
    let v = valeurs(&d, &client, &x, &f);
    let mut factures: Vec<&Facture> = d.factures.iter().filter(|f| f.statut != "annulee").collect();
    factures.sort_by_key(|f| std::cmp::Reverse((f.date_facture, f.id)));
    factures.truncate(60);
    page(
        &etat,
        &c,
        "factures",
        "Modèle de facture",
        html! {
            (titre("Modèle de facture (texte)", "Texte des factures du logiciel, mis en page avec la trame (logos, couleurs, pied de page de la Mise en page)."))
            div.editeur {
                form #fmd method="post" action="/factures/modele/apercu" target="apercu" {
                    div.carte {
                        label.case { input type="checkbox" name="facture_md_active" value="1" checked[facture_md::active(&d)];
                            strong { "Utiliser ce texte pour les factures du logiciel" } " (sinon : mise en page fixe)" }
                        label { "Texte (Markdown) — " code { "{Tableau_Facture}" } " place les lignes, le total et le montant à payer"
                            textarea #md name="facture_md" rows="28" spellcheck="false" { (md) } }
                        div.actions {
                            button.principal type="submit" formaction="/factures/modele" formtarget="_self" { "Enregistrer" }
                            label.en-ligne { "Aperçu avec :"
                                select name="facture" {
                                    option value="" { "solde fictif" }
                                    option value="acompte" { "acompte fictif" }
                                    option value="totale" { "facture totale fictive" }
                                    @for f in &factures { option value=(f.id) { (f.numero) " — " (crate::metier::genre_facture(&f.genre)) " — " (d.devis_by_id(f.devis_id).map(|x| d.client_nom(x.client_id)).unwrap_or_default()) } }
                                }
                            }
                            a.bouton href="/factures" { "Retour aux factures" }
                        }
                    }
                }
                div.apercu { iframe #apercu name="apercu" title="Aperçu de la facture" {} }
            }
            div.deux-colonnes {
                div.carte {
                    h3 { "Importer un texte" }
                    p.gris { "Un fichier .md ou .txt, ou une facture Word (.docx) : titres, gras, listes, tableaux et champs «Champ» sont repris. Le texte actuel est remplacé." }
                    form method="post" action="/factures/modele/import" enctype="multipart/form-data" {
                        input type="file" name="fichier" accept=".md,.markdown,.txt,.docx" required;
                        button.petit type="submit" { "Importer" }
                    }
                    form method="post" action="/factures/modele/defaut" onsubmit="return confirm('Remplacer le texte par le modèle proposé ?')" {
                        button.petit.danger type="submit" { "Revenir au modèle proposé" }
                    }
                }
                div.carte {
                    h3 { "Champs (cliquer pour insérer)" }
                    p { button.champ type="button" data-champ="{Tableau_Facture}" { "{Tableau_Facture}" } " " span.gris { "tableau des lignes + montant à payer" } }
                    p { button.champ type="button" data-champ="{Signature_Image}" { "{Signature_Image}" } " " span.gris { "image de la signature" } }
                    details.champs { summary { "Tous les champs (" (v.len()) ")" }
                        @for th in crate::convention::THEMES {
                            @let liste: Vec<_> = v.iter().filter(|(k, _)| crate::convention::theme(k) == th).collect();
                            @if !liste.is_empty() {
                                h4 { (th) }
                                table.champs { @for (k, val) in liste {
                                    tr { td { button.champ type="button" data-champ={ "{" (k) "}" } { "{" (k) "}" } } td.gris { (val) } }
                                } }
                            }
                        }
                    }
                }
            }
            script { (PreEscaped(r#"
(function(){
  const f = document.getElementById('fmd');
  let t = null;
  const go = () => { f.requestSubmit ? f.requestSubmit() : f.submit(); };
  f.addEventListener('input', () => { clearTimeout(t); t = setTimeout(go, 900); });
  f.addEventListener('change', () => { clearTimeout(t); t = setTimeout(go, 200); });
  go();
  const md = document.getElementById('md');
  document.querySelectorAll('button.champ').forEach(b => b.addEventListener('click', () => {
    const v = b.dataset.champ, a = md.selectionStart ?? md.value.length, z = md.selectionEnd ?? a;
    md.setRangeText(v, a, z, 'end'); md.focus();
    md.dispatchEvent(new Event('input', { bubbles: true }));
  }));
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
    let md = f.get("facture_md").map(|s| s.replace("\r\n", "\n")).unwrap_or_default();
    match etat.db(Some(c.role()), |db| {
        db.set_param("facture_md", &md)?;
        db.set_param("facture_md_active", if f.contains_key("facture_md_active") { "1" } else { "0" })
    }) {
        Ok(()) => etat.flash(&c.token, "Modèle de facture enregistré.", false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to("/factures/modele").into_response()
}

pub async fn defaut(State(etat): State<App>, c: Connecte) -> Response {
    if let Some(r) = refuse(&etat, &c) {
        return r;
    }
    match etat.db(Some(c.role()), |db| db.set_param("facture_md", "")) {
        Ok(()) => etat.flash(&c.token, "Modèle proposé rétabli.", false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to("/factures/modele").into_response()
}

pub async fn importe(State(etat): State<App>, c: Connecte, m: Multipart) -> Response {
    if let Some(r) = refuse(&etat, &c) {
        return r;
    }
    let r: Result<String, String> = async {
        let (_, f) = lit_envoi(m).await?;
        let (nom, octets) = f.ok_or("Choisissez un fichier.")?;
        let md = super::convention::texte_importe(&nom, octets, c.user.id)?;
        etat.db(Some(c.role()), |db| db.set_param("facture_md", &md))?;
        Ok(format!("« {nom} » importé : vérifiez l'aperçu puis enregistrez."))
    }
    .await;
    match r {
        Ok(m) => etat.flash(&c.token, m, false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to("/factures/modele").into_response()
}

pub async fn apercu(State(etat): State<App>, c: Connecte, Form(f): Form<HashMap<String, String>>) -> Response {
    if c.role() != Role::Admin {
        return StatusCode::FORBIDDEN.into_response();
    }
    let d = match etat.db(Some(c.role()), |db| Donnees::charge(db)) {
        Ok(d) => d,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    };
    let choix = f.get("facture").cloned().unwrap_or_default();
    let (client, x, fa) = exemple(&d, choix.parse().ok(), &choix);
    let texte = crate::convention::remplit(f.get("facture_md").map(|s| s.as_str()).unwrap_or(""), &valeurs(&d, &client, &x, &fa));
    let calc = d.calc(&x);
    let deja = if fa.genre == "solde" {
        if fa.id == 0 { calc.acompte } else { d.factures.iter().filter(|y| y.devis_id == x.id && y.genre == "acompte" && y.statut != "annulee").map(|y| y.montant).sum() }
    } else {
        0.0
    };
    let tmp = std::env::temp_dir().join(format!("apercu-facture-{}-{}.pdf", std::process::id(), c.user.id));
    let r = crate::pdf::facture_md_pdf(&tmp, &d.entete(), &fa, &x, &client, &calc, deja, &crate::convention::analyse(&texte));
    let octets = r.and_then(|_| std::fs::read(&tmp).map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&tmp);
    match octets {
        Ok(o) => ([(header::CONTENT_TYPE, "application/pdf"), (header::CONTENT_DISPOSITION, "inline; filename=\"facture.pdf\""), (header::CACHE_CONTROL, "no-store")], o).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("Aperçu impossible : {e}")).into_response(),
    }
}

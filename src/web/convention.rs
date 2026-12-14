//! Éditeur de la convention intégrée : texte Markdown (importable depuis .md, .txt ou .docx),
//! mis en page avec la même trame que les devis et factures, aperçu PDF en direct.

use super::{lit_envoi, page, titre, App, Connecte};
use crate::comptes::Role;
use crate::convention;
use crate::documents;
use crate::metier::Donnees;
use crate::pdf;
use axum::extract::{Multipart, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use maud::{html, PreEscaped};
use std::collections::HashMap;

fn refuse(etat: &App, c: &Connecte) -> Option<Response> {
    (c.role() != Role::Admin).then(|| super::erreur(etat, c, "contrats", "Réservé aux administrateurs."))
}

fn charge(etat: &App, c: &Connecte) -> Result<Donnees, String> {
    etat.db(Some(c.role()), |db| Donnees::charge(db))
}

pub async fn ecran(State(etat): State<App>, c: Connecte) -> Response {
    if let Some(r) = refuse(&etat, &c) {
        return r;
    }
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(e) => return super::erreur(&etat, &c, "contrats", &e),
    };
    let md = convention::modele(&d.params);
    let (client, x) = super::mise_en_page::exemple(&d);
    let valeurs = valeurs_exemple(&d, &x, &client);
    let nb_champs = valeurs.len();
    let mut devis: Vec<_> = d.devis.iter().collect();
    devis.sort_by_key(|x| std::cmp::Reverse(x.premier_jour().unwrap_or(x.date_devis)));
    devis.truncate(60);
    page(
        &etat,
        &c,
        "contrats",
        "Convention",
        html! {
            (titre("Modèle de convention", "Texte de la convention, mis en page comme les devis et factures (logos, couleurs, pied de page de la Mise en page)."))
            div.editeur {
                form #conv method="post" action="/contrats/modele/apercu" target="apercu" {
                    div.carte {
                        label.case { input type="checkbox" name="convention_integree" value="1" checked[documents::convention_integree(&d)];
                            strong { "Utiliser ce texte pour les conventions" } " (sinon : modèle Word)" }
                        div.grille2 {
                            label { "Titre en haut à droite" input name="convention_titre" value=(documents::titre_convention(&d)); }
                            label.case { input type="checkbox" name="convention_adresses" value="1" checked[d.p("convention_adresses") == "1"]; "Blocs adresse (établissement / client)" }
                        }
                        label { "Texte (Markdown)"
                            textarea #md name="convention_md" rows="30" spellcheck="false" { (md) } }
                        div.actions {
                            button.principal type="submit" formaction="/contrats/modele" formtarget="_self" { "Enregistrer" }
                            label.en-ligne { "Aperçu avec :"
                                select name="devis" {
                                    option value="" { "exemple fictif" }
                                    @for x in &devis { option value=(x.id) { (x.numero) " — " (d.client_nom(x.client_id)) } }
                                }
                            }
                            a.bouton href="/contrats" { "Retour aux contrats" }
                        }
                    }
                }
                div.apercu {
                    iframe #apercu name="apercu" title="Aperçu de la convention" {}
                }
            }
            div.deux-colonnes {
                div.carte {
                    h3 { "Importer un texte" }
                    p.gris { "Un fichier .md ou .txt, ou votre convention Word (.docx) : titres, gras, listes, tableaux et champs de publipostage «Champ» sont repris. Le texte actuel est remplacé (pensez à l'enregistrer ailleurs si besoin)." }
                    form method="post" action="/contrats/modele/import" enctype="multipart/form-data" {
                        input type="file" name="fichier" accept=".md,.markdown,.txt,.docx" required;
                        button.petit type="submit" { "Importer" }
                    }
                    form method="post" action="/contrats/modele/defaut" onsubmit="return confirm('Remplacer le texte par le modèle proposé ?')" {
                        button.petit.danger type="submit" { "Revenir au modèle proposé" }
                    }
                }
                div.carte {
                    h3 { "Mémo" }
                    pre.memo { "# Grand titre\n## Sous-titre\n### Article\nParagraphe avec **gras**.\n- puce        1. liste numérotée\n> encadré\n| Col 1 | Col 2 |\n|---|---|\n| a | b |\n---   (ligne)\nligne vide en plus, ou <br> seul : sauter une ligne\ntexte<br>suite : retour à la ligne\n\\newpage   (saut de page)" }
                    p.gris { "Champs : écrire " code { "{Asso}" } ", " code { "{{Asso}}" } " ou " code { "«Asso»" } "." }
                    details.champs { summary { "Champs disponibles (" (nb_champs) ") — cliquer pour insérer dans le texte" }
                        @for th in convention::THEMES {
                            @let liste: Vec<_> = valeurs.iter().filter(|(k, _)| convention::theme(k) == th).collect();
                            @if !liste.is_empty() {
                                h4 { (th) }
                                table.champs {
                                    @for (k, v) in liste {
                                        tr {
                                            td { button.champ type="button" data-champ={ "{" (k) "}" } title="Insérer dans le texte" { "{" (k) "}" } }
                                            td.gris { (v) }
                                        }
                                    }
                                }
                            }
                        }
                        p.aide { "Valeurs de l'exemple fictif. " a href="/champs" { "Tous les champs (factures, mails…)" } }
                    }
                }
            }
            script { (PreEscaped(r#"
(function(){
  const f = document.getElementById('conv');
  let t = null;
  const go = () => { f.requestSubmit ? f.requestSubmit() : f.submit(); };
  f.addEventListener('input', () => { clearTimeout(t); t = setTimeout(go, 900); });
  f.addEventListener('change', () => { clearTimeout(t); t = setTimeout(go, 200); });
  go();
  // clic sur un champ : insertion à la place du curseur dans le texte
  const md = document.getElementById('md');
  document.querySelectorAll('button.champ').forEach(b => b.addEventListener('click', () => {
    const t = b.dataset.champ, a = md.selectionStart ?? md.value.length, z = md.selectionEnd ?? a;
    md.setRangeText(t, a, z, 'end');
    md.focus();
    md.dispatchEvent(new Event('input', { bubbles: true }));
  }));
})();
"#)) }
        },
    )
    .into_response()
}

/// Valeurs des champs ; pour le client fictif de l'exemple, ses coordonnées sont ajoutées.
pub(super) fn valeurs_exemple(d: &Donnees, x: &crate::db::Devis, client: &crate::db::Client) -> std::collections::BTreeMap<String, String> {
    let mut valeurs = documents::valeurs_contrat(d, x);
    if d.client(x.client_id).is_none() {
        for (k, v) in [
            ("Asso", &client.nom),
            ("Associationent", &client.nom),
            ("Client_", &client.nom),
            ("Contact", &client.contact),
            ("Adresse", &client.adresse),
            ("Adresse_", &client.adresse),
            ("Code_Postal", &client.code_postal),
            ("Ville", &client.ville),
            ("Ville_", &client.ville),
            ("Pays", &client.pays),
            ("Email", &client.email),
            ("Telephone", &client.telephone),
        ] {
            valeurs.insert(k.into(), v.clone());
        }
        valeurs.insert("Adresse_Complete".into(), client.adresse_complete());
    }
    valeurs
}

fn enregistre_params(etat: &App, c: &Connecte, f: &HashMap<String, String>) -> Result<(), String> {
    let md = f.get("convention_md").map(|s| s.replace("\r\n", "\n")).unwrap_or_default();
    etat.db(Some(c.role()), |db| {
        db.set_param("convention_md", &md)?;
        db.set_param("convention_titre", f.get("convention_titre").map(|s| s.trim()).unwrap_or(""))?;
        db.set_param("convention_integree", if f.contains_key("convention_integree") { "1" } else { "0" })?;
        db.set_param("convention_adresses", if f.contains_key("convention_adresses") { "1" } else { "0" })?;
        Ok(())
    })
}

pub async fn enregistre(State(etat): State<App>, c: Connecte, Form(f): Form<HashMap<String, String>>) -> Response {
    if let Some(r) = refuse(&etat, &c) {
        return r;
    }
    match enregistre_params(&etat, &c, &f) {
        Ok(()) => etat.flash(&c.token, "Modèle de convention enregistré.", false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to("/contrats/modele").into_response()
}

pub async fn defaut(State(etat): State<App>, c: Connecte) -> Response {
    if let Some(r) = refuse(&etat, &c) {
        return r;
    }
    match etat.db(Some(c.role()), |db| db.set_param("convention_md", "")) {
        Ok(()) => etat.flash(&c.token, "Modèle proposé rétabli.", false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to("/contrats/modele").into_response()
}

pub async fn importe(State(etat): State<App>, c: Connecte, m: Multipart) -> Response {
    if let Some(r) = refuse(&etat, &c) {
        return r;
    }
    let r: Result<String, String> = async {
        let (_, f) = lit_envoi(m).await?;
        let (nom, octets) = f.ok_or("Choisissez un fichier.")?;
        let md = texte_importe(&nom, octets, c.user.id)?;
        etat.db(Some(c.role()), |db| db.set_param("convention_md", &md))?;
        Ok(format!("« {nom} » importé : vérifiez l'aperçu puis enregistrez."))
    }
    .await;
    match r {
        Ok(m) => etat.flash(&c.token, m, false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to("/contrats/modele").into_response()
}

/// Fichier importé (.md, .txt, .docx) → texte Markdown.
pub(super) fn texte_importe(nom: &str, octets: Vec<u8>, user: i64) -> Result<String, String> {
    let ext = std::path::Path::new(nom).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let md = if ext == "docx" {
        if !documents::ressemble_docx(&octets) {
            return Err("Ce fichier n'est pas un document Word .docx.".to_string());
        }
        let tmp = std::env::temp_dir().join(format!("import-md-{}-{user}.docx", std::process::id()));
        std::fs::write(&tmp, &octets).map_err(|e| e.to_string())?;
        let r = convention::depuis_docx(&tmp);
        let _ = std::fs::remove_file(&tmp);
        r?
    } else if ["md", "markdown", "txt"].contains(&ext.as_str()) {
        String::from_utf8(octets).map_err(|_| "Le fichier texte doit être en UTF-8.".to_string())?.replace("\r\n", "\n")
    } else {
        return Err("Formats acceptés : .md, .txt ou .docx.".into());
    };
    if md.trim().is_empty() {
        return Err("Le fichier ne contient pas de texte.".into());
    }
    Ok(md)
}

/// Aperçu PDF du texte saisi (non enregistré), sur un devis choisi ou l'exemple fictif.
pub async fn apercu(State(etat): State<App>, c: Connecte, Form(f): Form<HashMap<String, String>>) -> Response {
    if c.role() != Role::Admin {
        return StatusCode::FORBIDDEN.into_response();
    }
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    };
    let choisi = f.get("devis").and_then(|s| s.parse::<i64>().ok()).and_then(|id| d.devis_by_id(id)).cloned();
    let (client, x) = match choisi {
        Some(x) => (d.client(x.client_id).cloned().unwrap_or_default(), x),
        None => super::mise_en_page::exemple(&d),
    };
    let valeurs = valeurs_exemple(&d, &x, &client);
    let md = f.get("convention_md").cloned().unwrap_or_default();
    let texte = convention::remplit(&md, &valeurs);
    let titre = f.get("convention_titre").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "Convention / Vereinbarung".into());
    let tmp = std::env::temp_dir().join(format!("apercu-conv-{}-{}.pdf", std::process::id(), c.user.id));
    let r = pdf::convention_pdf(&tmp, &d.entete(), &titre, &x.numero, d.today, &client, &convention::analyse(&texte), f.contains_key("convention_adresses"));
    let octets = r.and_then(|_| std::fs::read(&tmp).map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&tmp);
    match octets {
        Ok(o) => ([(header::CONTENT_TYPE, "application/pdf"), (header::CONTENT_DISPOSITION, "inline; filename=\"convention.pdf\""), (header::CACHE_CONTROL, "no-store")], o).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("Aperçu impossible : {e}")).into_response(),
    }
}

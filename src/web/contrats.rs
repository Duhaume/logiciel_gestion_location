//! Contrats (conventions) : préparation depuis un devis et le modèle Word, génération Word + PDF, suivi,
//! envoi des modèles Word.

use super::{bouton_post, fichier, lit_envoi, non_trouve, page, telechargement, titre, App, Connecte};
use crate::db::Contrat;
use crate::docx;
use crate::documents::{self, ressemble_doc, ressemble_docx};
use crate::metier::{dossier_televersements, safe_name, statut_contrat, statut_devis, Donnees};
use crate::pricing;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use maud::html;
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};

fn charge(etat: &App, c: &Connecte) -> Result<Donnees, Response> {
    etat.db(Some(c.role()), |db| Donnees::charge(db)).map_err(|e| super::erreur(etat, c, "contrats", &e))
}

#[derive(Deserialize, Default)]
pub struct Choix {
    devis: Option<i64>,
    dl: Option<String>,
    /// « md » (texte) ou « word » ; absent : réglage du modèle de convention
    format: Option<String>,
}

pub async fn ecran(State(etat): State<App>, c: Connecte, Query(q): Query<Choix>) -> Response {
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let ecrire = c.peut_ecrire();
    let choisi = q.devis.and_then(|id| d.devis_by_id(id));
    let mut proposes: Vec<_> = d.devis.iter().filter(|x| x.statut == "accepte" || x.statut == "envoye" || Some(x.id) == q.devis).collect();
    proposes.sort_by_key(|x| std::cmp::Reverse(x.premier_jour().unwrap_or(x.date_devis)));
    let texte = match q.format.as_deref() {
        Some("md") => true,
        Some("word") => false,
        _ => documents::convention_integree(&d),
    };
    let prepa = choisi.map(|x| documents::prepare_contrat_mode(&d, x, texte));
    page(
        &etat,
        &c,
        "contrats",
        "Contrats",
        html! {
            (titre("Contrats", if documents::convention_integree(&d) { "Conventions de mise à disposition, mises en page comme les devis et factures." } else { "Conventions de mise à disposition générées à partir de votre modèle Word." }))
            @if c.role() == crate::comptes::Role::Admin {
                p { a.bouton.petit href="/contrats/modele" { "✎ Modèle de convention (texte / Markdown)" } }
            }
            (telechargement(q.dl.as_deref()))
            @if ecrire {
                form.barre method="get" action="/contrats" {
                    label.en-ligne for="devis" { "Préparer un contrat pour le devis :" }
                    select #devis name="devis" onchange="this.form.submit()" {
                        option value="" selected[choisi.is_none()] { "Choisir un devis…" }
                        @for x in &proposes {
                            option value=(x.id) selected[Some(x.id) == q.devis] {
                                (x.numero) " — " (d.client_nom(x.client_id)) " (" (statut_devis(&x.statut).0) ")"
                            }
                        }
                    }
                    noscript { button type="submit" { "Préparer" } }
                }
            }
            @if let (Some(x), Some(p), true) = (choisi, &prepa, ecrire) {
                @let utilises: HashSet<String> = p.champs_modele.iter().map(|k| docx::norm(k)).collect();
                @let mut cles: Vec<&String> = p.valeurs.keys().collect();
                @let _ = cles.sort_by_key(|k| (!utilises.contains(&docx::norm(k)), (*k).clone()));
                div.carte {
                    h3 { "Convention pour " span.mono { (x.numero) } " — " (d.client_nom(x.client_id)) }
                    form.barre.format-facture method="get" action="/contrats" {
                        input type="hidden" name="devis" value=(x.id);
                        span.gris { "Format : " }
                        label.case { input type="radio" name="format" value="md" checked[texte] onchange="this.form.submit()"; "Texte (Markdown) → PDF" }
                        label.case { input type="radio" name="format" value="word" checked[!texte] onchange="this.form.submit()"; "Modèle Word" }
                    }
                    @if texte {
                        div.ligne-modele { span { strong { "Modèle : " } "convention intégrée (texte)" }
                            @if c.role() == crate::comptes::Role::Admin { a.bouton.petit href="/contrats/modele" { "Modifier le texte" } } }
                    } @else {
                    div.ligne-modele {
                        span { strong { "Modèle Word : " }
                            @if p.modele.is_empty() { "aucun modèle choisi" }
                            @else { (std::path::Path::new(&p.modele).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()) }
                        }
                        @if c.peut_envoyer_word() {
                        form method="post" action="/modeles/modele_contrat" enctype="multipart/form-data" {
                            input type="hidden" name="retour" value={ "/contrats?format=word&devis=" (x.id) };
                            input type="file" name="fichier" accept=".docx,.doc" required;
                            button.petit type="submit" { "Envoyer un autre modèle" }
                        }
                        }
                    }
                    }
                    @if let Some(e) = &p.erreur_modele { p.message.rouge { (e) } }
                    @if !p.champs_modele.is_empty() {
                        p.gris { "Champs trouvés dans le modèle : " (p.champs_modele.join(", ")) }
                    } @else if !p.modele.is_empty() {
                        p.message.orange { "Aucun champ de fusion trouvé dans ce modèle. Ajoutez des champs de publipostage Word (ex. Associationent) ou des repères {{Associationent}}." }
                    } @else {
                        p.message.orange { "Envoyez votre modèle de convention (.docx) : ses champs de publipostage seront remplis avec les données du devis." }
                    }
                    form method="post" action="/contrats/generer" {
                        input type="hidden" name="devis_id" value=(x.id);
                        input type="hidden" name="format" value=(if texte { "md" } else { "word" });
                        h3 { "Valeurs (modifiables avant génération)" }
                        div.valeurs {
                            @for k in &cles {
                                @let dans_modele = utilises.contains(&docx::norm(k));
                                label class=[dans_modele.then_some("utilise")] {
                                    (k)
                                    input type="hidden" name="cle" value=(k);
                                    input name="valeur" value=(p.valeurs.get(*k).cloned().unwrap_or_default());
                                }
                            }
                        }
                        div.actions {
                            @if !texte {
                                label.case { input type="checkbox" name="pdf" value="1" checked; "Archiver aussi en PDF" }
                            }
                            button.principal type="submit" disabled[p.modele.is_empty()] { "Générer le contrat" }
                            a.bouton href="/contrats" { "Fermer" }
                        }
                    }
                }
            }

            h2 { "Contrats générés" }
            @if d.contrats.is_empty() { p.gris { "Aucun contrat pour l'instant." } } @else {
            table {
                thead { tr { th { "Date" } th { "Devis" } th { "Client" } th { "Fichier" } th { "Statut" } th { "Actions" } } }
                tbody {
                    @for k in &d.contrats {
                        @let x = d.devis_by_id(k.devis_id);
                        @let (st, cl) = statut_contrat(&k.statut);
                        @let a_pdf = k.pdf.as_ref().map(|p| std::path::Path::new(p).exists()).unwrap_or(false);
                        @let seul_pdf = k.fichier.to_lowercase().ends_with(".pdf");
                        tr {
                            td { (pricing::date_fr(k.date_creation)) }
                            td { @if let Some(x) = x { a.mono href={ "/devis/" (x.id) } { (x.numero) } } }
                            td { (x.map(|x| d.client_nom(x.client_id)).unwrap_or_default()) }
                            td { (std::path::Path::new(&k.fichier).file_stem().map(|f| f.to_string_lossy().to_string()).unwrap_or_default())
                                 br; small class=(if a_pdf { "vert" } else { "gris" }) { @if seul_pdf { "PDF (texte intégré)" } @else if a_pdf { "Word + PDF" } @else { "Word" } } }
                            td { span class={ "statut " (cl) } { (st) } }
                            td { div.actions-ligne {
                                (super::bouton_voir(&format!("/contrats/{}/pdf", k.id), &format!("Convention {}", x.map(|x| x.numero.clone()).unwrap_or_default()), "petit"))
                                a.bouton.petit href={ "/contrats/" (k.id) "/pdf" } title="Télécharger le PDF (refait si le Word a été modifié)" { "PDF" }
                                @if !seul_pdf {
                                a.bouton.petit href={ "/contrats/" (k.id) "/word" } title="Télécharger le Word pour le modifier" { "Word" }
                                }
                                @if c.peut_envoyer_word() && !seul_pdf {
                                    details.envoi {
                                        summary.bouton.petit title="Renvoyer le Word modifié" { "↑" }
                                        form method="post" action={ "/contrats/" (k.id) "/word" } enctype="multipart/form-data" {
                                            input type="file" name="fichier" accept=".docx" required;
                                            button.principal.petit type="submit" { "Remplacer le Word" }
                                        }
                                    }
                                }
                                @if k.signe.as_deref().map(|p| std::path::Path::new(p).is_file()).unwrap_or(false) {
                                    a.bouton.petit.vert href={ "/contrats/" (k.id) "/signe" } target="_blank" title="Version signée déposée" { "✔ Signée" }
                                }
                                @if ecrire {
                                    details.envoi {
                                        summary.bouton.petit title="Déposer la convention signée (scan ou PDF signé)" { "↑ Signée" }
                                        form method="post" action={ "/contrats/" (k.id) "/signe" } enctype="multipart/form-data" {
                                            input type="file" name="fichier" accept=(accept_signe(&c)) required;
                                            button.principal.petit type="submit" { "Déposer la version signée" }
                                        }
                                    }
                                    @if k.statut == "genere" { (statut_bouton(k.id, "envoye", "Envoyé")) }
                                    @if k.statut != "signe" { (statut_bouton(k.id, "signe", "✔ Signé")) }
                                    (bouton_post(&format!("/contrats/{}/supprimer", k.id), "Retirer", "petit danger", Some("Retirer ce contrat de la liste ? (le fichier Word est conservé)")))
                                }
                            } }
                        }
                    }
                }
            }
            }
        },
    )
    .into_response()
}

fn statut_bouton(id: i64, statut: &str, texte: &str) -> maud::Markup {
    html! {
        form.en-ligne method="post" action={ "/contrats/" (id) "/statut" } {
            input type="hidden" name="statut" value=(statut);
            button.petit type="submit" { (texte) }
        }
    }
}

/// Génère la convention : Word (+ PDF), puis l'enregistre et la télécharge.
pub async fn genere(State(etat): State<App>, c: Connecte, axum_extra::extract::Form(f): axum_extra::extract::Form<FormGenere>) -> Response {
    let r = async {
        if !c.peut_ecrire() {
            return Err("Votre compte est en consultation seule : modification impossible.".to_string());
        }
        let d = etat.db(Some(c.role()), |db| Donnees::charge(db))?;
        let x = d.devis_by_id(f.devis_id).ok_or("Ce devis n'existe plus.")?;
        let valeurs: BTreeMap<String, String> = f.cle.iter().cloned().zip(f.valeur.iter().cloned()).collect();
        let texte = match f.format.as_str() {
            "md" => true,
            "word" => false,
            _ => documents::convention_integree(&d),
        };
        let cree = documents::genere_contrat_mode(&d, x, &valeurs, f.pdf.is_some(), texte)?;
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
        let id = etat.db(Some(c.role()), |db| -> Result<i64, String> {
            let id = db.insert_contrat(&k)?;
            if let Some(p) = &cree.pdf {
                db.set_contrat_pdf(id, &p.to_string_lossy())?;
            }
            Ok(id)
        })?;
        Ok((id, cree))
    }
    .await;
    match r {
        Ok((id, cree)) => {
            let (msg, err) = match &cree.erreur_pdf {
                Some(e) => (format!("{} Word créé, mais pas le PDF : {e}", cree.message), true),
                None => (format!("{}.", cree.message), false),
            };
            etat.flash(&c.token, msg, err);
            let quoi = if cree.pdf.is_some() { "pdf" } else { "word" };
            Redirect::to(&format!("/contrats?dl=/contrats/{id}/{quoi}")).into_response()
        }
        Err(e) => {
            etat.flash(&c.token, e, true);
            Redirect::to(&format!("/contrats?devis={}", f.devis_id)).into_response()
        }
    }
}

#[derive(Deserialize, Default)]
pub struct FormGenere {
    devis_id: i64,
    #[serde(default)]
    cle: Vec<String>,
    #[serde(default)]
    valeur: Vec<String>,
    pdf: Option<String>,
    #[serde(default)]
    format: String,
}

fn trouve(d: &Donnees, id: i64) -> Option<Contrat> {
    d.contrats.iter().find(|k| k.id == id).cloned()
}

pub async fn pdf(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, Query(v): Query<super::Vue>) -> Response {
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let Some(k) = trouve(&d, id) else { return non_trouve(&etat, &c, "contrats") };
    match documents::pdf_a_jour(Some(&k.fichier), k.pdf.as_deref()) {
        Ok(Some(p)) => {
            let _ = etat.db(None, |db| db.set_contrat_pdf(k.id, &p.to_string_lossy()));
            super::fichier_mode(&p, "application/pdf", v.en_ligne())
        }
        Ok(None) => (StatusCode::NOT_FOUND, "Ni le fichier Word ni le PDF ne sont plus à leur place.").into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("Le PDF n'a pas pu être fait : {e}")).into_response(),
    }
}

pub async fn word(State(etat): State<App>, c: Connecte, Path(id): Path<i64>) -> Response {
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let Some(k) = trouve(&d, id) else { return non_trouve(&etat, &c, "contrats") };
    fichier(std::path::Path::new(&k.fichier), "application/octet-stream")
}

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
        let k = trouve(&d, id).ok_or("Ce contrat n'existe plus.")?;
        std::fs::write(&k.fichier, &octets).map_err(|e| format!("Fichier non enregistré : {e}"))?;
        Ok("Word du contrat remplacé : le PDF sera refait à sa prochaine ouverture.".to_string())
    }
    .await;
    match r {
        Ok(m) => etat.flash(&c.token, m, false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to("/contrats").into_response()
}

/// Formats proposés pour déposer une convention signée (Word : administrateurs seulement).
pub fn accept_signe(c: &Connecte) -> &'static str {
    if c.peut_envoyer_word() { ".pdf,.jpg,.jpeg,.png,.docx" } else { ".pdf,.jpg,.jpeg,.png" }
}

/// Nom de la version signée : celui du fichier de base, suivi de « -S » (extension du fichier déposé).
pub fn nom_signe(k: &Contrat, ext: &str) -> String {
    let base = k.pdf.as_deref().unwrap_or(&k.fichier);
    let stem = std::path::Path::new(base).file_stem().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| format!("Convention {}", k.id));
    format!("{stem}-S.{ext}")
}

/// Dépôt de la convention signée : rangée dans le dossier de la location, contrat « Signé », devis « Accepté ».
pub async fn depose_signe(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, m: Multipart) -> Response {
    let mut retour = "/contrats".to_string();
    let r = async {
        if !c.peut_ecrire() {
            return Err("Votre compte est en consultation seule.".to_string());
        }
        let (champs, f) = lit_envoi(m).await?;
        if let Some(r) = champs.get("retour").filter(|r| r.starts_with("/devis/") && !r.contains("//")) {
            retour = r.clone();
        }
        let (nom, octets) = f.ok_or("Choisissez le fichier de la convention signée.")?;
        let ext = std::path::Path::new(&nom).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !["pdf", "jpg", "jpeg", "png", "docx"].contains(&ext.as_str()) {
            return Err("Formats acceptés : PDF, JPG, PNG ou Word (.docx).".into());
        }
        if ext == "docx" && !c.peut_envoyer_word() {
            return Err("Déposez la version signée en PDF ou en image : l'envoi de fichiers Word est réservé aux administrateurs.".into());
        }
        etat.db(Some(c.role()), |db| {
            let d = Donnees::charge(db)?;
            let k = trouve(&d, id).ok_or("Ce contrat n'existe plus.")?;
            let x = d.devis_by_id(k.devis_id).ok_or("Devis introuvable.")?;
            let dossier = documents::dossier_location(&d, x);
            std::fs::create_dir_all(&dossier).map_err(|e| format!("Dossier non créé : {e}"))?;
            let chemin = dossier.join(nom_signe(&k, &ext));
            std::fs::write(&chemin, &octets).map_err(|e| format!("Fichier non enregistré : {e}"))?;
            db.set_contrat_signe(id, &chemin.to_string_lossy())?;
            if x.statut != "accepte" {
                db.set_devis_statut(x.id, "accepte", d.today)?;
            }
            Ok(format!("Convention signée déposée : {}", chemin.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()))
        })
    }
    .await;
    match r {
        Ok(m) => etat.flash(&c.token, m, false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to(&retour).into_response()
}

/// Ouvre la version signée.
pub async fn signe(State(etat): State<App>, c: Connecte, Path(id): Path<i64>) -> Response {
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    match trouve(&d, id).and_then(|k| k.signe).map(std::path::PathBuf::from).filter(|p| p.is_file()) {
        Some(p) => {
            let nom = p.to_string_lossy().to_string();
            super::fichier_mode(&p, crate::mails::type_mime(&nom), true)
        }
        None => non_trouve(&etat, &c, "contrats"),
    }
}

#[derive(Deserialize)]
pub struct FormStatut {
    statut: String,
    /// page où revenir (fiche du devis, calendrier) ; sinon la liste des contrats
    #[serde(default)]
    retour: String,
}

/// « Signé » passe aussi le devis en « Accepté » (daté du jour) s'il ne l'était pas.
pub async fn statut(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, Form(f): Form<FormStatut>) -> Response {
    let r = etat.db(Some(c.role()), |db| -> Result<(), String> {
        if !["genere", "envoye", "signe"].contains(&f.statut.as_str()) {
            return Err("Statut inconnu.".into());
        }
        let d = Donnees::charge(db)?;
        let k = trouve(&d, id).ok_or("Ce contrat n'existe plus.")?;
        db.set_contrat_statut(id, &f.statut)?;
        if f.statut == "signe" {
            if let Some(x) = d.devis_by_id(k.devis_id) {
                if x.statut != "accepte" {
                    db.set_devis_statut(x.id, "accepte", d.today)?;
                }
            }
        }
        Ok(())
    });
    match r {
        Ok(()) => etat.flash(&c.token, format!("Contrat : {}.", statut_contrat(&f.statut).0.to_lowercase()), false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    let ok = (f.retour.starts_with("/devis/") || f.retour.starts_with("/calendrier")) && !f.retour.contains("//");
    Redirect::to(if ok { f.retour.as_str() } else { "/contrats" }).into_response()
}

pub async fn supprime(State(etat): State<App>, c: Connecte, Path(id): Path<i64>) -> Response {
    match etat.db(Some(c.role()), |db| db.delete_contrat(id)) {
        Ok(()) => etat.flash(&c.token, "Contrat retiré de la liste (le fichier Word est conservé).", false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to("/contrats").into_response()
}

/// Envoi d'un modèle Word (convention, facture d'acompte, facture) : rangé à côté de la base, puis choisi.
pub async fn envoie_modele(State(etat): State<App>, c: Connecte, Path(cle): Path<String>, m: Multipart) -> Response {
    let mut retour = "/contrats".to_string();
    let r = async {
        if !["modele_contrat", "modele_facture", "modele_facture_acompte"].contains(&cle.as_str()) {
            return Err("Modèle inconnu.".to_string());
        }
        if !c.peut_envoyer_word() {
            return Err("Envoi de fichiers Word réservé aux administrateurs.".to_string());
        }
        let (champs, f) = lit_envoi(m).await?;
        if let Some(r) = champs.get("retour").filter(|r| r.starts_with('/') && !r.starts_with("//")) {
            retour = r.clone();
        }
        let (nom, octets) = f.ok_or("Choisissez le fichier Word du modèle.")?;
        let ext = std::path::Path::new(&nom).extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
        let ok = (ext == "docx" && ressemble_docx(&octets)) || (ext == "doc" && ressemble_doc(&octets));
        if !ok {
            return Err("Le modèle doit être un fichier Word (.docx ou .doc).".into());
        }
        let stem = std::path::Path::new(&nom).file_stem().map(|s| safe_name(&s.to_string_lossy())).unwrap_or_else(|| "modele".into());
        let dossier = dossier_televersements("modeles");
        std::fs::create_dir_all(&dossier).map_err(|e| format!("Dossier des modèles : {e}"))?;
        let cible = dossier.join(format!("{stem}.{ext}"));
        std::fs::write(&cible, &octets).map_err(|e| format!("Modèle non enregistré : {e}"))?;
        etat.db(Some(c.role()), |db| db.set_param(&cle, &cible.to_string_lossy()))?;
        Ok(format!("Modèle « {nom} » enregistré."))
    }
    .await;
    match r {
        Ok(m) => etat.flash(&c.token, m, false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to(&retour).into_response()
}

#[cfg(test)]
mod tests_signe {
    use super::*;

    #[test]
    fn nom_signe_suit_le_fichier_de_base() {
        let mut k = Contrat {
            id: 3,
            devis_id: 1,
            modele: "m".into(),
            fichier: "/d/2026/2026-12-01 Dupont (SMJB-1)/Convention SMJB-1.docx".into(),
            date_creation: chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            statut: "envoye".into(),
            pdf: None,
            signe: None,
        };
        assert_eq!(nom_signe(&k, "pdf"), "Convention SMJB-1-S.pdf");
        k.pdf = Some("/d/x/Convention SMJB-1.pdf".into());
        assert_eq!(nom_signe(&k, "jpg"), "Convention SMJB-1-S.jpg");
    }
}

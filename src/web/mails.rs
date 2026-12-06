//! Mails : rédaction depuis un devis (modèle, repères, pièces jointes), envoi SMTP ou fichier .eml,
//! journal des envois, modèles de mail, réglages d'envoi.

use super::{bouton_post, non_trouve, page, titre, App, Connecte};
use crate::comptes::Role;
use crate::db::Devis;
use crate::mails::{self, Brouillon, Envoi, ModeleMail, Reglages, CLES_MAIL, CLE_MDP};
use crate::metier::Donnees;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use maud::{html, Markup};
use serde::Deserialize;
use std::collections::HashMap;

fn charge(etat: &App, c: &Connecte) -> Result<Donnees, Response> {
    etat.db(Some(c.role()), |db| Donnees::charge(db)).map_err(|e| super::erreur(etat, c, "mails", &e))
}

/// Pièces cochées d'office selon le modèle choisi.
fn pieces_par_defaut(d: &Donnees, x: &Devis, cle: &str, facture: Option<i64>) -> Vec<String> {
    let factures = d.factures.iter().filter(|f| f.devis_id == x.id && f.statut != "annulee");
    match cle {
        "devis" => vec!["devis".into()],
        "convention" => d
            .contrats
            .iter()
            .filter(|k| k.devis_id == x.id)
            .max_by_key(|k| (k.date_creation, k.id))
            .map(|k| format!("contrat:{}", k.id))
            .into_iter()
            .chain(factures.filter(|f| f.genre == "acompte").map(|f| format!("facture:{}", f.id)))
            .collect(),
        "solde" => factures.filter(|f| f.genre != "acompte" && f.statut == "emise").map(|f| format!("facture:{}", f.id)).collect(),
        "relance" => match facture {
            Some(id) => vec![format!("facture:{id}")],
            None => factures.filter(|f| f.statut == "emise").map(|f| format!("facture:{}", f.id)).collect(),
        },
        _ => facture.map(|id| vec![format!("facture:{id}")]).unwrap_or_default(),
    }
}

struct Saisie {
    modele: i64,
    facture: Option<i64>,
    a: String,
    cc: String,
    objet: String,
    corps: String,
    pieces: Vec<String>,
}

fn ecran_mail(etat: &App, c: &Connecte, d: &Donnees, x: &Devis, modeles: &[ModeleMail], s: &Saisie, envois: &[Envoi], erreur: Option<&str>) -> Markup {
    let r = Reglages::depuis(&d.params);
    let client = d.client(x.client_id);
    let possibles = mails::pieces_possibles(d, x);
    let admin = c.role() == Role::Admin;
    page(
        etat,
        c,
        "devis",
        "Envoyer par mail",
        html! {
            p { a href={ "/devis/" (x.id) } { "← Devis " (x.numero) } }
            (titre(&format!("Envoyer par mail — {}", d.client_nom(x.client_id)), &format!("Devis {} · {}", x.numero, crate::pricing::texte_dates(x).0)))
            @if let Some(e) = erreur { div.flash.erreur { (e) } }
            @if r.adresse.is_empty() {
                div.flash.avertissement {
                    "L'adresse d'envoi n'est pas encore réglée. "
                    @if admin { a href="/parametres#mail" { "Paramètres → Envoi des mails" } } @else { "Demandez à un administrateur de la régler (Paramètres → Envoi des mails)." }
                }
            }
            @if client.map(|k| k.email.trim().is_empty()).unwrap_or(true) {
                div.flash.avertissement { "Ce client n'a pas d'adresse email dans son dossier : indiquez-la ci-dessous ou " a href={ "/clients/" (x.client_id) } { "complétez sa fiche" } "." }
            }
            form.barre method="get" action={ "/devis/" (x.id) "/mail" } {
                label.en-ligne for="modele" { "Modèle :" }
                select #modele name="modele" onchange="this.form.submit()" {
                    @for m in modeles { option value=(m.id) selected[m.id == s.modele] { (m.nom) } }
                }
                @if let Some(f) = s.facture { input type="hidden" name="facture" value=(f); }
                noscript { button type="submit" { "Choisir" } }
                a.petit href="/mails#modeles" { "Modifier les modèles" }
            }
            form.carte.mail method="post" action={ "/devis/" (x.id) "/mail" } {
                input type="hidden" name="modele" value=(s.modele);
                div.grille-form {
                    label for="a" { "À" }
                    input #a name="a" value=(s.a) placeholder="client@exemple.org" required;
                    label for="cc" { "Copie" }
                    input #cc name="cc" value=(s.cc) placeholder="facultatif — plusieurs adresses séparées par des virgules";
                    label for="objet" { "Objet" }
                    input #objet name="objet" value=(s.objet) required;
                }
                label { "Message" textarea name="corps" rows="16" { (s.corps) } }
                h3 { "Pièces jointes" }
                @if possibles.is_empty() { p.gris { "Aucun document pour ce devis." } }
                @for (code, libelle) in &possibles {
                    label.case { input type="checkbox" name="piece" value=(code) checked[s.pieces.contains(code)]; (libelle) }
                }
                p.aide { "Les PDF sont créés ou refaits au moment de l'envoi (un Word modifié est pris en compte)." }
                div.actions {
                    @if r.smtp.is_some() {
                        button.principal type="submit" name="action" value="envoyer" disabled[r.adresse.is_empty()] { "✉ Envoyer" }
                    }
                    button type="submit" name="action" value="eml" disabled[r.adresse.is_empty()] title="Fichier à ouvrir dans Outlook ou Thunderbird pour vérifier et envoyer depuis votre messagerie" { "Télécharger le mail (.eml)" }
                    @if r.copie && r.smtp.is_some() { span.gris { "Copie cachée à " (r.adresse) } }
                }
                @if r.smtp.is_none() {
                    p.aide { "Pas de serveur d'envoi réglé : le mail est préparé en fichier .eml, à ouvrir dans votre messagerie (Outlook : s'ouvre prêt à envoyer ; Thunderbird : « Modifier comme nouveau message »)." }
                }
            }
            (journal(d, envois, false))
        },
    )
}

/// Journal des envois (d'un devis, ou de tous).
fn journal(d: &Donnees, envois: &[Envoi], avec_devis: bool) -> Markup {
    html! {
        @if !envois.is_empty() {
            h2 { "Mails envoyés" }
            table {
                thead { tr { th { "Date" } @if avec_devis { th { "Devis" } } th { "À" } th { "Objet" } th { "Pièces jointes" } th { "Mode" } th { "Par" } } }
                tbody {
                    @for e in envois {
                        tr id={ "mail-" (e.id) } {
                            td.mono { (e.quand) }
                            @if avec_devis {
                                td { @if let Some(x) = e.devis_id.and_then(|i| d.devis_by_id(i)) { a.mono href={ "/devis/" (x.id) } { (x.numero) } } }
                            }
                            td { (e.destinataires) @if !e.copie.is_empty() { br; small.gris { "cc " (e.copie) } } }
                            td { (e.objet) }
                            td.gris { (e.pieces) }
                            td { @if e.mode == "smtp" { span.vert { "envoyé" } } @else { span.orange title="Fichier .eml téléchargé : envoi depuis la messagerie" { "préparé (.eml)" } } }
                            td.gris { (e.par) }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Deserialize, Default)]
pub struct Choix {
    modele: Option<String>,
    facture: Option<i64>,
}

pub async fn redige(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, Query(q): Query<Choix>) -> Response {
    if !c.peut_ecrire() {
        return super::erreur(&etat, &c, "devis", "Votre compte est en consultation seule : envoi impossible.");
    }
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let Some(x) = d.devis_by_id(id) else { return non_trouve(&etat, &c, "devis") };
    let (modeles, envois) = match etat.db(Some(c.role()), |db| -> Result<_, String> { Ok((db.modeles_mail()?, db.envois(Some(id))?)) }) {
        Ok(v) => v,
        Err(e) => return super::erreur(&etat, &c, "devis", &e),
    };
    // modèle : demandé (n° ou clé), sinon selon l'avancement du dossier
    let auto = if d.factures.iter().any(|f| f.devis_id == id && f.statut == "emise" && f.echeance < d.today) {
        "relance"
    } else if d.contrats.iter().any(|k| k.devis_id == id) {
        "convention"
    } else {
        "devis"
    };
    let voulu = q.modele.clone().unwrap_or_else(|| auto.into());
    let m = modeles
        .iter()
        .find(|m| m.id.to_string() == voulu || m.cle == voulu)
        .or_else(|| modeles.first())
        .cloned()
        .unwrap_or_default();
    let r = Reglages::depuis(&d.params);
    let v = mails::valeurs(&d, x, q.facture, &r);
    let s = Saisie {
        modele: m.id,
        facture: q.facture,
        a: d.client(x.client_id).map(|k| k.email.clone()).unwrap_or_default(),
        cc: String::new(),
        objet: mails::remplace(&m.objet, &v),
        corps: mails::remplace(&m.corps, &v),
        pieces: pieces_par_defaut(&d, x, &m.cle, q.facture),
    };
    ecran_mail(&etat, &c, &d, x, &modeles, &s, &envois, None).into_response()
}

#[derive(Deserialize, Default)]
pub struct FormMail {
    #[serde(default)]
    modele: i64,
    #[serde(default)]
    a: String,
    #[serde(default)]
    cc: String,
    #[serde(default)]
    objet: String,
    #[serde(default)]
    corps: String,
    #[serde(default)]
    piece: Vec<String>,
    #[serde(default)]
    action: String,
}

pub async fn envoie(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, axum_extra::extract::Form(f): axum_extra::extract::Form<FormMail>) -> Response {
    if !c.peut_ecrire() {
        return super::erreur(&etat, &c, "devis", "Votre compte est en consultation seule : envoi impossible.");
    }
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let Some(x) = d.devis_by_id(id).cloned() else { return non_trouve(&etat, &c, "devis") };
    let r = Reglages::depuis(&d.params);
    let par = if c.user.nom.is_empty() { c.user.login.clone() } else { c.user.nom.clone() };
    let smtp = f.action == "envoyer";

    // pièces, message et envoi : hors du moteur async (LibreOffice, serveur de mail)
    let (a, cc, objet, corps, choix, x2) = (f.a.clone(), f.cc.clone(), f.objet.clone(), f.corps.clone(), f.piece.clone(), x.clone());
    let travail = tokio::task::spawn_blocking(move || -> Result<(Vec<u8>, Vec<String>), String> {
        let de = r.expediteur()?;
        let b = Brouillon { a: mails::adresses(&a)?, cc: mails::adresses(&cc)?, objet, corps };
        let pieces = mails::prepare_pieces(&d, &x2, &choix)?;
        let noms: Vec<String> = pieces.iter().map(|p| p.nom.clone()).collect();
        if smtp {
            let s = r.smtp.as_ref().ok_or("Aucun serveur d'envoi réglé (Paramètres → Envoi des mails).")?;
            let bcc = if r.copie { Some(de.clone()) } else { None };
            let m = mails::construit(de, &b, &pieces, bcc)?;
            mails::envoie(s, &m)?;
            Ok((vec![], noms))
        } else {
            let m = mails::construit(de, &b, &pieces, None)?;
            Ok((mails::eml(&m), noms))
        }
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));

    match travail {
        Ok((eml, noms)) => {
            let quand = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
            let envoi = Envoi {
                id: 0,
                devis_id: Some(id),
                quand,
                destinataires: f.a.trim().to_string(),
                copie: f.cc.trim().to_string(),
                objet: f.objet.trim().to_string(),
                pieces: noms.join(", "),
                mode: if smtp { "smtp".into() } else { "eml".into() },
                par,
            };
            let contrats: Vec<i64> = f.piece.iter().filter_map(|p| p.strip_prefix("contrat:")).filter_map(|i| i.parse().ok()).collect();
            let _ = etat.db(Some(c.role()), |db| -> Result<(), String> {
                db.note_envoi(&envoi)?;
                // envoyé pour de bon : le dossier avance
                if smtp {
                    let d = Donnees::charge(db)?;
                    for k in d.contrats.iter().filter(|k| contrats.contains(&k.id) && k.statut == "genere") {
                        db.set_contrat_statut(k.id, "envoye")?;
                    }
                    if x.statut == "brouillon" && f.piece.iter().any(|p| p == "devis") {
                        db.set_devis_statut(x.id, "envoye", d.today)?;
                    }
                }
                Ok(())
            });
            if smtp {
                etat.flash(&c.token, format!("Mail envoyé à {} ({} pièce(s) jointe(s)).", f.a.trim(), noms.len()), false);
                Redirect::to(&format!("/devis/{id}")).into_response()
            } else {
                let nom = format!("Mail {} - {}.eml", x.numero, crate::metier::safe_name(&d_client_nom(&etat, x.client_id)));
                let ascii: String = nom.chars().map(|ch| if ch.is_ascii_alphanumeric() || " .-_".contains(ch) { ch } else { '_' }).collect();
                (
                    [(header::CONTENT_TYPE, "message/rfc822".to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{ascii}\""))],
                    eml,
                )
                    .into_response()
            }
        }
        Err(e) => {
            let d = match charge(&etat, &c) {
                Ok(d) => d,
                Err(r) => return r,
            };
            let modeles = etat.db(None, |db| db.modeles_mail()).unwrap_or_default();
            let envois = etat.db(None, |db| db.envois(Some(id))).unwrap_or_default();
            let s = Saisie { modele: f.modele, facture: None, a: f.a, cc: f.cc, objet: f.objet, corps: f.corps, pieces: f.piece };
            ecran_mail(&etat, &c, &d, &x, &modeles, &s, &envois, Some(&e)).into_response()
        }
    }
}

fn d_client_nom(etat: &App, id: i64) -> String {
    etat.db(None, |db| db.clients().ok().and_then(|v| v.into_iter().find(|k| k.id == id)).map(|k| k.nom).unwrap_or_default())
}

// ================================================================== page Mails : journal + modèles

pub async fn ecran(State(etat): State<App>, c: Connecte) -> Response {
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let (modeles, envois) = match etat.db(Some(c.role()), |db| -> Result<_, String> { Ok((db.modeles_mail()?, db.envois(None)?)) }) {
        Ok(v) => v,
        Err(e) => return super::erreur(&etat, &c, "mails", &e),
    };
    let ecrire = c.peut_ecrire();
    page(
        &etat,
        &c,
        "mails",
        "Mails",
        html! {
            (titre("Mails", "Les mails s'écrivent depuis la fiche d'un devis (bouton « Envoyer par mail »). Ici : le journal des envois et les modèles."))
            @if envois.is_empty() { p.gris { "Aucun mail envoyé pour l'instant." } }
            (journal(&d, &envois, true))
            h2 #modeles { "Modèles de mail" }
            p.aide {
                "Repères remplacés à l'envoi : {Contact}, {Asso}, {Nb_Devis}, {Lieu}, {Platz}, {Dates}, {Dates_DE}, {Prix}, {Acompte}, {Reste_a_payer}, "
                "{Validite}, {Numero_Facture}, {Montant_Facture}, {Echeance}, {Echeance_DE}, {Motif}, {Etablissement}, {Signature}… (les mêmes que ceux des conventions)."
            }
            @for m in &modeles {
                form.carte method="post" action="/mails/modeles" {
                    input type="hidden" name="id" value=(m.id);
                    div.grille2 {
                        label { "Nom du modèle" input name="nom" value=(m.nom) required disabled[!ecrire]; }
                        label { "Objet" input name="objet" value=(m.objet) required disabled[!ecrire]; }
                    }
                    label { "Message" textarea name="corps" rows="8" disabled[!ecrire] { (m.corps) } }
                    @if ecrire {
                        div.actions {
                            button.principal type="submit" { "Enregistrer" }
                            @if !m.cle.is_empty() { span.gris { "modèle proposé automatiquement (" (m.cle) ")" } }
                        }
                    }
                }
                @if ecrire && m.cle.is_empty() {
                    (bouton_post(&format!("/mails/modeles/{}/supprimer", m.id), "Supprimer ce modèle", "petit danger", Some(&format!("Supprimer le modèle « {} » ?", m.nom))))
                }
            }
            @if ecrire {
                form.carte method="post" action="/mails/modeles" {
                    h3 { "Nouveau modèle" }
                    input type="hidden" name="id" value="0";
                    div.grille2 {
                        label { "Nom du modèle" input name="nom" required placeholder="ex. Rappel des horaires"; }
                        label { "Objet" input name="objet" required placeholder="ex. Votre venue le {Date_J1}"; }
                    }
                    label { "Message" textarea name="corps" rows="6" { "Bonjour {Contact},\n\n\n\n{Signature}" } }
                    button.principal type="submit" { "Ajouter le modèle" }
                }
            }
        },
    )
    .into_response()
}

#[derive(Deserialize)]
pub struct FormModele {
    id: i64,
    nom: String,
    objet: String,
    #[serde(default)]
    corps: String,
}

pub async fn enregistre_modele(State(etat): State<App>, c: Connecte, Form(f): Form<FormModele>) -> Response {
    let m = ModeleMail { id: f.id, cle: String::new(), nom: f.nom, objet: f.objet, corps: f.corps.replace("\r\n", "\n") };
    match etat.db(Some(c.role()), |db| db.save_modele_mail(&m)) {
        Ok(_) => etat.flash(&c.token, format!("Modèle « {} » enregistré.", m.nom.trim()), false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to("/mails#modeles").into_response()
}

pub async fn supprime_modele(State(etat): State<App>, c: Connecte, Path(id): Path<i64>) -> Response {
    match etat.db(Some(c.role()), |db| db.delete_modele_mail(id)) {
        Ok(()) => etat.flash(&c.token, "Modèle supprimé.", false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to("/mails#modeles").into_response()
}

// ================================================================== réglages (Paramètres)

/// Carte « Envoi des mails » de la page Paramètres.
pub fn carte_reglages(d: &Donnees) -> Markup {
    let v = |k: &str| d.params.get(k).cloned().unwrap_or_else(|| CLES_MAIL.iter().find(|(c, _)| *c == k).map(|(_, x)| x.to_string()).unwrap_or_default());
    let mdp_connu = !d.p(CLE_MDP).is_empty();
    let securite = v("smtp_securite");
    html! {
        div.carte #mail {
            h3 { "Envoi des mails" }
            form method="post" action="/parametres/mail" {
                div.grille2 {
                    label { "Adresse d'envoi" input type="email" name="mail_adresse" value=(v("mail_adresse")) placeholder="location@exemple.org"; }
                    label { "Nom affiché" input name="mail_nom" value=(v("mail_nom")) placeholder=(d.etablissement()); }
                }
                label { "Signature ({Signature} dans les modèles ; vide = l'expéditeur des documents)" textarea name="mail_signature" rows="3" { (v("mail_signature")) } }
                label.case { input type="checkbox" name="mail_copie" value="1" checked[v("mail_copie") == "1"]; "M'envoyer une copie cachée de chaque mail (pour l'avoir dans ma boîte)" }
                h3 { "Serveur d'envoi (SMTP) — facultatif" }
                p.aide { "Sans serveur, l'application prépare un fichier .eml à ouvrir dans votre messagerie. Avec un serveur, elle envoie directement. Utilisez le serveur de votre fournisseur de messagerie (et un mot de passe d'application si la double authentification est activée)." }
                div.grille2 {
                    label { "Serveur" input name="smtp_hote" value=(v("smtp_hote")) placeholder="smtp.exemple.org"; }
                    label { "Port" input name="smtp_port" value=(v("smtp_port")) inputmode="numeric"; }
                    label { "Sécurité"
                        select name="smtp_securite" {
                            option value="starttls" selected[securite == "starttls"] { "STARTTLS (port 587, conseillé)" }
                            option value="tls" selected[securite == "tls"] { "TLS direct (port 465)" }
                            option value="aucune" selected[securite == "aucune"] { "Aucune (réseau local seulement)" }
                        }
                    }
                    label { "Identifiant" input name="smtp_utilisateur" value=(v("smtp_utilisateur")) autocomplete="off"; }
                    label { "Mot de passe" input type="password" name="smtp_mdp" autocomplete="new-password" placeholder=(if mdp_connu { "•••••••• (enregistré — laisser vide pour le garder)" } else { "" }); }
                }
                @if mdp_connu { label.case { input type="checkbox" name="smtp_oublier" value="1"; "Effacer le mot de passe enregistré" } }
                div.actions {
                    button.principal type="submit" { "Enregistrer" }
                    button type="submit" formaction="/parametres/mail/essai" { "Enregistrer et m'envoyer un mail d'essai" }
                }
            }
        }
    }
}

pub async fn enregistre_reglages(State(etat): State<App>, c: Connecte, Form(f): Form<HashMap<String, String>>) -> Response {
    let r = sauve_reglages(&etat, &c, &f).map(|_| "Réglages d'envoi enregistrés.".to_string());
    match r {
        Ok(m) => etat.flash(&c.token, m, false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to("/parametres#mail").into_response()
}

fn sauve_reglages(etat: &App, c: &Connecte, f: &HashMap<String, String>) -> Result<(), String> {
    if c.role() != Role::Admin {
        return Err("Réservé aux administrateurs.".into());
    }
    let adresse = f.get("mail_adresse").map(|s| s.trim()).unwrap_or("");
    if !adresse.is_empty() && adresse.parse::<lettre::Address>().is_err() {
        return Err(format!("Adresse d'envoi invalide : {adresse}"));
    }
    if let Some(p) = f.get("smtp_port").filter(|p| !p.trim().is_empty()) {
        p.trim().parse::<u16>().map_err(|_| "Port : nombre attendu (587, 465…).".to_string())?;
    }
    etat.db(Some(c.role()), |db| -> Result<(), String> {
        for (k, _) in CLES_MAIL {
            let val = if k == "mail_copie" {
                if f.contains_key("mail_copie") { "1".to_string() } else { "0".to_string() }
            } else {
                f.get(k).map(|s| s.replace("\r\n", "\n").trim().to_string()).unwrap_or_default()
            };
            db.set_param(k, &val)?;
        }
        if f.contains_key("smtp_oublier") {
            db.set_param(CLE_MDP, "")?;
        } else if let Some(m) = f.get("smtp_mdp").filter(|m| !m.is_empty()) {
            db.set_param(CLE_MDP, m)?;
        }
        Ok(())
    })
}

/// Enregistre puis envoie un mail d'essai à l'adresse d'envoi.
pub async fn essai(State(etat): State<App>, c: Connecte, Form(f): Form<HashMap<String, String>>) -> Response {
    let r = async {
        sauve_reglages(&etat, &c, &f)?;
        let p = etat.db(None, |db| crate::metier::charge_params(db));
        let r = Reglages::depuis(&p);
        let de = r.expediteur()?;
        let s = r.smtp.clone().ok_or("Indiquez d'abord le serveur d'envoi (SMTP).")?;
        let b = Brouillon {
            a: vec![de.clone()],
            cc: vec![],
            objet: "Essai d'envoi — Gestion des locations".into(),
            corps: format!("Ce mail confirme que l'application peut envoyer des mails par {}.\n\n{}", s.hote, r.signature),
        };
        let m = mails::construit(de, &b, &[], None)?;
        tokio::task::spawn_blocking(move || mails::envoie(&s, &m)).await.map_err(|e| e.to_string())??;
        Ok::<String, String>(format!("Mail d'essai envoyé à {} : vérifiez votre boîte de réception.", r.adresse))
    }
    .await;
    match r {
        Ok(m) => etat.flash(&c.token, m, false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to("/parametres#mail").into_response()
}

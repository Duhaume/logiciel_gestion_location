//! Onglet Mails : écrire pour un devis, envoi groupé à plusieurs clients (chacun dans sa langue),
//! journal des envois, modèles de mail (français, allemand, anglais).

use super::lots::Lot;
use super::mails::journal;
use super::{bouton_post, page, titre, App, Connecte};
use crate::db::{Client, LANGUES};
use crate::mails::{self, langue_valide, Brouillon, Envoi, ModeleMail, Reglages};
use crate::metier::{statut_devis, Donnees};
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use maud::{html, Markup};
use serde::Deserialize;
use std::collections::BTreeMap;

fn charge(etat: &App, c: &Connecte) -> Result<Donnees, Response> {
    etat.db(Some(c.role()), |db| Donnees::charge(db)).map_err(|e| super::erreur(etat, c, "mails", &e))
}

fn nom_langue(code: &str) -> &'static str {
    LANGUES.iter().find(|(c, _)| *c == code).map(|(_, l)| *l).unwrap_or("Français")
}

// ================================================================== page principale

pub async fn ecran(State(etat): State<App>, c: Connecte) -> Response {
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let modeles = match etat.db(Some(c.role()), |db| db.modeles_mail()) {
        Ok(v) => v,
        Err(e) => return super::erreur(&etat, &c, "mails", &e),
    };
    let ecrire = c.peut_ecrire();
    let mut devis: Vec<_> = d.devis.iter().filter(|x| x.statut != "annule" && x.statut != "refuse").collect();
    devis.sort_by_key(|x| std::cmp::Reverse(x.premier_jour().unwrap_or(x.date_devis)));
    let r = Reglages::depuis(&d.params);
    page(
        &etat,
        &c,
        "mails",
        "Mails",
        html! {
            (titre("Mails", "Mails aux clients : pour un devis (devis, convention, factures en pièces jointes) ou envoi groupé."))
            @if r.adresse.is_empty() {
                div.flash.avertissement { "L'adresse d'envoi n'est pas encore réglée : "
                    @if c.role() == crate::comptes::Role::Admin { a href="/parametres#mail" { "Paramètres → Envoi des mails" } } @else { "demandez-le à un administrateur" } "." }
            }
            @if ecrire {
                div.deux-colonnes {
                    div.carte {
                        h3 { "Écrire pour un devis" }
                        p.gris { "Le mail part dans la langue du client, avec le devis, la convention et les factures à joindre." }
                        form.barre method="get" action="/mails/devis" {
                            select name="devis" required {
                                option value="" { "Choisir un devis…" }
                                @for x in &devis {
                                    @let cl = d.client(x.client_id);
                                    option value=(x.id) {
                                        (x.numero) " — " (cl.map(|k| k.nom.clone()).unwrap_or_default())
                                        " (" (statut_devis(&x.statut).0) ", " (cl.map(|k| k.langue().to_uppercase()).unwrap_or_default()) ")"
                                    }
                                }
                            }
                            button.principal type="submit" { "Écrire le mail" }
                        }
                    }
                    div.carte {
                        h3 { "Envoi groupé" }
                        p.gris { "Un même message à plusieurs clients, personnalisé pour chacun ({Contact}, {Asso}) et dans sa langue." }
                        a.bouton.principal href="/mails/groupe" { "Préparer un envoi groupé" }
                    }
                }
                (etat_groupe(&etat))
            }
            @let envois = &d.envois;
            @if envois.is_empty() { p.gris { "Aucun mail envoyé pour l'instant." } }
            (journal(&d, envois, true))

            h2 #modeles { "Modèles de mail" }
            p.aide {
                "Repères remplacés à l'envoi : {Contact}, {Asso}, {Nb_Devis}, {Lieu}, {Platz}, {Dates}, {Dates_DE}, {Prix}, {Acompte}, {Reste_a_payer}, "
                "{Validite}, {Validite_DE}, {Numero_Facture}, {Montant_Facture}, {Echeance}, {Echeance_DE}, {Etablissement}, {Signature}… "
                "Envoi groupé : seulement {Contact}, {Asso}, {Ville}, {Lieu}, {Etablissement}, {Signature}."
            }
            @for (code, libelle) in LANGUES {
                details.langue-modeles open[code == "fr"] {
                    summary { h3.en-ligne { (libelle) } span.gris { " — " (modeles.iter().filter(|m| m.langue == code).count()) " modèle(s)" } }
                    @for m in modeles.iter().filter(|m| m.langue == code) { (carte_modele(m, ecrire)) }
                }
            }
            @if ecrire {
                form.carte method="post" action="/mails/modeles" {
                    h3 { "Nouveau modèle" }
                    input type="hidden" name="id" value="0";
                    div.grille3 {
                        label { "Langue" select name="langue" { @for (k, l) in LANGUES { option value=(k) { (l) } } } }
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

fn carte_modele(m: &ModeleMail, ecrire: bool) -> Markup {
    html! {
        form.carte method="post" action="/mails/modeles" {
            input type="hidden" name="id" value=(m.id);
            input type="hidden" name="langue" value=(m.langue);
            div.grille2 {
                label { "Nom du modèle" input name="nom" value=(m.nom) required disabled[!ecrire]; }
                label { "Objet" input name="objet" value=(m.objet) required disabled[!ecrire]; }
            }
            label { "Message" textarea name="corps" rows="7" disabled[!ecrire] { (m.corps) } }
            @if ecrire {
                div.actions {
                    button.principal type="submit" { "Enregistrer" }
                    @if !m.cle.is_empty() { span.gris { "proposé automatiquement (" (m.cle) ")" } }
                }
            }
        }
        @if ecrire && m.cle.is_empty() {
            (bouton_post(&format!("/mails/modeles/{}/supprimer", m.id), "Supprimer ce modèle", "petit danger", Some(&format!("Supprimer le modèle « {} » ?", m.nom))))
        }
    }
}

#[derive(Deserialize)]
pub struct ChoixDevis {
    devis: i64,
}

pub async fn vers_devis(Query(q): Query<ChoixDevis>) -> Redirect {
    Redirect::to(&format!("/devis/{}/mail", q.devis))
}

#[derive(Deserialize)]
pub struct FormModele {
    id: i64,
    #[serde(default)]
    langue: String,
    nom: String,
    objet: String,
    #[serde(default)]
    corps: String,
}

pub async fn enregistre_modele(State(etat): State<App>, c: Connecte, Form(f): Form<FormModele>) -> Response {
    let m = ModeleMail { id: f.id, cle: String::new(), langue: langue_valide(&f.langue).into(), nom: f.nom, objet: f.objet, corps: f.corps.replace("\r\n", "\n") };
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

// ================================================================== envoi groupé

#[derive(Deserialize, Default)]
pub struct Filtres {
    /// « », « fr », « de », « en »
    langue: Option<String>,
    /// « tous », « avenir » (location à venir), ou une année (location acceptée cette année-là)
    venus: Option<String>,
}

/// Clients retenus par les filtres (avec ou sans email).
fn clients_filtres<'a>(d: &'a Donnees, f: &Filtres) -> Vec<&'a Client> {
    let langue = f.langue.clone().unwrap_or_default();
    let venus = f.venus.clone().unwrap_or_else(|| "tous".into());
    let mut v: Vec<&Client> = d
        .clients
        .iter()
        .filter(|k| langue.is_empty() || k.langue() == langue)
        .filter(|k| match venus.as_str() {
            "tous" => true,
            "avenir" => d.devis.iter().any(|x| x.client_id == k.id && x.statut == "accepte" && x.dernier_jour().map(|j| j >= d.today).unwrap_or(false)),
            a => a.parse::<i32>().map(|a| d.devis.iter().any(|x| x.client_id == k.id && x.statut == "accepte" && x.exercice() == a)).unwrap_or(true),
        })
        .collect();
    v.sort_by_key(|k| crate::docx::norm(&k.nom));
    v
}

fn modele_groupe<'a>(modeles: &'a [ModeleMail], langue: &str) -> Option<&'a ModeleMail> {
    modeles.iter().find(|m| m.cle == "groupe" && m.langue == langue)
}

pub async fn groupe(State(etat): State<App>, c: Connecte, Query(f): Query<Filtres>) -> Response {
    if !c.peut_ecrire() {
        return super::erreur(&etat, &c, "mails", "Votre compte est en consultation seule : envoi impossible.");
    }
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let modeles = etat.db(None, |db| db.modeles_mail()).unwrap_or_default();
    let liste = clients_filtres(&d, &f);
    let r = Reglages::depuis(&d.params);
    let langue = f.langue.clone().unwrap_or_default();
    let venus = f.venus.clone().unwrap_or_else(|| "tous".into());
    let langues_presentes: Vec<&str> = LANGUES.iter().map(|(k, _)| *k).filter(|l| liste.iter().any(|k| k.langue() == *l && !k.email.trim().is_empty())).collect();
    let fr = modele_groupe(&modeles, "fr");
    page(
        &etat,
        &c,
        "mails",
        "Envoi groupé",
        html! {
            p { a href="/mails" { "← Mails" } }
            (titre("Envoi groupé", "Chaque client reçoit son propre mail, dans sa langue ; les adresses ne sont pas visibles des autres."))
            form.barre method="get" action="/mails/groupe" {
                select name="langue" onchange="this.form.submit()" {
                    option value="" selected[langue.is_empty()] { "Toutes les langues" }
                    @for (k, l) in LANGUES { option value=(k) selected[langue == k] { (l) } }
                }
                select name="venus" onchange="this.form.submit()" {
                    option value="tous" selected[venus == "tous"] { "Tous les clients" }
                    option value="avenir" selected[venus == "avenir"] { "Avec une location à venir" }
                    @for a in d.annees().into_iter().rev() { option value=(a) selected[venus == a.to_string()] { "Venus en " (a) } }
                }
                noscript { button type="submit" { "Filtrer" } }
            }
            form #groupe method="post" action="/mails/groupe" enctype="multipart/form-data" {
                div.carte {
                    p.gris {
                        (liste.iter().filter(|k| !k.email.trim().is_empty()).count()) " client(s) avec email · "
                        button.lien type="button" onclick="document.querySelectorAll('#groupe input[name=client]').forEach(c=>c.checked=true)" { "tout cocher" }
                        " · "
                        button.lien type="button" onclick="document.querySelectorAll('#groupe input[name=client]').forEach(c=>c.checked=false)" { "tout décocher" }
                    }
                    div.colonnes-clients {
                        @for k in &liste {
                            @let sans = k.email.trim().is_empty();
                            label.case class=[sans.then_some("gris")] title=[sans.then_some("Pas d'email dans le dossier")] {
                                input type="checkbox" name="client" value=(k.id) checked[!sans] disabled[sans];
                                span.langue { (k.langue().to_uppercase()) } " " (k.nom) @if !sans { span.gris { " — " (k.email) } }
                            }
                        }
                    }
                }
                @for (code, _) in LANGUES {
                    // pas de modèle dans cette langue : champs vides (repli sur le français à l'envoi)
                    @let m = modele_groupe(&modeles, code).or(if code == "fr" { fr } else { None });
                    @let present = langues_presentes.contains(&code);
                    details.carte open[present] {
                        summary { strong { "Message en " (match code { "de" => "allemand", "en" => "anglais", _ => "français" }) " " span.langue { (code.to_uppercase()) } } span.gris { @if present { " — utilisé par les clients cochés de cette langue" } @else { " — aucun client de cette langue dans la liste" } } }
                        label { "Objet" input name={ "objet_" (code) } value=(m.map(|m| m.objet.clone()).unwrap_or_default()); }
                        label { "Message" textarea name={ "corps_" (code) } rows="8" { (m.map(|m| m.corps.clone()).unwrap_or_default()) } }
                        @if code != "fr" { p.aide { "Laissé vide : ces clients reçoivent le message en français." } }
                    }
                }
                div.carte {
                    @let noms_res = crate::ressources::noms_disponibles(&d.ressources);
                    @if !noms_res.is_empty() {
                        p { strong { "Ressources" } " — dans la langue de chaque client" }
                        @for n in &noms_res {
                            label.case { input type="checkbox" name="ressource" value=(n); (n) " " span.gris { "(" (crate::ressources::langues(&d.ressources, n)) ")" } }
                        }
                    }
                    label { strong { "Pièces jointes" } " — fichiers de votre ordinateur, joints à chaque mail (toutes langues)"
                        input type="file" name="joint" multiple; }
                    p.aide { (mails::JOINTS_MAX / 1_048_576) " Mo au maximum en tout." }
                }
                div.actions {
                    @if r.smtp.is_some() {
                        button.principal type="submit" name="action" value="envoyer" disabled[r.adresse.is_empty()]
                            onclick="return confirm('Envoyer ce mail à tous les clients cochés ?')" { "✉ Envoyer à chacun" }
                    }
                    button type="submit" name="action" value="eml" disabled[r.adresse.is_empty()]
                        title="Un fichier par langue, destinataires en copie cachée, à envoyer depuis votre messagerie" { "Télécharger (.eml)" }
                }
                @if r.smtp.is_none() {
                    p.aide { "Pas de serveur d'envoi réglé : un fichier .eml par langue est préparé, avec les clients en copie cachée ; les repères {Contact} et {Asso} y sont remplacés par une formule générale." }
                }
            }
        },
    )
    .into_response()
}

#[derive(Deserialize, Default)]
pub struct FormGroupe {
    #[serde(default)]
    client: Vec<i64>,
    /// ressources jointes (fiche technique…), dans la langue de chaque client
    #[serde(default)]
    ressource: Vec<String>,
    #[serde(default)]
    objet_fr: String,
    #[serde(default)]
    corps_fr: String,
    #[serde(default)]
    objet_de: String,
    #[serde(default)]
    corps_de: String,
    #[serde(default)]
    objet_en: String,
    #[serde(default)]
    corps_en: String,
    #[serde(default)]
    action: String,
}

impl FormGroupe {
    /// (objet, texte) pour une langue ; repli sur le français si la version est vide.
    fn texte(&self, langue: &str) -> (String, String) {
        let (o, c) = match langue {
            "de" => (&self.objet_de, &self.corps_de),
            "en" => (&self.objet_en, &self.corps_en),
            _ => (&self.objet_fr, &self.corps_fr),
        };
        if o.trim().is_empty() && c.trim().is_empty() {
            (self.objet_fr.clone(), self.corps_fr.clone())
        } else {
            (o.clone(), c.clone())
        }
    }
}

/// Formule générale (fichier .eml commun à plusieurs clients).
fn valeurs_generales(d: &Donnees, r: &Reglages, langue: &str) -> BTreeMap<String, String> {
    let mut v = BTreeMap::new();
    let (contact, asso) = match langue {
        "de" => ("Damen und Herren", "Ihr Verein"),
        "en" => ("Sir or Madam", "your organisation"),
        _ => ("Madame, Monsieur", "votre structure"),
    };
    v.insert("Contact".into(), contact.into());
    v.insert("Asso".into(), asso.into());
    v.insert("Associationent".into(), asso.into());
    v.insert("Ville".into(), String::new());
    v.insert("Etablissement".into(), d.etablissement());
    v.insert("Signature".into(), r.signature.trim().to_string());
    v.insert("Lieu".into(), d.regles.nom_lieu.clone());
    v
}

pub async fn envoie_groupe(State(etat): State<App>, c: Connecte, form: super::FormJoints<FormGroupe>) -> Response {
    let f = form.champs;
    if !c.peut_ecrire() {
        return super::erreur(&etat, &c, "mails", "Votre compte est en consultation seule : envoi impossible.");
    }
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let r = Reglages::depuis(&d.params);
    let clients: Vec<Client> = d.clients.iter().filter(|k| f.client.contains(&k.id) && !k.email.trim().is_empty()).cloned().collect();
    let erreur = if clients.is_empty() {
        Some("Cochez au moins un client ayant une adresse email.".to_string())
    } else if f.objet_fr.trim().is_empty() {
        Some("L'objet du message en français est vide.".into())
    } else {
        r.expediteur().err()
    };
    let pieces = match erreur {
        Some(e) => Err(e),
        None => mails::pieces_ajoutees(form.fichiers, &[]),
    };
    let pieces = match pieces {
        Ok(p) => p,
        Err(e) => {
            etat.flash(&c.token, e, true);
            return Redirect::to("/mails/groupe").into_response();
        }
    };
    let noms_pieces = pieces.iter().map(|p| p.nom.clone()).collect::<Vec<_>>().join(", ");
    let par = if c.user.nom.is_empty() { c.user.login.clone() } else { c.user.nom.clone() };

    if f.action != "envoyer" {
        // fichiers .eml : un par langue, clients en copie cachée
        let de = r.expediteur().unwrap_or_else(|_| "a@b.c".parse().unwrap());
        let mut fichiers: Vec<(String, Vec<u8>)> = vec![];
        for (code, _) in LANGUES {
            let dest: Vec<&Client> = clients.iter().filter(|k| k.langue() == code).collect();
            if dest.is_empty() {
                continue;
            }
            let (objet, corps) = f.texte(code);
            let v = valeurs_generales(&d, &r, code);
            let b = Brouillon { a: vec![de.clone()], cc: vec![], objet: mails::remplace(&objet, &v), corps: mails::remplace(&corps, &v) };
            let m = match crate::ressources::pieces(&d.ressources, &f.ressource, code).and_then(|mut res| {
                let mut toutes = pieces.clone();
                toutes.append(&mut res);
                mails::construit(de.clone(), &b, &toutes, None)
            }) {
                Ok(m) => m,
                Err(e) => {
                    etat.flash(&c.token, e, true);
                    return Redirect::to("/mails/groupe").into_response();
                }
            };
            let bcc = dest.iter().map(|k| k.email.trim().to_string()).collect::<Vec<_>>().join(", ");
            let mut eml = format!("X-Unsent: 1\r\nBcc: {bcc}\r\n").into_bytes();
            eml.extend(m.formatted());
            fichiers.push((format!("Envoi groupé {}.eml", code.to_uppercase()), eml));
            let envoi = Envoi {
                id: 0,
                devis_id: None,
                quand: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
                destinataires: format!("{} client(s) en copie cachée ({})", dest.len(), nom_langue(code)),
                copie: String::new(),
                objet: b.objet.clone(),
                pieces: noms_avec_ressources(&noms_pieces, &f.ressource),
                mode: "eml".into(),
                par: par.clone(),
            };
            let _ = etat.db(Some(c.role()), |db| db.note_envoi(&envoi));
        }
        if fichiers.len() == 1 {
            let (nom, octets) = fichiers.remove(0);
            return ([(header::CONTENT_TYPE, "message/rfc822".to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{nom}\""))], octets).into_response();
        }
        // plusieurs langues : une archive zip
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            use std::io::Write;
            let mut z = zip::ZipWriter::new(&mut buf);
            let o: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
            for (nom, octets) in &fichiers {
                if z.start_file(nom.as_str(), o).is_err() || z.write_all(octets).is_err() {
                    break;
                }
            }
            let _ = z.finish();
        }
        let jour = d.today.format("%Y-%m-%d");
        return (
            [(header::CONTENT_TYPE, "application/zip".to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"Envoi groupe {jour}.zip\""))],
            buf.into_inner(),
        )
            .into_response();
    }

    // envoi direct : un mail par client, en arrière-plan
    {
        let mut g = etat.mailing.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_ref().map(|l| !l.fini).unwrap_or(false) {
            drop(g);
            etat.flash(&c.token, "Un envoi groupé est déjà en cours.", true);
            return Redirect::to("/mails").into_response();
        }
        *g = Some(Lot { par: par.clone(), total: clients.len(), fait: 0, journal: vec![], arret: false, fini: false });
    }
    let (e2, role) = (etat.clone(), c.role());
    tokio::task::spawn_blocking(move || envoie_un_par_un(&e2, role, &d, &r, &clients, &f, &par, &pieces));
    Redirect::to("/mails").into_response()
}

fn noms_avec_ressources(fichiers: &str, ressources: &[String]) -> String {
    fichiers.split(", ").filter(|s| !s.is_empty()).map(String::from).chain(ressources.iter().cloned()).collect::<Vec<_>>().join(", ")
}

#[allow(clippy::too_many_arguments)]
fn envoie_un_par_un(etat: &App, role: crate::comptes::Role, d: &Donnees, r: &Reglages, clients: &[Client], f: &FormGroupe, par: &str, pieces: &[mails::Piece]) {
    let noms_pieces = pieces.iter().map(|p| p.nom.clone()).collect::<Vec<_>>().join(", ");
    let note = |nom: &str, ok: bool, m: String| {
        if let Some(l) = etat.mailing.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            l.journal.push((String::new(), nom.into(), ok, m));
            l.fait += 1;
        }
    };
    let (Ok(de), Some(smtp)) = (r.expediteur(), r.smtp.clone()) else {
        if let Some(l) = etat.mailing.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            l.fini = true;
        }
        return;
    };
    let mut copies: Vec<&str> = vec![];
    for (i, k) in clients.iter().enumerate() {
        if etat.mailing.lock().map(|g| g.as_ref().map(|l| l.arret).unwrap_or(true)).unwrap_or(true) {
            break;
        }
        let langue = k.langue();
        let (objet, corps) = f.texte(langue);
        let v = mails::valeurs_client(d, k, r);
        let res = mails::adresses(&k.email).and_then(|a| {
            let b = Brouillon { a, cc: vec![], objet: mails::remplace(&objet, &v), corps: mails::remplace(&corps, &v) };
            // copie à soi-même : une seule fois par langue
            let bcc = (r.copie && !copies.contains(&langue)).then(|| de.clone());
            let mut toutes = pieces.to_vec();
            toutes.extend(crate::ressources::pieces(&d.ressources, &f.ressource, langue)?);
            let m = mails::construit(de.clone(), &b, &toutes, bcc.clone())?;
            mails::envoie(&smtp, &m)?;
            if bcc.is_some() {
                copies.push(langue);
            }
            Ok(b.objet)
        });
        match res {
            Ok(objet) => {
                let envoi = Envoi {
                    id: 0,
                    devis_id: None,
                    quand: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
                    destinataires: k.email.trim().to_string(),
                    copie: String::new(),
                    objet,
                    pieces: noms_avec_ressources(&noms_pieces, &f.ressource),
                    mode: "smtp".into(),
                    par: par.into(),
                };
                let _ = etat.db(Some(role), |db| db.note_envoi(&envoi));
                note(&k.nom, true, format!("envoyé à {} ({})", k.email.trim(), langue.to_uppercase()));
            }
            Err(e) => note(&k.nom, false, e),
        }
        // pas plus d'un mail par seconde : les serveurs d'envoi limitent les rafales
        if i + 1 < clients.len() {
            std::thread::sleep(std::time::Duration::from_millis(1000));
        }
    }
    if let Some(l) = etat.mailing.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        l.fini = true;
    }
}

/// Avancement de l'envoi groupé (rechargé chaque seconde tant qu'il tourne).
fn etat_groupe(etat: &App) -> Markup {
    let g = etat.mailing.lock().unwrap_or_else(|e| e.into_inner());
    let Some(l) = g.as_ref() else { return html! { div #groupe-etat {} } };
    let ok = l.journal.iter().filter(|j| j.2).count();
    let ko = l.journal.len() - ok;
    html! {
        div #groupe-etat.carte hx-get=[(!l.fini).then_some("/mails/groupe/etat")] hx-trigger=[(!l.fini).then_some("every 1s")] hx-swap="outerHTML" {
            h3 { @if l.fini { "Envoi groupé terminé" } @else { "Envoi groupé en cours…" } span.gris { " " (l.fait) " / " (l.total) " · lancé par " (l.par) } }
            progress max=(l.total.max(1)) value=(l.fait) {}
            @if l.fini {
                p class=(if ko > 0 { "orange" } else { "vert" }) { @if l.arret { "Arrêté. " } (ok) " mail(s) envoyé(s), " (ko) " en échec." }
            } @else {
                form.en-ligne method="post" action="/mails/groupe/arreter" { button.petit.danger type="submit" { "Arrêter" } }
            }
            ul.journal {
                @for (_, nom, ok, m) in l.journal.iter().rev() {
                    li class=(if *ok { "vert" } else { "orange" }) { (if *ok { "✔ " } else { "⚠ " }) strong { (nom) } " — " span.gris { (m) } }
                }
            }
        }
    }
}

pub async fn etat(State(etat): State<App>, _c: Connecte) -> Markup {
    etat_groupe(&etat)
}

pub async fn arrete(State(etat): State<App>, _c: Connecte) -> Response {
    if let Some(l) = etat.mailing.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        l.arret = true;
    }
    Redirect::to("/mails").into_response()
}

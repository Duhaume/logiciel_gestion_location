//! Réglages : tarifs & motifs, paramètres (textes, logos, modèles, sauvegarde, import, historique),
//! comptes utilisateurs.

use super::{bouton_post, fichier, lit_envoi, page, titre, App, Connecte};
use crate::comptes::{Role, BLOCAGE_MINUTES, ESSAIS_MAX, MDP_MIN};
use crate::db::{Motif, Tarif};
use crate::metier::{self, dossier_televersements, lit_nombre, Donnees};
use axum::extract::{Multipart, Path, State};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use maud::{html, Markup};
use serde::Deserialize;
use std::path::PathBuf;

const CATEGORIES: [(&str, &str); 4] = [
    ("studio", "Salle principale — prix selon le nombre de jours"),
    ("foyer", "Foyer"),
    ("reunion", "Salle de réunion"),
    ("technicien", "Technicien"),
];
const REGLES: [(&str, &str); 6] = [
    ("prix_tapis", "Tapis de danse (€)"),
    ("surtaxe_unite", "Surtaxe : prix d'une unité (€)"),
    ("remise_unite", "Remise : prix d'une unité (€)"),
    ("acompte_pct", "Acompte (% du total)"),
    ("validite_mois", "Validité du devis (mois)"),
    ("delai_paiement", "Délai de paiement des factures (jours)"),
];
const TEXTES: [(&str, &str, bool); 9] = [
    ("ville", "Ville (« Vienne, le … »)", false),
    ("expediteur", "Expéditeur (une ligne par ligne)", true),
    ("conditions", "Conditions (une par ligne)", true),
    ("tva", "Mention TVA", false),
    ("pied", "Pied de page", true),
    ("titulaire", "Titulaire du compte", false),
    ("banque", "Banque", false),
    ("iban", "IBAN", false),
    ("bic", "BIC", false),
];

fn charge(etat: &App, c: &Connecte, actif: &str) -> Result<Donnees, Response> {
    etat.db(Some(c.role()), |db| Donnees::charge(db)).map_err(|e| super::erreur(etat, c, actif, &e))
}

fn admin_seul(etat: &App, c: &Connecte, actif: &str) -> Option<Response> {
    (c.role() != Role::Admin).then(|| super::erreur(etat, c, actif, "Réservé aux administrateurs."))
}

pub(super) fn resultat(etat: &App, c: &Connecte, r: Result<String, String>, vers: &str) -> Response {
    match r {
        Ok(m) => etat.flash(&c.token, m, false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    Redirect::to(vers).into_response()
}

fn code_txt(x: f64) -> String {
    if (x - x.round()).abs() < 1e-9 { format!("{}", x.round() as i64) } else { format!("{x}").replace('.', ",") }
}

// ================================================================== tarifs & motifs

#[derive(Deserialize, Default)]
pub struct Grille {
    #[serde(default)]
    grille: String,
}

impl Grille {
    fn futurs(&self) -> bool {
        self.grille == "futurs"
    }
    fn url(&self) -> &'static str {
        if self.futurs() { "/tarifs?grille=futurs" } else { "/tarifs" }
    }
}

pub async fn tarifs(State(etat): State<App>, c: Connecte, axum::extract::Query(g): axum::extract::Query<Grille>) -> Response {
    let d = match charge(&etat, &c, "tarifs") {
        Ok(d) => d,
        Err(r) => return r,
    };
    let admin = c.role() == Role::Admin;
    let futurs = g.futurs();
    let grille = if futurs { &d.tarifs_futurs } else { &d.tarifs };
    let gq = if futurs { "?grille=futurs" } else { "" };
    let des = d.tarifs_des.map(|x| x.format("%d/%m/%Y").to_string());
    let prochain_motif = d.motifs.iter().map(|m| m.code).max().unwrap_or(100) + 1;
    page(
        &etat,
        &c,
        "tarifs",
        "Tarifs & motifs",
        html! {
            (titre("Tarifs & motifs", "Grilles de prix utilisées par le calcul des devis."))
            @if !admin { p.message.gris { "Seuls les administrateurs peuvent modifier les tarifs, les règles et les motifs." } }
            nav.onglets {
                a.actif[!futurs] href="/tarifs" { "Tarifs actuels" }
                a.actif[futurs] href="/tarifs?grille=futurs" {
                    "Nouveaux tarifs"
                    @if let Some(x) = &des { " (dès le " (x) ")" }
                }
            }
            @if futurs {
                div.carte {
                    h3 { "Nouvelle grille de tarifs" }
                    p.gris { "Utilisée pour les locations qui commencent à partir de la date ci-dessous (date du premier jour de location, ou du devis s'il n'a pas de date). Les locations avant cette date gardent les tarifs actuels. Les règles (tapis, surtaxe, acompte…) restent communes." }
                    @if admin {
                        form.barre method="post" action="/tarifs/futurs/date" {
                            label { "Appliquer aux locations à partir du " input type="date" name="des" value=(d.p("tarifs_futurs_des")) required; }
                            button.principal type="submit" { "Enregistrer la date" }
                        }
                        div.barre {
                            (bouton_post("/tarifs/futurs/copier", "Repartir des tarifs actuels", "", Some("Remplacer la nouvelle grille par une copie des tarifs actuels ?")))
                            @if !d.tarifs_futurs.is_empty() {
                                (bouton_post("/tarifs/futurs/basculer", "En faire les tarifs actuels", "", Some("Remplacer les tarifs actuels par cette nouvelle grille ? (à faire une fois la date passée et les anciens devis terminés : leurs montants seraient recalculés avec les nouveaux prix)")))
                                (bouton_post("/tarifs/futurs/vider", "Supprimer la nouvelle grille", "danger", Some("Supprimer la nouvelle grille et sa date ?")))
                            }
                        }
                    }
                    @if d.tarifs_futurs.is_empty() {
                        p.message.avertissement { "La nouvelle grille est vide : cliquez sur « Repartir des tarifs actuels » puis modifiez les prix." }
                    } @else if d.tarifs_des.is_none() {
                        p.message.avertissement { "Indiquez la date à partir de laquelle ces tarifs s'appliquent." }
                    }
                }
            } @else if let Some(x) = &des {
                @if !d.tarifs_futurs.is_empty() {
                    p.message.gris { "Ces tarifs s'appliquent aux locations jusqu'au " (x) " (exclu). Ensuite : " a href="/tarifs?grille=futurs" { "nouveaux tarifs" } "." }
                }
            }
            div.grille-cartes {
                @for (cat, libelle) in CATEGORIES {
                    div.carte {
                        h3 { (libelle) }
                        table.mini {
                            tr { th { "Code" } th { "Libellé" } th { "Prix (€)" } th {} }
                            @for t in grille.iter().filter(|t| t.categorie == cat) {
                                tr {
                                    @if admin {
                                        td { (code_txt(t.code)) }
                                        td colspan="3" {
                                            form.ligne-tarif method="post" action="/tarifs" {
                                                input type="hidden" name="grille" value=(g.grille);
                                                input type="hidden" name="categorie" value=(cat);
                                                input type="hidden" name="code" value=(code_txt(t.code));
                                                input name="libelle" value=(t.libelle);
                                                input.moyen name="prix" value=(code_txt(t.prix)) inputmode="decimal";
                                                button.petit type="submit" title="Enregistrer" { "✔" }
                                            }
                                            @if t.code != 0.0 {
                                                (bouton_post(&format!("/tarifs/{cat}/{}/supprimer{gq}", code_txt(t.code).replace(',', ".")), "✕", "petit danger", Some(&format!("Supprimer le tarif « {} » ?", t.libelle))))
                                            }
                                        }
                                    } @else {
                                        td { (code_txt(t.code)) } td { (t.libelle) } td.num { (super::euros(t.prix)) } td {}
                                    }
                                }
                            }
                        }
                    }
                }
            }
            @if admin {
                div.carte {
                    h3 { "Ajouter un tarif" @if futurs { " (nouvelle grille)" } }
                    form.barre method="post" action="/tarifs" {
                        input type="hidden" name="grille" value=(g.grille);
                        select name="categorie" { @for (cat, libelle) in CATEGORIES { option value=(cat) { (libelle.split(" — ").next().unwrap_or(libelle)) } } }
                        input.court name="code" placeholder="Code" inputmode="decimal" required;
                        input name="libelle" placeholder="Libellé" required;
                        input.moyen name="prix" placeholder="Prix €" inputmode="decimal" required;
                        button.principal type="submit" { "Ajouter" }
                    }
                    p.aide { "Le code est la valeur choisie dans le devis (nombre de jours, 0,5 pour une demi-journée, 9 pour une soirée…). Un code existant est remplacé." }
                }
            }
            div.deux-colonnes {
                div.carte {
                    h3 { "Règles de calcul" }
                    form method="post" action="/tarifs/regles" {
                        div.grille-form {
                            @for (k, l) in REGLES {
                                label for=(k) { (l) }
                                input.moyen id=(k) name=(k) value=(d.p(k)) inputmode="decimal" disabled[!admin];
                            }
                        }
                        @if admin { div.actions { button.principal type="submit" { "Enregistrer les règles" } } }
                    }
                }
                div.carte {
                    h3 { "Motifs (pour / für)" }
                    table.mini {
                        @for m in &d.motifs {
                            tr {
                                td { (m.code) }
                                td {
                                    @if admin {
                                        form.ligne-tarif method="post" action="/motifs" {
                                            input type="hidden" name="code" value=(m.code);
                                            input name="fr" value=(m.fr) aria-label="Français";
                                            input name="de" value=(m.de) aria-label="Deutsch";
                                            button.petit type="submit" title="Enregistrer" { "✔" }
                                        }
                                    } @else { (m.fr) " / " (m.de) }
                                }
                            }
                        }
                    }
                    @if admin {
                        form.barre method="post" action="/motifs" {
                            input type="hidden" name="code" value=(prochain_motif);
                            span.gris { "Nouveau motif " (prochain_motif) }
                            input name="fr" placeholder="Français" required;
                            input name="de" placeholder="Deutsch";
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
pub struct FormTarif {
    #[serde(default)]
    grille: String,
    categorie: String,
    code: String,
    libelle: String,
    prix: String,
}

pub async fn enregistre_tarif(State(etat): State<App>, c: Connecte, Form(f): Form<FormTarif>) -> Response {
    let r = match (lit_nombre(&f.code).filter(|x| (0.0..=99.0).contains(x)), lit_nombre(&f.prix).filter(|x| *x >= 0.0)) {
        (Some(code), Some(prix)) if CATEGORIES.iter().any(|(k, _)| *k == f.categorie) => {
            let t = Tarif { categorie: f.categorie.clone(), code, libelle: f.libelle.trim().into(), prix };
            let futurs = f.grille == "futurs";
            etat.db(Some(c.role()), |db| db.save_tarif_grille(&t, futurs))
                .map(|_| format!("Tarif « {} » enregistré{}.", t.libelle, if futurs { " (nouvelle grille)" } else { "" }))
        }
        _ => Err("Indiquez un code (0 à 99) et un prix.".into()),
    };
    resultat(&etat, &c, r, Grille { grille: f.grille }.url())
}

pub async fn supprime_tarif(State(etat): State<App>, c: Connecte, Path((cat, code)): Path<(String, String)>, axum::extract::Query(g): axum::extract::Query<Grille>) -> Response {
    let r = match lit_nombre(&code) {
        Some(code) if code != 0.0 => etat.db(Some(c.role()), |db| db.delete_tarif_grille(&cat, code, g.futurs())).map(|_| "Tarif supprimé.".to_string()),
        _ => Err("Ce tarif ne peut pas être supprimé.".into()),
    };
    resultat(&etat, &c, r, g.url())
}

#[derive(Deserialize)]
pub struct FormDateTarifs {
    des: String,
}

pub async fn date_tarifs_futurs(State(etat): State<App>, c: Connecte, Form(f): Form<FormDateTarifs>) -> Response {
    let r = match chrono::NaiveDate::parse_from_str(f.des.trim(), "%Y-%m-%d") {
        Ok(des) => etat.db(Some(c.role()), |db| {
            db.admin()?;
            db.set_param("tarifs_futurs_des", &des.format("%Y-%m-%d").to_string())?;
            Ok(format!("Nouveaux tarifs appliqués aux locations à partir du {}.", des.format("%d/%m/%Y")))
        }),
        Err(_) => Err("Date invalide.".into()),
    };
    resultat(&etat, &c, r, "/tarifs?grille=futurs")
}

pub async fn copie_tarifs_futurs(State(etat): State<App>, c: Connecte) -> Response {
    let r = etat.db(Some(c.role()), |db| db.copie_tarifs_vers_futurs()).map(|n| format!("Nouvelle grille créée à partir des tarifs actuels ({n} tarifs) : modifiez les prix."));
    resultat(&etat, &c, r, "/tarifs?grille=futurs")
}

pub async fn bascule_tarifs_futurs(State(etat): State<App>, c: Connecte) -> Response {
    let r = etat.db(Some(c.role()), |db| db.bascule_tarifs_futurs()).map(|n| format!("La nouvelle grille ({n} tarifs) est maintenant la grille actuelle."));
    resultat(&etat, &c, r, "/tarifs")
}

pub async fn vide_tarifs_futurs(State(etat): State<App>, c: Connecte) -> Response {
    let r = etat.db(Some(c.role()), |db| db.vide_tarifs_futurs()).map(|_| "Nouvelle grille supprimée.".to_string());
    resultat(&etat, &c, r, "/tarifs")
}

pub async fn enregistre_regles(State(etat): State<App>, c: Connecte, Form(f): Form<std::collections::HashMap<String, String>>) -> Response {
    let r = etat.db(Some(c.role()), |db| -> Result<String, String> {
        for (k, l) in REGLES {
            let v = f.get(k).map(|s| s.trim().to_string()).unwrap_or_default();
            if lit_nombre(&v).filter(|x| *x >= 0.0).is_none() {
                return Err(format!("{l} : nombre attendu."));
            }
            db.set_param(k, &v)?;
        }
        Ok("Règles de calcul enregistrées.".into())
    });
    resultat(&etat, &c, r, "/tarifs")
}

#[derive(Deserialize)]
pub struct FormMotif {
    code: i64,
    fr: String,
    #[serde(default)]
    de: String,
}

pub async fn enregistre_motif(State(etat): State<App>, c: Connecte, Form(f): Form<FormMotif>) -> Response {
    let r = if f.fr.trim().is_empty() {
        Err("Le libellé en français est obligatoire.".to_string())
    } else {
        let m = Motif { code: f.code, fr: f.fr.clone(), de: f.de.clone() };
        etat.db(Some(c.role()), |db| db.save_motif(&m)).map(|_| format!("Motif {} enregistré.", f.code))
    };
    resultat(&etat, &c, r, "/tarifs")
}

// ================================================================== paramètres

pub async fn parametres(State(etat): State<App>, c: Connecte) -> Response {
    if let Some(r) = admin_seul(&etat, &c, "parametres") {
        return r;
    }
    let d = match charge(&etat, &c, "parametres") {
        Ok(d) => d,
        Err(r) => return r,
    };
    let nom = |k: &str| {
        let v = d.p(k);
        std::path::Path::new(&v).file_name().map(|f| f.to_string_lossy().to_string()).filter(|_| !v.is_empty()).unwrap_or_else(|| "aucun".into())
    };
    let excel = PathBuf::from(d.p("source_excel"));
    page(
        &etat,
        &c,
        "parametres",
        "Paramètres",
        html! {
            (titre("Paramètres", "Établissement, textes des documents, modèles Word, sauvegarde et reprise des anciennes données."))
            div.carte {
                h3 { "Établissement" }
                form method="post" action="/parametres/textes" {
                    div.grille2 {
                        label { "Nom de l'établissement" input name="etab_nom" value=(d.p("etab_nom")); span.aide { "affiché en haut de l'application et des documents" } }
                        label { "Nom du lieu loué" input name="nom_lieu" value=(d.p("nom_lieu")); span.aide { "utilisé dans les intitulés : « Location … », « Foyer … »" } }
                    }
                    h3 { "En-tête et textes des devis / factures" }
                    @for (k, l, multi) in TEXTES {
                        label { (l) @if multi { textarea name=(k) rows="3" { (d.p(k)) } } @else { input name=(k) value=(d.p(k)); } }
                    }
                    div.actions { button.principal type="submit" { "Enregistrer les textes" } }
                }
            }
            div.carte {
                h3 { "Logos et signature" }
                @for (k, l) in [("logo", "Logo principal (en-tête, application)"), ("logo2", "Logo secondaire (pied de page des PDF)"), ("signature", "Signature (conventions et certificats, champ {Signature_Image})")] {
                    div.ligne-modele {
                        span { strong { (l) " : " } (nom(k)) }
                        form method="post" action={ "/parametres/logo/" (k) } enctype="multipart/form-data" {
                            input type="file" name="fichier" accept=".png,.jpg,.jpeg" required;
                            button.petit type="submit" { "Envoyer" }
                        }
                        @if !d.p(k).is_empty() { (bouton_post(&format!("/parametres/logo/{k}/retirer"), "Retirer", "petit danger", None)) }
                    }
                }
                form.barre #taille-signature method="post" action="/parametres/signature-hauteur" {
                    label.en-ligne { "Hauteur de la signature : "
                        input type="number" name="hauteur" min="8" max="60" step="1" value=(d.p("signature_hauteur")) style="width:5em"; " mm" }
                    button.petit type="submit" { "Enregistrer" }
                    span.aide { "8 à 60 mm (16 par défaut). La largeur suit, dans la limite de la colonne." }
                }
            }
            div.carte {
                h3 { "Modèles Word" }
                p.aide { "Champs remplis automatiquement : Devis_N, Asso, Contact, Adresse_, Code_Postal, Ville_, Prix, Acompte, Reste_à_payer, Date_J1…J7, Répétition_1…3, Lieu, Platz, Motif1, Motif_Allemand, Convention_, Convention__1mois, Today… (ou des repères {{Asso}}). Les anciens .doc sont convertis une fois avec LibreOffice." }
                @for (k, l) in [("modele_contrat", "Convention"), ("modele_facture_acompte", "Facture d'acompte"), ("modele_facture", "Facture (solde / totale)")] {
                    div.ligne-modele {
                        span { strong { (l) " : " } (nom(k)) }
                        form method="post" action={ "/modeles/" (k) } enctype="multipart/form-data" {
                            input type="hidden" name="retour" value="/parametres";
                            input type="file" name="fichier" accept=".docx,.doc" required;
                            button.petit type="submit" { "Envoyer" }
                        }
                    }
                }
                p.gris { "Documents créés rangés dans : " span.mono { (d.p("dossier_documents")) } }
            }
            (super::mails::carte_reglages(&d))
            (carte_formats(&d))
            (carte_ressources(&d))
            (super::calendrier::carte_jours(&etat.db(None, |db| db.jours_speciaux()).unwrap_or_default(), d.today))
            div.carte #sauvegardes {
                h3 { "Base de données — sauvegardes" }
                p.gris { "Fichier : " span.mono { (metier::db_path().display()) } }
                div.barre {
                    a.bouton href="/parametres/sauvegarde" { "Télécharger une sauvegarde" }
                    form method="post" action="/parametres/sauvegardes" { button type="submit" { "Sauvegarder sur le serveur" } }
                }
                p.aide { "Une copie complète de la base (clients, devis, factures, comptes, réglages), à garder en lieu sûr. Une sauvegarde est aussi faite automatiquement sur le serveur avant chaque import et chaque restauration (les " "20 plus récentes sont gardées)." }
                @let liste = crate::sauvegardes::liste();
                @if !liste.is_empty() {
                    table.liste {
                        thead { tr { th { "Sauvegarde sur le serveur" } th { "Date" } th.num { "Taille" } th {} } }
                        tbody {
                            @for s in &liste {
                                tr {
                                    td.mono { (s.nom) }
                                    td { (s.date.format("%d/%m/%Y %H:%M")) }
                                    td.num { (format!("{:.1} Mo", s.taille as f64 / 1_048_576.0)) }
                                    td.actions-ligne {
                                        a.bouton.petit href={ "/parametres/sauvegardes/fichier?nom=" (s.nom) } { "Télécharger" }
                                        form method="post" action="/parametres/sauvegardes/restaurer" onsubmit={ "return confirm('Remplacer TOUTES les données actuelles par la sauvegarde « " (s.nom) " » ? La base actuelle sera d\'abord sauvegardée.')" } {
                                            input type="hidden" name="nom" value=(s.nom);
                                            button.petit.danger type="submit" { "Restaurer" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                h4 { "Restaurer une sauvegarde téléchargée" }
                form.barre method="post" action="/parametres/restaurer" enctype="multipart/form-data" onsubmit="return confirm('Remplacer TOUTES les données actuelles par cette sauvegarde ? La base actuelle sera d\'abord sauvegardée sur le serveur.')" {
                    input type="file" name="fichier" accept=".sqlite,.db" required;
                    button.danger type="submit" { "Restaurer" }
                }
                p.aide { "Tout est remplacé : clients, devis, factures, comptes et réglages reviennent à l'état de la sauvegarde. Les documents déjà créés (PDF, Word) ne sont pas touchés." }
            }
            div.carte {
                h3 { "Reprendre les données de l'ancien classeur Excel" }
                p.gris { "Clients, motifs, devis (Suivi_Devis et feuilles 2023 à 2027), factures payées et charges. Rien n'est importé deux fois." }
                p.message.avertissement {
                    strong { "Avant d'importer : " } "téléchargez une sauvegarde pour pouvoir revenir en arrière. "
                    a.bouton.petit href="/parametres/sauvegarde" { "Télécharger une sauvegarde" }
                    br; "Une sauvegarde automatique est aussi faite sur le serveur juste avant l'import (« avant-import-… » dans "
                    a href="#sauvegardes" { "Sauvegardes" } ")."
                }
                form.barre method="post" action="/parametres/import" enctype="multipart/form-data" onsubmit="return confirm('Avez-vous téléchargé une sauvegarde ?\n\nUne sauvegarde automatique « avant-import » sera faite sur le serveur, puis les données du classeur seront ajoutées. Importer ?')" {
                    input type="file" name="fichier" accept=".xlsm,.xlsx" required;
                    button.principal type="submit" { "Importer ce classeur" }
                }
                @if excel.is_file() {
                    form.barre method="post" action="/parametres/import" enctype="multipart/form-data" onsubmit="return confirm('Avez-vous téléchargé une sauvegarde ?\n\nUne sauvegarde automatique « avant-import » sera faite sur le serveur, puis les données du classeur seront ajoutées. Importer ?')" {
                        input type="hidden" name="serveur" value="1";
                        span { "ou le classeur du serveur : " span.mono { (excel.display()) } }
                        button type="submit" { "Importer" }
                    }
                }
            }
            div.carte #cloture {
                h3 { "Clôturer l'historique" }
                p.gris { "Après l'import : tous les devis dont la location se termine au plus tard à cette date (date du devis s'il n'a pas de dates) passent en « Accepté » et sont soldés. Les factures émises deviennent payées et le reste dû devient une facture payée (-T, ou -S s'il y avait déjà un acompte). Les devis refusés ou annulés ne sont pas touchés." }
                form.barre method="post" action="/parametres/cloture" onsubmit="return confirm('Tous les devis jusqu\'à cette date seront acceptés et payés. Une sauvegarde automatique est faite avant. Continuer ?')" {
                    label.en-ligne { "Jusqu'au " input type="date" name="jusqu_au" value=(d.p("cloture_historique")) required; }
                    button.principal type="submit" { "Valider et solder" }
                }
                @if !d.p("cloture_historique").is_empty() { p.aide { "Dernière clôture : " (d.p("cloture_historique")) "." } }
            }
            div.carte {
                h3 { "Reprendre l'historique des conventions et factures" }
                p.gris { "Importez d'abord le classeur. Ensuite, chaque convention ou facture (Word ou PDF, sous-dossiers compris) du dossier ci-dessous dont le nom ou le contenu porte un numéro SMJB-… est reliée à son devis. Les modèles vierges sont ignorés." }
                form.barre method="post" action="/parametres/historique" onsubmit="return confirm('Une sauvegarde automatique sera faite sur le serveur. Parcourir ce dossier et relier les documents aux devis ?')" {
                    input name="dossier" value=(d.p("dossier_historique")) size="50";
                    button.principal type="submit" { "Reprendre l'historique" }
                }
                p.gris { (d.documents.len()) " document(s) d'historique connus." }
            }
        },
    )
    .into_response()
}

pub async fn enregistre_textes(State(etat): State<App>, c: Connecte, Form(f): Form<std::collections::HashMap<String, String>>) -> Response {
    let r = etat.db(Some(c.role()), |db| -> Result<String, String> {
        for k in ["etab_nom", "nom_lieu"].into_iter().chain(TEXTES.iter().map(|t| t.0)) {
            if let Some(v) = f.get(k) {
                db.set_param(k, &v.replace("\r\n", "\n"))?;
            }
        }
        Ok("Paramètres enregistrés.".into())
    });
    resultat(&etat, &c, r, "/parametres")
}

pub async fn envoie_logo(State(etat): State<App>, c: Connecte, Path(cle): Path<String>, m: Multipart) -> Response {
    let r = async {
        if c.role() != Role::Admin || !["logo", "logo2", "signature"].contains(&cle.as_str()) {
            return Err("Réservé aux administrateurs.".to_string());
        }
        let (_, f) = lit_envoi(m).await?;
        let (nom, octets) = f.ok_or("Choisissez une image.")?;
        let format = image::guess_format(&octets).map_err(|_| "Image illisible (PNG ou JPEG attendu).".to_string())?;
        let ext = match format {
            image::ImageFormat::Png => "png",
            image::ImageFormat::Jpeg => "jpg",
            _ => return Err("Image PNG ou JPEG attendue.".into()),
        };
        image::load_from_memory(&octets).map_err(|e| format!("Image illisible : {e}"))?;
        let dossier = dossier_televersements("logos");
        std::fs::create_dir_all(&dossier).map_err(|e| e.to_string())?;
        let cible = dossier.join(format!("{cle}.{ext}"));
        std::fs::write(&cible, &octets).map_err(|e| e.to_string())?;
        etat.db(Some(c.role()), |db| db.set_param(&cle, &cible.to_string_lossy()))?;
        Ok(format!("{} « {nom} » enregistré{}.", if cle == "signature" { "Signature" } else { "Logo" }, if cle == "signature" { "e" } else { "" }))
    }
    .await;
    resultat(&etat, &c, r, "/parametres")
}

pub async fn retire_logo(State(etat): State<App>, c: Connecte, Path(cle): Path<String>) -> Response {
    let r = if ["logo", "logo2", "signature"].contains(&cle.as_str()) {
        etat.db(Some(c.role()), |db| db.set_param(&cle, "")).map(|_| if cle == "signature" { "Signature retirée." } else { "Logo retiré." }.to_string())
    } else {
        Err("Logo inconnu.".into())
    };
    resultat(&etat, &c, r, "/parametres")
}

/// Sauvegarde complète de la base, téléchargée (copie cohérente faite par SQLite).
pub async fn sauvegarde(State(etat): State<App>, c: Connecte) -> Response {
    if let Some(r) = admin_seul(&etat, &c, "parametres") {
        return r;
    }
    let jour = chrono::Local::now().format("%Y-%m-%d");
    let tmp = std::env::temp_dir().join(format!("gestion-location-{jour}-{}.sqlite", std::process::id()));
    match etat.db(Some(c.role()), |db| db.backup_to(&tmp)) {
        Ok(()) => {
            let nom = std::env::temp_dir().join(format!("gestion-location-{jour}.sqlite"));
            let _ = std::fs::rename(&tmp, &nom);
            let rep = fichier(&nom, "application/vnd.sqlite3");
            let _ = std::fs::remove_file(&nom);
            rep
        }
        Err(e) => resultat(&etat, &c, Err(e), "/parametres"),
    }
}

/// Carte « Format des documents » : préférence par défaut pour les contrats et les factures.
fn carte_formats(d: &Donnees) -> maud::Markup {
    let contrat_md = d.p("convention_integree") == "1";
    let facture = if d.p("factures_pdf_integre") != "1" { "word" } else if d.p("facture_md_active") == "1" { "md" } else { "fixe" };
    html! {
        div.carte #formats {
            h3 { "Format des documents (par défaut)" }
            p.gris { "Format proposé d'office à la création ; il reste modifiable au cas par cas (fiche du devis, Contrats, Créer en lot)." }
            form method="post" action="/parametres/formats" {
                div.barre {
                    strong { "Contrats : " }
                    label.case { input type="radio" name="contrat" value="md" checked[contrat_md]; "Texte (Markdown) → PDF" }
                    label.case { input type="radio" name="contrat" value="word" checked[!contrat_md]; "Modèle Word" }
                    a.petit href="/contrats/modele" { "modifier le texte" }
                }
                div.barre {
                    strong { "Factures : " }
                    label.case { input type="radio" name="facture" value="md" checked[facture == "md"]; "Texte (Markdown) → PDF" }
                    label.case { input type="radio" name="facture" value="fixe" checked[facture == "fixe"]; "Mise en page fixe → PDF" }
                    label.case { input type="radio" name="facture" value="word" checked[facture == "word"]; "Modèle Word (+ PDF)" }
                    a.petit href="/factures/modele" { "modifier le texte" }
                }
                button.principal type="submit" { "Enregistrer" }
            }
        }
    }
}

#[derive(Deserialize)]
pub struct FormHauteur {
    hauteur: String,
}

pub async fn signature_hauteur(State(etat): State<App>, c: Connecte, Form(f): Form<FormHauteur>) -> Response {
    if let Some(r) = admin_seul(&etat, &c, "parametres") {
        return r;
    }
    let r = match lit_nombre(&f.hauteur).filter(|h| (8.0..=60.0).contains(h)) {
        Some(h) => etat.db(Some(c.role()), |db| {
            db.admin()?;
            db.set_param("signature_hauteur", &format!("{}", h.round() as i64))?;
            Ok(format!("Hauteur de la signature : {} mm.", h.round() as i64))
        }),
        None => Err("Hauteur entre 8 et 60 mm.".into()),
    };
    resultat(&etat, &c, r, "/parametres#taille-signature")
}

#[derive(Deserialize)]
pub struct FormFormats {
    #[serde(default)]
    contrat: String,
    #[serde(default)]
    facture: String,
}

pub async fn enregistre_formats(State(etat): State<App>, c: Connecte, Form(f): Form<FormFormats>) -> Response {
    if let Some(r) = admin_seul(&etat, &c, "parametres") {
        return r;
    }
    let r = etat.db(Some(c.role()), |db| {
        db.admin()?;
        db.set_param("convention_integree", if f.contrat == "md" { "1" } else { "0" })?;
        match f.facture.as_str() {
            "md" => {
                db.set_param("factures_pdf_integre", "1")?;
                db.set_param("facture_md_active", "1")?;
            }
            "fixe" => {
                db.set_param("factures_pdf_integre", "1")?;
                db.set_param("facture_md_active", "0")?;
            }
            // Word par défaut ; « Facture du logiciel » à la création garde le texte ou la mise en page fixe
            _ => db.set_param("factures_pdf_integre", "0")?,
        }
        Ok("Formats par défaut enregistrés.".to_string())
    });
    resultat(&etat, &c, r, "/parametres#formats")
}

/// Carte « Ressources pour les mails » : fichiers à joindre (fiche technique par langue, to-do, plan de salle…).
fn carte_ressources(d: &Donnees) -> maud::Markup {
    let rs = &d.ressources;
    let mut noms: Vec<&str> = vec![];
    for r in rs {
        if !noms.contains(&r.nom.as_str()) {
            noms.push(&r.nom);
        }
    }
    let langue = |l: &str| match l {
        "fr" => "Français",
        "de" => "Deutsch",
        "en" => "English",
        _ => "Toutes langues",
    };
    html! {
        div.carte #ressources {
            h3 { "Ressources pour les mails" }
            p.gris { "Fichiers prêts à joindre aux mails (fiche technique, to-do list, plan de salle…). Une ressource peut avoir une version par langue : la version dans la langue du client est envoyée." }
            table.liste {
                thead { tr { th { "Ressource" } th { "Langue" } th { "Fichier" } th {} } }
                tbody {
                    @for r in rs {
                        tr {
                            td { strong { (r.nom) } }
                            td { (langue(&r.langue)) }
                            td {
                                @if r.a_fichier() {
                                    a href={ "/parametres/ressources/" (r.id) } target="_blank" { (r.nom_fichier) }
                                } @else { span.gris { "pas encore de fichier" } }
                            }
                            td.actions-ligne {
                                form method="post" action="/parametres/ressources" enctype="multipart/form-data" {
                                    input type="hidden" name="nom" value=(r.nom);
                                    input type="hidden" name="langue" value=(r.langue);
                                    input type="file" name="fichier" required onchange="this.form.submit()" title="Choisir le fichier";
                                }
                                (bouton_post(&format!("/parametres/ressources/{}/supprimer", r.id), "✕", "petit", Some("Supprimer cette ressource et son fichier ?")))
                            }
                        }
                    }
                }
            }
            h4 { "Ajouter une ressource ou une langue" }
            form.barre method="post" action="/parametres/ressources" enctype="multipart/form-data" {
                input name="nom" list="noms-ressources" placeholder="Nom (ex. Règlement intérieur)" required style="min-width:16em";
                datalist #noms-ressources { @for n in &noms { option value=(n) {} } }
                select name="langue" {
                    option value="" { "Toutes langues" }
                    option value="fr" { "Français" }
                    option value="de" { "Deutsch" }
                    option value="en" { "English" }
                }
                input type="file" name="fichier" required;
                button.principal type="submit" { "Ajouter" }
            }
            p.aide { "Même nom + même langue : le fichier est remplacé. " (crate::mails::JOINTS_MAX / 1_048_576) " Mo au maximum par fichier." }
        }
    }
}

pub async fn enregistre_ressource(State(etat): State<App>, c: Connecte, m: Multipart) -> Response {
    if let Some(r) = admin_seul(&etat, &c, "parametres") {
        return r;
    }
    let r = async {
        let (champs, f) = lit_envoi(m).await?;
        let (nom_fichier, octets) = f.ok_or("Choisissez un fichier.")?;
        let nom = champs.get("nom").cloned().unwrap_or_default();
        let langue = champs.get("langue").cloned().unwrap_or_default();
        etat.db(Some(c.role()), |db| crate::ressources::enregistre(db, &nom, &langue, &nom_fichier, &octets))?;
        Ok(format!("Ressource « {} » enregistrée.", nom.trim()))
    }
    .await;
    resultat(&etat, &c, r, "/parametres#ressources")
}

pub async fn supprime_ressource(State(etat): State<App>, c: Connecte, Path(id): Path<i64>) -> Response {
    if let Some(r) = admin_seul(&etat, &c, "parametres") {
        return r;
    }
    let r = etat.db(Some(c.role()), |db| crate::ressources::supprime(db, id)).map(|_| "Ressource supprimée.".to_string());
    resultat(&etat, &c, r, "/parametres#ressources")
}

/// Ouvre le fichier d'une ressource (dans le navigateur quand c'est possible).
pub async fn voir_ressource(State(etat): State<App>, c: Connecte, Path(id): Path<i64>) -> Response {
    let rs = etat.db(Some(c.role()), |db| crate::ressources::liste(db)).unwrap_or_default();
    match rs.into_iter().find(|r| r.id == id && r.a_fichier()) {
        Some(r) => super::fichier_mode(std::path::Path::new(&r.chemin), crate::mails::type_mime(&r.nom_fichier), true),
        None => super::non_trouve(&etat, &c, "parametres"),
    }
}

#[derive(Deserialize)]
pub struct FormCloture {
    jusqu_au: String,
}

pub async fn cloture(State(etat): State<App>, c: Connecte, Form(f): Form<FormCloture>) -> Response {
    if let Some(r) = admin_seul(&etat, &c, "parametres") {
        return r;
    }
    let r = match chrono::NaiveDate::parse_from_str(f.jusqu_au.trim(), "%Y-%m-%d") {
        Ok(jusqu) => etat.db(Some(c.role()), |db| {
            let d = Donnees::charge(db)?;
            let s = crate::sauvegardes::automatique(db, "avant-cloture").map_err(|e| format!("Annulé : la sauvegarde automatique a échoué ({e})."))?;
            let b = crate::documents::cloture_historique(db, &d, jusqu)?;
            db.set_param("cloture_historique", &jusqu.format("%Y-%m-%d").to_string())?;
            Ok(format!(
                "Historique clôturé au {} : {} devis passé(s) en accepté, {} facture(s) marquée(s) payée(s), {} facture(s) payée(s) créée(s). Pour annuler : restaurer « {} ».",
                jusqu.format("%d/%m/%Y"),
                b.acceptes,
                b.payees,
                b.creees,
                s.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
            ))
        }),
        Err(_) => Err("Date invalide.".into()),
    };
    resultat(&etat, &c, r, "/parametres#cloture")
}

/// Sauvegarde « manuelle » enregistrée sur le serveur.
pub async fn sauvegarde_serveur(State(etat): State<App>, c: Connecte) -> Response {
    if let Some(r) = admin_seul(&etat, &c, "parametres") {
        return r;
    }
    let r = etat
        .db(Some(c.role()), |db| crate::sauvegardes::automatique(db, "manuelle"))
        .map(|p| format!("Sauvegarde « {} » enregistrée sur le serveur.", p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
    resultat(&etat, &c, r, "/parametres#sauvegardes")
}

#[derive(Deserialize)]
pub struct NomSauvegarde {
    nom: String,
}

pub async fn telecharge_sauvegarde(State(etat): State<App>, c: Connecte, axum::extract::Query(q): axum::extract::Query<NomSauvegarde>) -> Response {
    if let Some(r) = admin_seul(&etat, &c, "parametres") {
        return r;
    }
    match crate::sauvegardes::chemin(&q.nom) {
        Some(p) => fichier(&p, "application/vnd.sqlite3"),
        None => resultat(&etat, &c, Err("Sauvegarde introuvable.".into()), "/parametres#sauvegardes"),
    }
}

fn restaure_fichier(etat: &App, c: &Connecte, src: PathBuf) -> Result<String, String> {
    let base = metier::db_path();
    etat.db(Some(c.role()), |db| crate::sauvegardes::restaure(db, &src, &base))
        .map(|avant| format!("Sauvegarde restaurée. L'état d'avant est gardé dans « {avant} » (Sauvegardes), au cas où."))
}

pub async fn restaure_serveur(State(etat): State<App>, c: Connecte, Form(f): Form<NomSauvegarde>) -> Response {
    if let Some(r) = admin_seul(&etat, &c, "parametres") {
        return r;
    }
    let r = match crate::sauvegardes::chemin(&f.nom) {
        // copie d'abord : la restauration peut effacer d'anciennes sauvegardes (ménage)
        Some(p) => {
            let tmp = std::env::temp_dir().join(format!("restauration-{}-{}.sqlite", std::process::id(), c.user.id));
            match std::fs::copy(&p, &tmp) {
                Ok(_) => {
                    let r = restaure_fichier(&etat, &c, tmp.clone());
                    let _ = std::fs::remove_file(&tmp);
                    r
                }
                Err(e) => Err(e.to_string()),
            }
        }
        None => Err("Sauvegarde introuvable.".into()),
    };
    resultat(&etat, &c, r, "/parametres#sauvegardes")
}

pub async fn restaure_envoi(State(etat): State<App>, c: Connecte, m: Multipart) -> Response {
    if let Some(r) = admin_seul(&etat, &c, "parametres") {
        return r;
    }
    let r = async {
        let (_, f) = lit_envoi(m).await?;
        let (_, octets) = f.ok_or("Choisissez le fichier de sauvegarde (.sqlite).")?;
        let tmp = std::env::temp_dir().join(format!("restauration-{}-{}.sqlite", std::process::id(), c.user.id));
        std::fs::write(&tmp, &octets).map_err(|e| e.to_string())?;
        let r = restaure_fichier(&etat, &c, tmp.clone());
        let _ = std::fs::remove_file(&tmp);
        r
    }
    .await;
    resultat(&etat, &c, r, "/parametres#sauvegardes")
}

pub async fn importe(State(etat): State<App>, c: Connecte, m: Multipart) -> Response {
    let r = async {
        if c.role() != Role::Admin {
            return Err("Import réservé aux administrateurs.".to_string());
        }
        let (champs, f) = lit_envoi(m).await?;
        let (chemin, temporaire) = if champs.contains_key("serveur") {
            (PathBuf::from(etat.db(None, |db| metier::charge_params(db)).get("source_excel").cloned().unwrap_or_default()), false)
        } else {
            let (_, octets) = f.ok_or("Choisissez le classeur Excel.")?;
            if !crate::documents::ressemble_docx(&octets) {
                return Err("Ce fichier n'est pas un classeur Excel récent (.xlsm / .xlsx).".into());
            }
            let p = std::env::temp_dir().join(format!("import-{}.xlsm", std::process::id()));
            std::fs::write(&p, &octets).map_err(|e| e.to_string())?;
            (p, true)
        };
        let role = c.role();
        let etat2 = etat.clone();
        let p2 = chemin.clone();
        let r = tokio::task::spawn_blocking(move || {
            etat2.db(Some(role), |db| {
                let s = crate::sauvegardes::automatique(db, "avant-import").map_err(|e| format!("Import annulé : la sauvegarde automatique a échoué ({e})."))?;
                crate::import::importe(db, &p2).map(|b| (b, s))
            })
        })
            .await
            .map_err(|e| e.to_string())?;
        if temporaire {
            let _ = std::fs::remove_file(&chemin);
        }
        r.map(|(b, s)| {
            format!(
                "Import terminé : {} client(s), {} devis, {} facture(s), {} charge(s) ajoutés ({} ligne(s) illisible(s) ignorée(s)). Pour annuler : restaurer « {} » dans Sauvegardes.",
                b.clients, b.devis, b.factures, b.charges, b.ignores,
                s.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
            )
        })
    }
    .await;
    resultat(&etat, &c, r, "/parametres")
}

#[derive(Deserialize)]
pub struct FormHistorique {
    dossier: String,
}

pub async fn historique(State(etat): State<App>, c: Connecte, Form(f): Form<FormHistorique>) -> Response {
    let r = async {
        if c.role() != Role::Admin {
            return Err("Réservé aux administrateurs.".to_string());
        }
        let dossier = PathBuf::from(f.dossier.trim());
        let role = c.role();
        let etat2 = etat.clone();
        tokio::task::spawn_blocking(move || {
            etat2.db(Some(role), |db| {
                crate::sauvegardes::automatique(db, "avant-historique").map_err(|e| format!("Annulé : la sauvegarde automatique a échoué ({e})."))?;
                db.set_param("dossier_historique", &dossier.to_string_lossy())?;
                let p = metier::charge_params(db);
                let modeles: Vec<PathBuf> = ["modele_contrat", "modele_facture", "modele_facture_acompte"].iter().map(|k| PathBuf::from(p.get(*k).cloned().unwrap_or_default())).collect();
                crate::historique::reprend(db, &dossier, &modeles)
            })
        })
        .await
        .map_err(|e| e.to_string())?
        .map(|b| {
            format!(
                "Historique : {} fichier(s) parcouru(s), {} nouveau(x) — {} convention(s), {} facture(s), {} devis — {} relié(s) à un devis, {} sans numéro SMJB.",
                b.fichiers, b.nouveaux, b.conventions, b.factures, b.devis, b.relies, b.sans_numero
            )
        })
    }
    .await;
    resultat(&etat, &c, r, "/parametres")
}

// ================================================================== comptes

fn choix_role(nom: &str, actuel: Role, desactive: bool) -> Markup {
    html! {
        select name=(nom) disabled[desactive] {
            @for r in Role::TOUS { option value=(r.code()) selected[r == actuel] { (r.libelle()) } }
        }
    }
}

pub async fn comptes(State(etat): State<App>, c: Connecte) -> Response {
    if let Some(r) = admin_seul(&etat, &c, "comptes") {
        return r;
    }
    let (users, journal, minutes) = match etat.db(Some(c.role()), |db| -> Result<_, String> {
        Ok((db.utilisateurs()?, db.journal_connexions(15), metier::verrou_minutes(&metier::charge_params(db))))
    }) {
        Ok(v) => v,
        Err(e) => return super::erreur(&etat, &c, "comptes", &e),
    };
    page(
        &etat,
        &c,
        "comptes",
        "Comptes utilisateurs",
        html! {
            (titre("Comptes utilisateurs", "Qui peut se connecter, et avec quels droits. Les mots de passe sont chiffrés (Argon2)."))
            div.carte {
                h3 { "Rôles" }
                ul { @for r in Role::TOUS { li { strong { (r.libelle()) } " : " span.gris { (r.description()) } } } }
            }
            table {
                thead { tr { th { "Identifiant" } th { "Nom · rôle · actif" } th { "Dernière connexion" } th {} } }
                tbody {
                    @for u in &users {
                        @let moi = u.id == c.user.id;
                        tr {
                            td.mono { strong { (u.login) } @if moi { span.gris { " (vous)" } } }
                            td {
                                form.ligne-tarif method="post" action={ "/comptes/" (u.id) } {
                                    input name="nom" value=(u.nom) placeholder="Nom affiché";
                                    (choix_role("role", u.role, false))
                                    label.case { input type="checkbox" name="actif" value="1" checked[u.actif] disabled[moi]; "actif" }
                                    @if moi { input type="hidden" name="actif" value="1"; }
                                    button.petit type="submit" { "Enregistrer" }
                                }
                            }
                            td.gris { (u.dernier_acces.clone().unwrap_or_else(|| "jamais".into())) }
                            td { div.actions-ligne {
                                (bouton_post(&format!("/comptes/{}/mot-de-passe", u.id), "Nouveau mot de passe", "petit", Some(&format!("Donner un nouveau mot de passe provisoire à « {} » ?", u.login))))
                                @if !moi { (bouton_post(&format!("/comptes/{}/supprimer", u.id), "Supprimer", "petit danger", Some(&format!("Supprimer le compte « {} » ?", u.login)))) }
                            } }
                        }
                    }
                }
            }
            div.deux-colonnes {
                div.carte {
                    h3 { "Ajouter un compte" }
                    form method="post" action="/comptes" {
                        div.grille2 {
                            label { "Identifiant" input name="login" required autocomplete="off"; }
                            label { "Nom affiché" input name="nom"; }
                            label { "Mot de passe provisoire" input type="password" name="mdp" required autocomplete="new-password"; }
                            label { "Rôle" (choix_role("role", Role::Gestion, false)) }
                        }
                        p.aide { "Au moins " (MDP_MIN) " caractères, avec lettres et chiffres. La personne pourra le changer dans « Mon compte »." }
                        button.principal type="submit" { "Créer le compte" }
                    }
                }
                div.carte {
                    h3 { "Sécurité" }
                    form.barre method="post" action="/comptes/verrou" {
                        span { "Déconnexion après" }
                        input.court name="minutes" value=(minutes) inputmode="numeric";
                        span { "minutes sans activité (0 = jamais)" }
                        button.petit type="submit" { "Enregistrer" }
                    }
                    p.gris { "Après " (ESSAIS_MAX) " essais manqués en " (BLOCAGE_MINUTES) " minutes, un compte est bloqué " (BLOCAGE_MINUTES) " minutes." }
                    h3 { "Dernières connexions" }
                    ul.journal {
                        @for (login, quand, ok) in &journal {
                            li class=(if *ok { "vert" } else { "rouge" }) { (if *ok { "✔ " } else { "✖ " }) span.mono { (quand) } " " (login) }
                        }
                    }
                }
            }
        },
    )
    .into_response()
}

#[derive(Deserialize)]
pub struct FormCompte {
    #[serde(default)]
    nom: String,
    role: String,
    actif: Option<String>,
}

pub async fn modifie_compte(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, Form(f): Form<FormCompte>) -> Response {
    let actif = f.actif.is_some() || id == c.user.id;
    let r = etat.db(Some(c.role()), |db| db.modifie_utilisateur(id, &f.nom, Role::depuis(&f.role), actif)).map(|_| "Compte mis à jour.".to_string());
    resultat(&etat, &c, r, "/comptes")
}

#[derive(Deserialize)]
pub struct FormNouveau {
    login: String,
    #[serde(default)]
    nom: String,
    mdp: String,
    role: String,
}

pub async fn cree_compte(State(etat): State<App>, c: Connecte, Form(f): Form<FormNouveau>) -> Response {
    let r = etat
        .db(Some(c.role()), |db| db.cree_utilisateur(&f.login, &f.nom, &f.mdp, Role::depuis(&f.role)))
        .map(|_| format!("Compte « {} » créé. Communiquez-lui son mot de passe provisoire : il pourra le changer dans « Mon compte ».", f.login.trim().to_lowercase()));
    resultat(&etat, &c, r, "/comptes")
}

pub async fn nouveau_mdp(State(etat): State<App>, c: Connecte, Path(id): Path<i64>) -> Response {
    let mdp = metier::mot_de_passe_provisoire();
    let r = etat.db(Some(c.role()), |db| -> Result<String, String> {
        let login = db.utilisateurs()?.into_iter().find(|u| u.id == id).map(|u| u.login).ok_or("Ce compte n'existe plus.")?;
        db.change_mdp(id, None, &mdp)?;
        Ok(format!("Nouveau mot de passe provisoire de « {login} » : {mdp} — à lui communiquer ; il pourra le changer dans « Mon compte »."))
    });
    if r.is_ok() {
        // l'ancien mot de passe ne doit plus donner accès : sessions ouvertes de ce compte fermées
        etat.ferme_sessions_de(id, (id == c.user.id).then_some(c.token.as_str()));
    }
    resultat(&etat, &c, r, "/comptes")
}

pub async fn supprime_compte(State(etat): State<App>, c: Connecte, Path(id): Path<i64>) -> Response {
    let r = if id == c.user.id {
        Err("Vous ne pouvez pas supprimer votre propre compte.".to_string())
    } else {
        etat.db(Some(c.role()), |db| db.supprime_utilisateur(id)).map(|_| "Compte supprimé.".to_string())
    };
    resultat(&etat, &c, r, "/comptes")
}

#[derive(Deserialize)]
pub struct FormVerrou {
    minutes: String,
}

pub async fn verrou(State(etat): State<App>, c: Connecte, Form(f): Form<FormVerrou>) -> Response {
    let r = match f.minutes.trim().parse::<u64>() {
        Ok(m) if m <= 24 * 60 => etat.db(Some(c.role()), |db| db.set_param("verrou_minutes", &m.to_string())).map(|_| "Délai de déconnexion enregistré.".to_string()),
        _ => Err("Nombre de minutes attendu (0 à 1440).".into()),
    };
    resultat(&etat, &c, r, "/comptes")
}

//! Devis : liste (filtres, tri, statut), fiche avec calcul en direct, enregistrement, nouvelle version, PDF, suppression.

use super::{euros, non_trouve, page, redirige, titre, App, Connecte};
use crate::db::{Devis, Ligne};
use crate::docx;
use crate::metier::{self, lit_date, lit_nombre, statut_devis, Donnees, STATUTS_DEVIS};
use crate::pricing;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use chrono::Datelike;
use maud::{html, Markup};
use serde::Deserialize;
use std::collections::HashMap;

fn charge(etat: &App, c: &Connecte) -> Result<Donnees, Response> {
    etat.db(Some(c.role()), |db| Donnees::charge(db)).map_err(|e| super::erreur(etat, c, "devis", &e))
}

// ================================================================== liste

#[derive(Deserialize, Default)]
pub struct Filtres {
    q: Option<String>,
    statut: Option<String>,
    /// « tous », « avenir » ou une année
    vue: Option<String>,
    /// 0 date du devis, 1 date de location, 2 montant, 3 client
    tri: Option<u8>,
    /// « asc » ou « desc »
    sens: Option<String>,
}

struct Vue {
    q: String,
    statut: String,
    periode: u8,
    annee: i32,
    tri: u8,
    croissant: bool,
}

impl Vue {
    fn vue(&self) -> String {
        match self.periode {
            1 => "avenir".into(),
            2 => self.annee.to_string(),
            _ => "tous".into(),
        }
    }
    /// Lien de la liste avec ces réglages (et éventuellement un autre tri).
    fn lien(&self, tri: u8, croissant: bool) -> String {
        format!(
            "/devis?q={}&statut={}&vue={}&tri={tri}&sens={}",
            encode(&self.q),
            encode(&self.statut),
            self.vue(),
            if croissant { "asc" } else { "desc" }
        )
    }
}

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

pub async fn liste(State(etat): State<App>, c: Connecte, Query(f): Query<Filtres>) -> Response {
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    // réglages mémorisés « tri:sens:période[:année] », remplacés par ceux de l'adresse
    let mem: Vec<i64> = d.p("devis_tri").split(':').filter_map(|x| x.parse().ok()).collect();
    let mut v = Vue {
        q: f.q.clone().unwrap_or_default(),
        statut: f.statut.clone().unwrap_or_default(),
        periode: mem.get(2).map(|x| (*x).clamp(0, 2) as u8).unwrap_or(0),
        annee: mem.get(3).map(|a| *a as i32).filter(|a| (1990..=2200).contains(a)).unwrap_or(d.today.year()),
        tri: mem.first().map(|x| (*x).clamp(0, 3) as u8).unwrap_or(0),
        croissant: mem.get(1) == Some(&1),
    };
    if let Some(vue) = &f.vue {
        match vue.as_str() {
            "avenir" => v.periode = 1,
            "tous" => v.periode = 0,
            a => {
                if let Ok(a) = a.parse::<i32>() {
                    v.periode = 2;
                    v.annee = a;
                }
            }
        }
    }
    if let Some(t) = f.tri {
        v.tri = t.min(3);
    }
    if let Some(s) = &f.sens {
        v.croissant = s == "asc";
    }
    if f.vue.is_some() || f.tri.is_some() || f.sens.is_some() {
        let val = format!("{}:{}:{}:{}", v.tri, v.croissant as u8, v.periode, v.annee);
        if val != d.p("devis_tri") {
            let _ = etat.db(Some(c.role()), |db| db.set_param("devis_tri", &val));
        }
    }

    let q = docx::norm(&v.q);
    let today = d.today;
    let mut list: Vec<&Devis> = d
        .devis
        .iter()
        .filter(|x| v.statut.is_empty() || x.statut == v.statut)
        .filter(|x| match v.periode {
            1 => x.dernier_jour().unwrap_or(x.date_devis) >= today,
            2 => x.exercice() == v.annee,
            _ => true,
        })
        .filter(|x| q.is_empty() || docx::norm(&format!("{} {} {}", x.numero, d.client_nom(x.client_id), d.motif_fr(x.motif_code))).contains(&q))
        .collect();
    let noms: HashMap<i64, String> = d.clients.iter().map(|cl| (cl.id, docx::norm(&cl.nom))).collect();
    list.sort_by(|a, b| {
        let o = match v.tri {
            1 => a.premier_jour().unwrap_or(a.date_devis).cmp(&b.premier_jour().unwrap_or(b.date_devis)),
            2 => a.total.partial_cmp(&b.total).unwrap_or(std::cmp::Ordering::Equal),
            3 => noms.get(&a.client_id).cmp(&noms.get(&b.client_id)),
            _ => a.date_devis.cmp(&b.date_devis),
        }
        .then_with(|| a.numero.cmp(&b.numero));
        if v.croissant { o } else { o.reverse() }
    });
    let total: f64 = list.iter().map(|x| x.total).sum();
    let annees = d.annees();
    let entete_tri = |libelle: &str, k: u8| {
        let actif = v.tri == k;
        // même colonne : on inverse le sens ; autre colonne : décroissant (client : croissant)
        let croissant = if actif { !v.croissant } else { k == 3 };
        let fleche = if actif { if v.croissant { " ▲" } else { " ▼" } } else { "" };
        html! { th.tri class=[actif.then_some("actif")] { a href=(v.lien(k, croissant)) title="Cliquer pour trier" { (libelle) (fleche) } } }
    };

    page(
        &etat,
        &c,
        "devis",
        "Devis",
        html! {
            (titre("Devis", "Création, suivi et transformation en facture ou en contrat."))
            form.barre method="get" action="/devis" hx-get="/devis" hx-trigger="change, input from:input[name=q] delay:300ms" hx-target="#liste" hx-select="#liste" hx-swap="outerHTML" hx-push-url="true" {
                @if c.peut_ecrire() { a.bouton.principal href="/devis/nouveau" { "+ Nouveau devis" } }
                input type="search" name="q" value=(v.q) placeholder="N°, client, motif…";
                select name="statut" {
                    option value="" selected[v.statut.is_empty()] { "Tous les statuts" }
                    @for s in STATUTS_DEVIS { option value=(s) selected[v.statut == s] { (statut_devis(s).0) } }
                }
                select name="vue" title="Locations de l'année (année du 1er jour)" {
                    option value="tous" selected[v.periode == 0] { "Toutes les années" }
                    option value="avenir" selected[v.periode == 1] { "À venir (non passés)" }
                    @for a in &annees {
                        option value=(a) selected[v.periode == 2 && v.annee == *a] {
                            (a) " (" (d.devis.iter().filter(|x| x.exercice() == *a).count()) ")"
                        }
                    }
                }
                input type="hidden" name="tri" value=(v.tri);
                input type="hidden" name="sens" value=(if v.croissant { "asc" } else { "desc" });
                noscript { button type="submit" { "Filtrer" } }
            }
            @if c.peut_ecrire() {
                form.discret method="post" action="/devis/annee" {
                    button.lien type="submit" title="Pour préparer l'avenir" { "+ Créer l'année " (annees.iter().max().copied().unwrap_or(today.year()) + 1) }
                }
            }
            div #liste {
                p.gris { (list.len()) " devis · " (euros(total)) }
                table {
                    thead { tr {
                        th { "N° devis" }
                        (entete_tri("Date", 0))
                        (entete_tri("Client", 3))
                        th { "Motif" }
                        (entete_tri("1er jour", 1))
                        (entete_tri("Total", 2))
                        th { "Statut" }
                        th.num { "Encaissé" }
                    } }
                    tbody {
                        @for x in &list {
                            @let verrou = d.verrouille(x);
                            @let (st, cl) = statut_devis(&x.statut);
                            @let paye = d.paye_sum(x.id);
                            tr {
                                td { a.mono href={ "/devis/" (x.id) } { (x.numero) } }
                                td { (pricing::date_fr(x.date_devis)) }
                                td { (d.client_nom(x.client_id)) }
                                td { (d.motif_fr(x.motif_code)) }
                                td {
                                    @if let Some(j) = x.premier_jour() {
                                        (pricing::date_fr(j)) @if x.jours.len() > 1 { span.gris { " (+" (x.jours.len() - 1) ")" } }
                                    }
                                }
                                td.num { (euros(x.total)) }
                                td {
                                    @if verrou || !c.peut_ecrire() {
                                        span class={ "statut " (cl) } title=[verrou.then_some("Événement passé depuis plus d'un mois : devis verrouillé")] {
                                            @if verrou { "🔒 " } (st)
                                        }
                                    } @else {
                                        select class={ "statut " (cl) } name="statut" hx-post={ "/devis/" (x.id) "/statut" } hx-trigger="change" title="Changer le statut" {
                                            @for s in STATUTS_DEVIS { option value=(s) selected[x.statut == s] { (statut_devis(s).0) } }
                                        }
                                    }
                                }
                                td.num class=(if x.total > 0.0 && paye + 0.01 >= x.total { "vert" } else if paye > 0.0 { "orange" } else { "gris" }) { (euros(paye)) }
                            }
                        }
                    }
                }
            }
        },
    )
    .into_response()
}

pub async fn ajoute_annee(State(etat): State<App>, c: Connecte) -> Response {
    let r = etat.db(Some(c.role()), |db| Donnees::charge(db).and_then(|d| metier::ajoute_annee(db, &d)));
    match r {
        Ok(a) => {
            etat.flash(&c.token, format!("Année {a} créée : elle apparaît dans les devis."), false);
            Redirect::to(&format!("/devis?vue={a}")).into_response()
        }
        Err(e) => {
            etat.flash(&c.token, e, true);
            Redirect::to("/devis").into_response()
        }
    }
}

#[derive(Deserialize)]
pub struct FormStatut {
    statut: String,
}

/// Changement de statut depuis la liste (htmx) : la page est rechargée avec le message.
pub async fn statut(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, Form(f): Form<FormStatut>) -> Response {
    let r = etat.db(Some(c.role()), |db| -> Result<String, String> {
        let d = Donnees::charge(db)?;
        let x = d.devis_by_id(id).ok_or("Ce devis n'existe plus.")?;
        if d.verrouille(x) {
            return Err("Devis verrouillé : l'événement est passé depuis plus d'un mois.".into());
        }
        db.set_devis_statut(id, &f.statut, d.today)?;
        Ok(x.numero.clone())
    });
    match r {
        Ok(numero) => etat.flash(&c.token, format!("Devis {numero} : {}.", statut_devis(&f.statut).0.to_lowercase()), false),
        Err(e) => etat.flash(&c.token, e, true),
    }
    let mut rep = StatusCode::OK.into_response();
    rep.headers_mut().insert("hx-refresh", HeaderValue::from_static("true"));
    rep
}

// ================================================================== fiche

#[derive(Deserialize, Default)]
pub struct Nouveau {
    client: Option<i64>,
}

#[derive(Deserialize, Default)]
pub struct Options {
    telecharger: Option<String>,
    dl: Option<String>,
}

pub async fn nouveau(State(etat): State<App>, c: Connecte, Query(n): Query<Nouveau>) -> Response {
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let mut x = Devis::nouveau(d.today);
    x.client_id = n.client.filter(|id| d.client(*id).is_some()).unwrap_or(0);
    page(&etat, &c, "devis", "Nouveau devis", fiche_html(&d, &c, &mut x, None, false)).into_response()
}

pub async fn fiche(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, Query(o): Query<Options>) -> Response {
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let Some(mut x) = d.devis_by_id(id).cloned() else { return non_trouve(&etat, &c, "devis") };
    let titre_page = format!("Devis {}", x.numero);
    let dl = if o.telecharger.is_some() { Some(format!("/devis/{id}/pdf")) } else { o.dl };
    page(&etat, &c, "devis", &titre_page, html! { (super::telechargement(dl.as_deref())) (fiche_html(&d, &c, &mut x, None, false)) }).into_response()
}

fn code_txt(x: f64) -> String {
    if (x - x.round()).abs() < 1e-9 { format!("{}", x.round() as i64) } else { format!("{x}") }
}

/// Nombre affiché dans un champ (virgule décimale).
fn nombre_txt(x: f64) -> String {
    code_txt(x).replace('.', ",")
}

fn choix_tarif(d: &Donnees, x: &Devis, nom: &str, cat: &str, val: f64) -> Markup {
    let grille = d.tarifs_pour(x);
    let connu = grille.iter().any(|t| t.categorie == cat && (t.code - val).abs() < 1e-6);
    html! {
        select name=(nom) {
            @if !connu { option value=(code_txt(val)) selected { "code " (code_txt(val)) " (absent des tarifs)" } }
            @for t in grille.iter().filter(|t| t.categorie == cat) {
                option value=(code_txt(t.code)) selected[(t.code - val).abs() < 1e-6] { (t.libelle) " — " (euros(t.prix)) }
            }
        }
    }
}

/// Bouton qui modifie le formulaire (ajout / retrait d'une ligne) sans l'enregistrer.
fn bouton_op(op: &str, texte: &str, classe: &str, titre: &str) -> Markup {
    html! {
        button type="button" class=(classe) name="op" value=(op) title=(titre)
            hx-post="/devis/edition" hx-target="#devis-form" hx-select="#devis-form" hx-swap="outerHTML" { (texte) }
    }
}

fn fiche_html(d: &Donnees, c: &Connecte, x: &mut Devis, erreur: Option<&str>, telecharger: bool) -> Markup {
    if x.client_id != 0 {
        x.numero = pricing::numero_devis(x.version, x.date_devis, x.client_id);
    }
    let calc = d.calc(x);
    x.total = calc.total;
    let verrou = d.verrouille(x);
    let lecture = !c.peut_ecrire() || verrou;
    let (st, st_cl) = statut_devis(&x.statut);
    let r = &d.regles;
    let mut clients: Vec<_> = d.clients.iter().collect();
    clients.sort_by_key(|cl| docx::norm(&cl.nom));
    let docs: Vec<_> = d.documents.iter().filter(|doc| x.id != 0 && doc.devis_id == Some(x.id)).collect();
    let dates_initiales = d.reports.get(&x.id).cloned().unwrap_or_default();
    html! {
        p { a href="/devis" { "← Liste des devis" } }
        div.entete-fiche {
            h1 { @if x.id == 0 { "Nouveau devis" } @else { "Devis " span.mono { (x.numero) } } }
            span class={ "statut " (st_cl) } { (st) }
        }
        @if verrou {
            div.flash.avertissement {
                "🔒 Événement passé depuis plus d'un mois (dernier jour : " (x.dernier_jour().map(pricing::date_fr).unwrap_or_default())
                ") : ce devis ne peut plus être modifié. Le PDF, les factures et le contrat restent disponibles."
            }
        }
        @if telecharger && x.id != 0 { iframe hidden src={ "/devis/" (x.id) "/pdf" } {} }
        form #devis-form method="post" action="/devis/edition"
            hx-post="/devis/edition" hx-trigger="change" hx-target="#calcul" hx-select="#calcul" hx-swap="outerHTML" {
            @if let Some(e) = erreur { div.flash.erreur { (e) } }
            input type="hidden" name="id" value=(x.id);
            div.deux-colonnes {
                fieldset.carte disabled[lecture] {
                    div.grille-form {
                        label for="client_id" { "Client *" }
                        select #client_id name="client_id" required {
                            option value="0" selected[x.client_id == 0] { "Choisir…" }
                            @for cl in &clients { option value=(cl.id) selected[cl.id == x.client_id] { (cl.nom) " (" (cl.id) ")" } }
                        }
                        label for="date_devis" { "Date du devis" }
                        input #date_devis type="date" name="date_devis" value=(x.date_devis.format("%Y-%m-%d")) required;
                        label for="version" { "Version" }
                        input #version.court type="number" name="version" min="1" max="99" value=(x.version);
                        label for="motif" { "Motif (pour / für) *" }
                        select #motif name="motif" required {
                            option value="" selected[x.motif_code.is_none()] { "Choisir…" }
                            @for m in &d.motifs { option value=(m.code) selected[x.motif_code == Some(m.code)] { (m.code) " - " (m.fr) " / " (m.de) } }
                        }
                        label { "Salle principale" } (choix_tarif(d, x, "studio", "studio", x.studio))
                        label { "Foyer" } (choix_tarif(d, x, "foyer", "foyer", x.foyer))
                        label { "Salle de réunion" } (choix_tarif(d, x, "reunion", "reunion", x.reunion))
                        label { "Technicien" } (choix_tarif(d, x, "technicien", "technicien", x.technicien as f64))
                        @if let Some(des) = d.tarifs_des.filter(|_| !d.tarifs_futurs.is_empty()) {
                            span {}
                            span.gris.petit { @if d.nouveaux_tarifs(x) { "Nouveaux tarifs (locations à partir du " (des.format("%d/%m/%Y")) ")" } @else { "Tarifs actuels (nouveaux tarifs pour les locations à partir du " (des.format("%d/%m/%Y")) ")" } }
                        }
                        label for="surtaxe" { "Surtaxe" }
                        span { input #surtaxe.court type="number" name="surtaxe" min="0" max="50" value=(x.surtaxe); span.gris { " × " (euros(r.surtaxe_unite)) } }
                        label for="remise" { "Remise" }
                        span { input #remise.court type="number" name="remise" min="0" max="100" value=(x.remise); span.gris { " × " (euros(r.remise_unite)) } }
                        span { "Options" }
                        span.options {
                            label.case { input type="checkbox" name="tapis" value="1" checked[x.tapis]; "Tapis de danse (" (euros(r.prix_tapis)) ", installation incluse)" }
                            label.case { input type="checkbox" name="plage" value="1" checked[x.plage]; "Dates en plage (« entre le … et le … »)" }
                        }
                    }

                    h3 { "Dates de mise à disposition *" }
                    @for (i, j) in x.jours.iter().enumerate() {
                        div.ligne-date {
                            span.gris { "Jour " (i + 1) }
                            input type="date" name="jour" value=(j.format("%Y-%m-%d")) required;
                            @if !lecture { (bouton_op(&format!("suppr_jour:{i}"), "✕", "petit", "Retirer ce jour")) }
                        }
                    }
                    @if !lecture { (bouton_op("ajout_jour", "+ Ajouter un jour", "petit", "")) }

                    h3 { "Répétitions / installation" }
                    @for (i, j) in x.repetitions.iter().enumerate() {
                        div.ligne-date {
                            span.gris { "Répétition " (i + 1) }
                            input type="date" name="rep" value=(j.format("%Y-%m-%d")) required;
                            @if !lecture { (bouton_op(&format!("suppr_rep:{i}"), "✕", "petit", "Retirer cette répétition")) }
                        }
                    }
                    @if !lecture { (bouton_op("ajout_rep", "+ Ajouter une répétition", "petit", "")) }

                    h3 { "Lignes supplémentaires (chambre, piano, matériel…)" }
                    @for (i, l) in x.lignes.iter().enumerate() {
                        div.ligne-sup {
                            input name="ligne_fr" value=(l.fr) placeholder="Libellé FR";
                            input name="ligne_de" value=(l.de) placeholder="Bezeichnung DE";
                            input.court name="ligne_qte" value=(nombre_txt(l.quantite)) inputmode="decimal" title="Quantité";
                            input.moyen name="ligne_prix" value=(nombre_txt(l.prix_unitaire)) inputmode="decimal" title="Prix unitaire (€)";
                            @if !lecture { (bouton_op(&format!("suppr_ligne:{i}"), "✕", "petit", "Retirer cette ligne")) }
                        }
                    }
                    @if !lecture {
                        div.boutons {
                            (bouton_op("ajout_ligne:chambre", "+ Chambre (70 €/nuit)", "petit", ""))
                            (bouton_op("ajout_ligne:piano", "+ Piano (600 €)", "petit", ""))
                            (bouton_op("ajout_ligne:repetition", "+ Forfait répétition (120 €/h)", "petit", ""))
                            (bouton_op("ajout_ligne:libre", "+ Ligne libre", "petit", ""))
                        }
                    }

                    h3 { "Suivi" }
                    div.grille-form {
                        label for="statut" { "Statut" }
                        select #statut name="statut" {
                            @for s in STATUTS_DEVIS { option value=(s) selected[x.statut == s] { (statut_devis(s).0) } }
                        }
                        label for="date_signature" { "Date de signature" }
                        span {
                            input #date_signature type="date" name="date_signature" value=(x.date_signature.map(|s| s.format("%Y-%m-%d").to_string()).unwrap_or_default());
                            span.gris { " (si accepté ; vide = aujourd'hui)" }
                        }
                        label for="notes" { "Notes internes" }
                        textarea #notes name="notes" rows="2" { (x.notes) }
                    }
                }

                div {
                    div.carte #calcul {
                        @let conflits = crate::calendrier::conflits(d, x);
                        @if !conflits.is_empty() {
                            div.flash.erreur {
                                strong { "⚠ Double réservation" } " — déjà pris :"
                                ul { @for o in &conflits {
                                    li { (pricing::date_fr(o.jour)) " : " a href={ "/devis/" (o.devis_id) } { (o.client) } " (" (o.libelle_espaces()) ", " (crate::metier::statut_devis(&o.statut).0.to_lowercase()) ")" }
                                } }
                            }
                        }
                        h2 { (calc.titre_fr) }
                        p.gris { (calc.titre_de) }
                        @if x.client_id != 0 { p.mono.gris { (x.numero) } }
                        table.calcul {
                            @for l in &calc.lignes {
                                tr { td { (l.fr) } td.gris { (l.detail) } td.num { (euros(l.montant)) } }
                            }
                        }
                        dl.totaux {
                            dt { "Forfait location" } dd { (euros(calc.forfait)) }
                            @if calc.extras.abs() > 0.0 { dt { "Lignes supplémentaires" } dd { (euros(calc.extras)) } }
                            dt.total { "Total du devis" } dd.total { (euros(calc.total)) }
                            dt { "Acompte " (r.acompte_pct) " % (non remboursable)" } dd { (euros(calc.acompte)) }
                            dt { "Reste à payer" } dd { (euros(calc.solde)) }
                        }
                        p.gris { "Lieu : " (calc.lieu_fr) }
                        p.gris { "Dates : " (pricing::texte_dates(x).0) }
                        p.gris { "Valable jusqu'au " (pricing::date_fr(pricing::add_months(x.date_devis, r.validite_mois))) }
                    }
                    div.actions {
                        @if !lecture {
                            button.principal type="submit" name="op" value="enregistrer" { "Enregistrer" }
                            @if x.id != 0 { button type="submit" name="op" value="version" title="Copie ce devis avec la version suivante (rappel d'un devis)" { "Nouvelle version" } }
                            button type="submit" name="op" value="pdf" title="Enregistre puis télécharge le PDF" { "Enregistrer et PDF" }
                        } @else if x.id != 0 {
                            (super::bouton_voir(&format!("/devis/{}/pdf", x.id), &format!("Devis {}", x.numero), ""))
                            a.bouton href={ "/devis/" (x.id) "/pdf" } { "Télécharger le PDF" }
                        }
                        @if x.id != 0 && c.peut_ecrire() && crate::metier::page_permise(c.role(), "mails") {
                            a.bouton href={ "/devis/" (x.id) "/mail" } title="Devis, convention, factures en pièces jointes" { "✉ Envoyer par mail" }
                        }
                    }
                    @if x.id != 0 {
                        div.carte {
                            h3 { "Facturation" }
                            p.gris { "Déjà facturé : " (euros(d.facture_sum(x.id, None))) " · encaissé : " (euros(d.paye_sum(x.id))) }
                            @if c.peut_ecrire() {
                                @if crate::documents::modele_facture_word(d, "acompte") || crate::documents::modele_facture_word(d, "solde") {
                                    @let integre = d.p("factures_pdf_integre") == "1";
                                    div.barre.format-facture {
                                        span.gris { "Format : " }
                                        label.case { input type="radio" name="format" value="logiciel" form="facture" checked[integre]; "Facture du logiciel (PDF)" }
                                        label.case { input type="radio" name="format" value="word" form="facture" checked[!integre]; "Modèle Word (+ PDF)" }
                                    }
                                }
                                div.barre.format-facture {
                                    label.case title="La facture est créée payée, avec la mention PAYÉE ; un acompte émis est aussi marqué payé" {
                                        input type="checkbox" name="payee" value="1" form="facture"
                                            onchange="document.getElementById('date-paiement').hidden=!this.checked";
                                        "Déjà payée (mention « PAYÉE »)"
                                    }
                                    input #date-paiement type="date" name="date_paiement" form="facture" value=(d.today.format("%Y-%m-%d")) hidden;
                                }
                                div.boutons {
                                    @for (genre, libelle) in [("acompte", "Facture d'acompte"), ("solde", "Facture de solde"), ("totale", "Facture totale")] {
                                        @let m = crate::documents::plan_facture(d, x, genre);
                                        @let note = match &m {
                                            Err(e) => Some(e.clone()),
                                            Ok(p) if p.genre != genre => Some(if p.genre == "totale" {
                                                if p.annule.is_empty() { "Pas d'acompte payé : crée la facture totale.".to_string() } else { "Acompte non payé : il sera annulé et remplacé par la facture totale (avec « Déjà payée » : acompte marqué payé et facture de solde).".to_string() }
                                            } else { "Acompte payé : crée la facture de solde.".to_string() }),
                                            Ok(p) if !p.annule.is_empty() => Some("L'acompte non payé sera annulé et remplacé par cette facture.".to_string()),
                                            _ => None,
                                        };
                                        button.petit type="submit" form="facture" name="genre" value=(genre) disabled[m.is_err()] title=[note]
                                            onclick=[m.as_ref().ok().filter(|p| !p.annule.is_empty()).map(|_| "return document.querySelector('[name=payee][form=facture]').checked || confirm('L\\'acompte non payé sera annulé et remplacé par une facture totale. Continuer ?\\n(Si tout a déjà été payé, cochez plutôt « Déjà payée » : l\\'acompte sera marqué payé et la facture de solde créée.)')")] {
                                            (libelle) @if let Ok(p) = &m { " (" (euros(p.montant)) @if p.genre != genre { " → " (crate::metier::genre_facture(&p.genre).to_lowercase()) } ")" }
                                        }
                                    }
                                }
                            }
                            @let factures: Vec<_> = d.factures.iter().filter(|f| f.devis_id == x.id).collect();
                            @if !factures.is_empty() {
                                table.mini {
                                    @for f in &factures {
                                        @let (st, cl) = crate::metier::statut_facture(&f.statut);
                                        tr {
                                            td.mono { (f.numero) }
                                            td { (crate::metier::genre_facture(&f.genre)) }
                                            td {
                                                @if c.peut_ecrire() {
                                                    input.tit form={ "tit-" (f.id) } name="titre" value=(f.titre) placeholder="TIT …" size="9"
                                                        onchange="this.form.submit()" title="Référence interne (n° de titre), non imprimée sur la facture";
                                                } @else { span.mono { (f.titre) } }
                                            }
                                            td.num { (euros(f.montant)) }
                                            td { span class={ "statut " (cl) } { (st) } }
                                            td { div.actions-ligne {
                                                (super::bouton_voir(&format!("/factures/{}/pdf", f.id), &format!("Facture {}", f.numero), "petit"))
                                                a.bouton.petit href={ "/factures/" (f.id) "/pdf" } title="Télécharger" { "PDF" }
                                                @if c.peut_ecrire() && f.statut == "emise" {
                                                    button.petit type="submit" form={ "payee-" (f.id) } { "✔ Payée" }
                                                }
                                            } }
                                        }
                                    }
                                }
                            }
                            @if crate::metier::page_permise(c.role(), "contrats") {
                            h3 { "Contrat" }
                            @let contrats: Vec<_> = d.contrats.iter().filter(|k| k.devis_id == x.id).collect();
                            @for k in &contrats {
                                p { span class={ "statut " (crate::metier::statut_contrat(&k.statut).1) } { (crate::metier::statut_contrat(&k.statut).0) }
                                    " · " (pricing::date_fr(k.date_creation)) " · "
                                    (super::bouton_voir(&format!("/contrats/{}/pdf", k.id), &format!("Convention {}", x.numero), "petit")) " "
                                    a href={ "/contrats/" (k.id) "/pdf" } { "PDF" }
                                    @if !k.fichier.to_lowercase().ends_with(".pdf") { " · " a href={ "/contrats/" (k.id) "/word" } { "Word" } }
                                    @if k.signe.as_deref().map(|p| std::path::Path::new(p).is_file()).unwrap_or(false) {
                                        " · " a href={ "/contrats/" (k.id) "/signe" } target="_blank" title="Version signée déposée" { "✔ Version signée" }
                                    }
                                    @if c.peut_ecrire() && k.statut != "signe" {
                                        " " button.petit type="submit" form={ "signe-" (k.id) } title="La convention signée est revenue : le devis passe aussi en « Accepté »" { "✔ Signée" }
                                    }
                                    @if c.peut_ecrire() {
                                        " " label.bouton.petit title="Déposer la convention signée (PDF, scan) : rangée dans le dossier du devis avec « -S » à la fin du nom" {
                                            "↑ Déposer la signée"
                                            input type="file" name="fichier" form={ "depot-" (k.id) } accept=(super::contrats::accept_signe(&c)) hidden onchange="this.form.submit()";
                                        }
                                    }
                                }
                            }
                            @if contrats.is_empty() { p.gris { "Aucun contrat pour ce devis." } }
                            @if c.peut_ecrire() { a.bouton.petit href={ "/contrats?devis=" (x.id) } { "Préparer la convention" } }
                            }
                            @let envois: Vec<_> = d.envois.iter().filter(|e| e.devis_id == Some(x.id)).collect();
                            @if !envois.is_empty() && crate::metier::page_permise(c.role(), "mails") {
                                h3 { "Mails" }
                                ul.journal {
                                    @for e in &envois {
                                        li class=(if e.mode == "smtp" { "vert" } else { "orange" }) {
                                            span.mono { (e.quand) } " — " (e.objet) br;
                                            small.gris { "à " (e.destinataires) @if !e.pieces.is_empty() { " · " (e.pieces) } @if e.mode != "smtp" { " · préparé (.eml)" } }
                                        }
                                    }
                                }
                            }
                            @if x.id != 0 && c.peut_ecrire() {
                                div #suivi-location {
                                    h3 { "Report ou annulation" }
                                    @let initiales = dates_initiales;
                                    p.aide {
                                        "Report : changez les dates ci-dessus puis enregistrez ; l'acompte déjà payé reste acquis. Annulez la facture de solde si elle est déjà émise, puis refaites convention et facture."
                                        @if !initiales.is_empty() { br; "Dates d'origine : " strong { (initiales) } }
                                    }
                                    div.barre {
                                        a.bouton.petit href={ "/devis/" (x.id) "/certificat" } { "📄 Certificat administratif" }
                                        @if x.statut != "annule" {
                                            button.petit.danger type="submit" form="annule-location"
                                                onclick="return confirm('Annuler cette location ? Le devis passe en « Annulé », les factures de solde non payées sont annulées, l\'acompte est conservé.')" { "Annuler la location" }
                                        }
                                    }
                                }
                            }
                            @if !docs.is_empty() {
                                h3 { "Documents (historique)" }
                                ul { @for doc in &docs { li { span.gris { (doc.genre) " " } a href={ "/documents/" (doc.id) } { (std::path::Path::new(&doc.fichier).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()) } } } }
                            }
                        }
                        @if !lecture { p { a.danger href={ "/devis/" (x.id) "/supprimer" } { "Supprimer ce devis…" } } }
                    }
                }
            }
        }
        // formulaires des actions de facturation : hors du formulaire du devis (pas de formulaires imbriqués)
        @if x.id != 0 {
            form hidden id="annule-location" method="post" action={ "/devis/" (x.id) "/annuler-location" } {}
            form hidden id="facture" method="post" action={ "/devis/" (x.id) "/facture" } {}
            @for f in d.factures.iter().filter(|f| f.devis_id == x.id) {
                form hidden id={ "tit-" (f.id) } method="post" action={ "/factures/" (f.id) "/titre" } {}
            }
            @for k in d.contrats.iter().filter(|k| k.devis_id == x.id) {
                form hidden id={ "depot-" (k.id) } method="post" action={ "/contrats/" (k.id) "/signe" } enctype="multipart/form-data" {
                    input type="hidden" name="retour" value={ "/devis/" (x.id) };
                }
            }
            @for k in d.contrats.iter().filter(|k| k.devis_id == x.id && k.statut != "signe") {
                form hidden id={ "signe-" (k.id) } method="post" action={ "/contrats/" (k.id) "/statut" } {
                    input type="hidden" name="statut" value="signe";
                    input type="hidden" name="retour" value={ "/devis/" (x.id) };
                }
            }
            @for f in d.factures.iter().filter(|f| f.devis_id == x.id && f.statut == "emise") {
                form hidden id={ "payee-" (f.id) } method="post" action={ "/factures/" (f.id) "/statut" } {
                    input type="hidden" name="statut" value="payee";
                    input type="hidden" name="retour" value={ "/devis/" (x.id) };
                }
            }
        }
    }
}

// ================================================================== édition

#[derive(Deserialize, Default)]
pub struct FormDevis {
    #[serde(default)]
    id: i64,
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    date_devis: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    motif: String,
    #[serde(default)]
    studio: String,
    #[serde(default)]
    foyer: String,
    #[serde(default)]
    reunion: String,
    #[serde(default)]
    technicien: String,
    #[serde(default)]
    surtaxe: String,
    #[serde(default)]
    remise: String,
    #[serde(default)]
    tapis: Option<String>,
    #[serde(default)]
    plage: Option<String>,
    #[serde(default)]
    statut: String,
    #[serde(default)]
    date_signature: String,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    jour: Vec<String>,
    #[serde(default)]
    rep: Vec<String>,
    #[serde(default)]
    ligne_fr: Vec<String>,
    #[serde(default)]
    ligne_de: Vec<String>,
    #[serde(default)]
    ligne_qte: Vec<String>,
    #[serde(default)]
    ligne_prix: Vec<String>,
    #[serde(default)]
    op: String,
}

impl FormDevis {
    /// Devis tel que saisi (les champs illisibles gardent la valeur d'origine ou une valeur neutre).
    fn devis(&self, base: &Devis) -> Devis {
        let mut x = base.clone();
        x.client_id = self.client_id.trim().parse().unwrap_or(0);
        if let Some(dt) = lit_date(&self.date_devis) {
            x.date_devis = dt;
        }
        x.version = self.version.trim().parse::<i64>().unwrap_or(x.version).clamp(1, 99);
        x.motif_code = self.motif.trim().parse().ok();
        x.studio = lit_nombre(&self.studio).unwrap_or(0.0);
        x.foyer = lit_nombre(&self.foyer).unwrap_or(0.0);
        x.reunion = lit_nombre(&self.reunion).unwrap_or(0.0);
        x.technicien = lit_nombre(&self.technicien).unwrap_or(0.0) as i64;
        x.surtaxe = self.surtaxe.trim().parse::<i64>().unwrap_or(0).clamp(0, 50);
        x.remise = self.remise.trim().parse::<i64>().unwrap_or(0).clamp(0, 100);
        x.tapis = self.tapis.is_some();
        x.plage = self.plage.is_some();
        if STATUTS_DEVIS.contains(&self.statut.as_str()) {
            x.statut = self.statut.clone();
        }
        x.date_signature = lit_date(&self.date_signature);
        x.notes = self.notes.clone();
        x.jours = self.jour.iter().filter_map(|j| lit_date(j)).collect();
        x.repetitions = self.rep.iter().filter_map(|j| lit_date(j)).collect();
        x.lignes = (0..self.ligne_fr.len())
            .map(|i| Ligne {
                id: 0,
                fr: self.ligne_fr[i].clone(),
                de: self.ligne_de.get(i).cloned().unwrap_or_default(),
                quantite: self.ligne_qte.get(i).and_then(|q| lit_nombre(q)).unwrap_or(1.0),
                prix_unitaire: self.ligne_prix.get(i).and_then(|p| lit_nombre(p)).unwrap_or(0.0),
            })
            .collect();
        x
    }
}

/// Modifications du formulaire sans enregistrement (ajout / retrait de dates et de lignes).
fn applique_op(x: &mut Devis, op: &str, today: chrono::NaiveDate) {
    let (nom, arg) = op.split_once(':').unwrap_or((op, ""));
    let i: usize = arg.parse().unwrap_or(usize::MAX);
    match nom {
        "ajout_jour" => {
            let next = x.jours.iter().max().map(|j| *j + chrono::Duration::days(1)).unwrap_or(today);
            x.jours.push(next);
        }
        "suppr_jour" if i < x.jours.len() => {
            x.jours.remove(i);
        }
        "ajout_rep" => {
            let next = x.jours.iter().min().map(|j| *j - chrono::Duration::days(1)).unwrap_or(today);
            x.repetitions.push(next);
        }
        "suppr_rep" if i < x.repetitions.len() => {
            x.repetitions.remove(i);
        }
        "ajout_ligne" => {
            let (fr, de, prix) = match arg {
                "chambre" => ("Chambre", "Zimmer", 70.0),
                "piano" => ("Piano", "Klavier", 600.0),
                "repetition" => ("Forfait répétition (heures)", "Probenpauschale (Stunden)", 120.0),
                _ => ("", "", 0.0),
            };
            x.lignes.push(Ligne { id: 0, fr: fr.into(), de: de.into(), quantite: 1.0, prix_unitaire: prix });
        }
        "suppr_ligne" if i < x.lignes.len() => {
            x.lignes.remove(i);
        }
        _ => {}
    }
}

pub async fn edition(State(etat): State<App>, c: Connecte, headers: HeaderMap, axum_extra::extract::Form(f): axum_extra::extract::Form<FormDevis>) -> Response {
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let htmx = headers.contains_key("hx-request");
    let base = if f.id != 0 {
        match d.devis_by_id(f.id) {
            Some(x) => x.clone(),
            None => return non_trouve(&etat, &c, "devis"),
        }
    } else {
        Devis::nouveau(d.today)
    };
    let rendu = |x: &mut Devis, erreur: Option<&str>| -> Response {
        let corps = fiche_html(&d, &c, x, erreur, false);
        if htmx { corps.into_response() } else { page(&etat, &c, "devis", "Devis", corps).into_response() }
    };
    // devis verrouillé ou lecture seule : rien n'est modifié
    if d.verrouille(&base) || !c.peut_ecrire() {
        let mut x = base.clone();
        return rendu(&mut x, Some("Ce devis ne peut pas être modifié."));
    }
    let mut x = f.devis(&base);
    match f.op.as_str() {
        "enregistrer" | "version" | "pdf" => {}
        "" => return rendu(&mut x, None), // simple recalcul
        op => {
            applique_op(&mut x, op, d.today);
            return rendu(&mut x, None);
        }
    }
    if f.op == "version" {
        x.id = 0;
        x.version += 1;
        etat.db(None, |db| {
            while db.numero_exists(&pricing::numero_devis(x.version, x.date_devis, x.client_id), 0) {
                x.version += 1;
            }
        });
        x.statut = "brouillon".into();
        x.date_signature = None;
    }
    let erreur = if x.client_id == 0 || d.client(x.client_id).is_none() {
        Some("Choisissez un client avant d'enregistrer.")
    } else if x.jours.is_empty() {
        Some("Ajoutez au moins une date de mise à disposition.")
    } else if x.motif_code.is_none() {
        Some("Choisissez le motif de la location.")
    } else {
        None
    };
    if let Some(e) = erreur {
        return rendu(&mut x, Some(e));
    }
    if x.statut == "accepte" && x.date_signature.is_none() {
        x.date_signature = Some(d.today);
    }
    if x.statut != "accepte" {
        x.date_signature = None;
    }
    x.jours.sort();
    x.jours.dedup();
    x.repetitions.sort();
    x.repetitions.dedup();
    x.numero = pricing::numero_devis(x.version, x.date_devis, x.client_id);
    x.total = d.calc(&x).total;
    match etat.db(Some(c.role()), |db| db.save_devis(&x)) {
        Ok(id) => {
            etat.flash(&c.token, format!("Devis {} enregistré ({}).", x.numero, euros(x.total)), false);
            let vers = if f.op == "pdf" { format!("/devis/{id}?telecharger=1") } else { format!("/devis/{id}") };
            redirige(&headers, &vers)
        }
        Err(e) => rendu(&mut x, Some(&e)),
    }
}

// ================================================================== PDF

pub async fn pdf(State(etat): State<App>, c: Connecte, Path(id): Path<i64>, Query(v): Query<super::Vue>) -> Response {
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let Some(x) = d.devis_by_id(id) else { return non_trouve(&etat, &c, "devis") };
    let Some(client) = d.client(x.client_id) else { return non_trouve(&etat, &c, "devis") };
    let calc = d.calc(x);
    let out = crate::documents::dossier_location(&d, x).join(format!("Devis {}.pdf", x.numero));
    match crate::pdf::devis_pdf(&out, &d.entete(), x, client, d.motif(x.motif_code), &calc, &d.regles) {
        Ok(()) => super::fichier_mode(&out, "application/pdf", v.en_ligne()),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("PDF non créé : {e}")).into_response(),
    }
}

// ================================================================== suppression

pub async fn confirme_suppression(State(etat): State<App>, c: Connecte, Path(id): Path<i64>) -> Response {
    let d = match charge(&etat, &c) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let Some(x) = d.devis_by_id(id) else { return non_trouve(&etat, &c, "devis") };
    let (factures, payees, contrats, docs) = etat.db(None, |db| db.liens_devis(id));
    let verrou = d.verrouille(x);
    page(
        &etat,
        &c,
        "devis",
        "Supprimer un devis",
        html! {
            (titre(&format!("Supprimer le devis {} ?", x.numero), &format!("{} — {}", d.client_nom(x.client_id), euros(x.total))))
            div.carte.etroit {
                @if verrou {
                    p.message.rouge { "Devis verrouillé : l'événement est passé depuis plus d'un mois." }
                    a.bouton href={ "/devis/" (id) } { "Retour au devis" }
                } @else {
                    @if factures > 0 || contrats > 0 {
                        p { "Cela supprime aussi : "
                            @if factures > 0 { strong { (factures) " facture(s)" @if payees > 0 { ", dont " (payees) " payée(s)" } } }
                            @if factures > 0 && contrats > 0 { ", " }
                            @if contrats > 0 { strong { (contrats) " contrat(s)" } }
                            "." }
                    }
                    @if docs > 0 { p { (docs) " document(s) d'historique seront conservés mais détachés." } }
                    p.gris { "Les fichiers Word / PDF déjà créés ne sont pas effacés du disque." }
                    form.actions method="post" action={ "/devis/" (id) "/supprimer" } {
                        button.danger type="submit" { "Oui, supprimer" }
                        a.bouton href={ "/devis/" (id) } { "Non, revenir au devis" }
                    }
                }
            }
        },
    )
    .into_response()
}

pub async fn supprime(State(etat): State<App>, c: Connecte, Path(id): Path<i64>) -> Response {
    let r = etat.db(Some(c.role()), |db| -> Result<(), String> {
        let d = Donnees::charge(db)?;
        let x = d.devis_by_id(id).ok_or("Ce devis n'existe plus.")?;
        if d.verrouille(x) {
            return Err("Devis verrouillé : l'événement est passé depuis plus d'un mois.".into());
        }
        db.delete_devis(id, true)
    });
    match r {
        Ok(()) => {
            etat.flash(&c.token, "Devis supprimé (les fichiers Word / PDF déjà créés restent dans le dossier Documents).", false);
            Redirect::to("/devis").into_response()
        }
        Err(e) => {
            etat.flash(&c.token, e, true);
            Redirect::to(&format!("/devis/{id}")).into_response()
        }
    }
}

//! Page Calendrier (vue par mois) et flux .ics pour s'abonner depuis un agenda.

use super::reglages::resultat;
use super::{bouton_post, page, titre, App, Connecte};
use crate::calendrier as cal;
use crate::db::JourSpecial;
use crate::comptes::Role;
use crate::metier::Donnees;
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::{Datelike, Duration, NaiveDate};
use maud::html;
use serde::Deserialize;

const MOIS: [&str; 12] = ["Janvier", "Février", "Mars", "Avril", "Mai", "Juin", "Juillet", "Août", "Septembre", "Octobre", "Novembre", "Décembre"];
const JOURS: [&str; 7] = ["Lun", "Mar", "Mer", "Jeu", "Ven", "Sam", "Dim"];

#[derive(Deserialize, Default)]
pub struct Vue {
    #[serde(default)]
    mois: String,
}

fn premier_du_mois(s: &str, aujourdhui: NaiveDate) -> NaiveDate {
    NaiveDate::parse_from_str(&format!("{}-01", s.trim()), "%Y-%m-%d").unwrap_or_else(|_| aujourdhui.with_day(1).unwrap())
}

fn decale(m: NaiveDate, n: i32) -> NaiveDate {
    let t = m.year() * 12 + m.month0() as i32 + n;
    NaiveDate::from_ymd_opt(t.div_euclid(12), t.rem_euclid(12) as u32 + 1, 1).unwrap()
}

/// Adresse du flux d'abonnement (d'après l'adresse utilisée par le navigateur).
fn lien_abonnement(entetes: &HeaderMap, jeton: &str) -> String {
    let hote = entetes.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("localhost:9080");
    format!("http://{hote}/calendrier.ics?jeton={jeton}")
}

pub async fn ecran(State(etat): State<App>, c: Connecte, entetes: HeaderMap, Query(v): Query<Vue>) -> Response {
    let d = match etat.db(Some(c.role()), |db| Donnees::charge(db)) {
        Ok(d) => d,
        Err(e) => return super::erreur(&etat, &c, "calendrier", &e),
    };
    let m = premier_du_mois(&v.mois, d.today);
    let debut = m - Duration::days(m.weekday().num_days_from_monday() as i64);
    let fin_mois = decale(m, 1) - Duration::days(1);
    let fin = fin_mois + Duration::days(6 - fin_mois.weekday().num_days_from_monday() as i64);
    let occ = cal::occupations(&d, debut, fin);
    let periodes = cal::periodes(&occ);
    let speciaux = etat.db(None, |db| db.jours_speciaux()).unwrap_or_default();
    // une période est en conflit si l'un de ses jours l'est
    let conflit = |p: &cal::Periode| occ.iter().filter(|o| o.devis_id == p.occ.devis_id && o.repetition == p.occ.repetition && o.jour >= p.debut && o.jour <= p.fin).any(|o| occ.iter().any(|q| cal::se_genent(o, q)));
    let suivis: std::collections::HashMap<i64, cal::Suivi> = occ.iter().map(|o| (o.devis_id, cal::suivi(&d, o.devis_id))).collect();
    let nb_mois = occ.iter().filter(|o| o.jour.month() == m.month()).map(|o| o.devis_id).collect::<std::collections::BTreeSet<_>>().len();
    let jeton = d.p("calendrier_jeton");
    let admin = c.role() == Role::Admin;
    let semaines = ((fin - debut).num_days() + 1) / 7;
    page(
        &etat,
        &c,
        "calendrier",
        "Calendrier",
        html! {
            (titre("Calendrier", "Jours de location et de répétition d'après les devis (refusés et annulés exclus)."))
            div.barre.cal-nav {
                a.bouton href={ "/calendrier?mois=" (decale(m, -1).format("%Y-%m")) } { "←" }
                h2 { (MOIS[m.month0() as usize]) " " (m.year()) }
                a.bouton href={ "/calendrier?mois=" (decale(m, 1).format("%Y-%m")) } { "→" }
                a.bouton.petit href="/calendrier" { "Aujourd'hui" }
                span.gris { (nb_mois) " location(s) ce mois-ci · – pas encore fait · ☐ généré / à encaisser · ☑ signé / payé" }
                span.legende-jours { span.special.ferie { "Férié" } span.special.vacances { "Vacances" } span.special.fermeture { "Fermeture" } }
                span.legende {
                    span.occ.option { "Option (brouillon / envoyé)" } span.occ.ferme { "Accepté" } span.occ.ferme.complet title="Avant la location : contrat signé et acompte payé. Après : facture payée aussi." { "En règle" } span.occ.conflit.ferme { "Double réservation" }
                }
            }
            div.calendrier {
                div.entetes { @for j in JOURS { div { (j) } } }
                @for s in 0..semaines {
                    @let ws = debut + Duration::days(s * 7);
                    @let (segs, voies) = segments(&periodes, ws);
                    div.semaine style={ "grid-template-rows: 24px repeat(" (voies) ", auto) minmax(14px, 1fr)" } {
                        @for k in 0..7 {
                            @let j = ws + Duration::days(k);
                            @let sp: Vec<&JourSpecial> = speciaux.iter().filter(|x| x.contient(j)).collect();
                            div class={ "jour " @if j.month() != m.month() { "hors " } @if j == d.today { "auj " } @if k >= 5 { "we " } @for x in &sp { (x.genre) " " } }
                                style={ "grid-column:" (k + 1) ";grid-row:1 / span " (voies + 2) }
                                title=[(!sp.is_empty()).then(|| sp.iter().map(|x| format!("{} : {}", x.nom_genre(), x.libelle)).collect::<Vec<_>>().join("\n"))] {
                                div.num {
                                    // libellé au premier jour de la période et chaque lundi
                                    @for x in &sp { @if x.debut == j || k == 0 { span class={ "special " (x.genre) } { (x.libelle) } } }
                                    span { (j.day()) }
                                }
                            }
                        }
                        @for sg in &segs {
                            @let o = &sg.periode.occ;
                            @let su = suivis.get(&o.devis_id).copied().unwrap_or_default();
                            @let cf = conflit(&sg.periode);
                            a class={ "occ " @if !o.ferme() { "option" } @else if su.en_regle(o.fin, d.today) { "ferme complet" } @else { "ferme" } @if cf { " conflit" } @if sg.avant { " suite-avant" } @if sg.apres { " suite-apres" } @if sg.debut.month() != m.month() && sg.fin.month() != m.month() { " hors" } }
                                style={ "grid-column:" (sg.col + 1) " / span " (sg.span) ";grid-row:" (sg.voie + 2) }
                                href={ "/devis/" (o.devis_id) }
                                title={ (o.numero) " — " (crate::metier::statut_devis(&o.statut).0)
                                    @if sg.periode.debut != sg.periode.fin { " — du " (sg.periode.debut.format("%d/%m")) " au " (sg.periode.fin.format("%d/%m")) }
                                    @if cf { " — double réservation !" } } {
                                @if cf { "⚠ " }
                                strong { (o.client) }
                                " "
                                small { (o.libelle_espaces())
                                    @if sg.periode.debut != sg.periode.fin { " · " (sg.periode.debut.format("%d/%m")) " → " (sg.periode.fin.format("%d/%m")) } }
                                span.suivi {
                                    (case("Contrat", su.contrat, "signé", "généré"))
                                    // pas d'acompte quand la location est facturée d'un coup
                                    @if su.acompte.is_some() || su.facture.is_none() {
                                        (case("Acompte", su.acompte, "payé", "à encaisser"))
                                    }
                                    (case("Facture", su.facture, "payée", "à encaisser"))
                                }
                            }
                        }
                    }
                }
            }
            @if admin {
                p.aide { "Jours fériés, vacances scolaires et fermetures : " a href="/parametres#jours-speciaux" { "à régler dans Paramètres" } "." }
            }
            div.carte {
                h3 { "S'abonner depuis un agenda (Outlook, Apple, Thunderbird, téléphone…)" }
                @if jeton.is_empty() {
                    p.gris { "Un lien secret permet à votre agenda d'afficher les locations et de se mettre à jour tout seul (lecture seule)." }
                    @if admin { (bouton_post("/calendrier/lien", "Créer le lien d'abonnement", "principal", None)) }
                    @else { p.gris { "Demandez à un administrateur de créer le lien." } }
                } @else {
                    @let lien = lien_abonnement(&entetes, &jeton);
                    div.barre {
                        input #lien-ics readonly value=(lien) style="flex:1;min-width:24em" onclick="this.select()";
                        button type="button" onclick="navigator.clipboard&&navigator.clipboard.writeText(document.getElementById('lien-ics').value);this.textContent='Copié ✓'" { "Copier" }
                    }
                    p.aide {
                        "Dans l'agenda : « Ajouter un calendrier » → « À partir d'Internet / S'abonner », puis coller ce lien. "
                        "Les locations à la journée sont des événements « journée entière », les soirées (code 9) commencent à 16 h ; les options apparaissent « (option) » et provisoires. "
                        "L'agenda doit pouvoir joindre ce serveur (réseau interne) : un agenda en ligne comme Google Agenda ne le peut pas."
                    }
                    @if admin {
                        (bouton_post("/calendrier/lien", "Changer le lien (l'ancien ne marchera plus)", "petit danger", Some("Créer un nouveau lien ? Les agendas abonnés avec l'ancien lien ne seront plus mis à jour.")))
                    }
                }
            }
        },
    )
    .into_response()
}

/// Morceau d'une période dans une semaine : colonnes (0 = lundi), voie (ligne) et suites.
struct Segment<'a> {
    periode: &'a cal::Periode,
    debut: NaiveDate,
    fin: NaiveDate,
    col: i64,
    span: i64,
    voie: usize,
    avant: bool,
    apres: bool,
}

/// Coupe les périodes à la semaine qui commence le lundi `ws` et les range sur des voies sans chevauchement.
fn segments(periodes: &[cal::Periode], ws: NaiveDate) -> (Vec<Segment<'_>>, usize) {
    let we = ws + Duration::days(6);
    let mut segs: Vec<Segment> = periodes
        .iter()
        .filter(|p| p.debut <= we && p.fin >= ws)
        .map(|p| {
            let debut = p.debut.max(ws);
            let fin = p.fin.min(we);
            Segment { periode: p, debut, fin, col: (debut - ws).num_days(), span: (fin - debut).num_days() + 1, voie: 0, avant: p.debut < ws, apres: p.fin > we }
        })
        .collect();
    segs.sort_by(|a, b| a.col.cmp(&b.col).then(b.span.cmp(&a.span)));
    // fin occupée (colonne) de chaque voie
    let mut voies: Vec<i64> = vec![];
    for sg in segs.iter_mut() {
        match voies.iter().position(|&f| f < sg.col) {
            Some(i) => {
                sg.voie = i;
                voies[i] = sg.col + sg.span - 1;
            }
            None => {
                sg.voie = voies.len();
                voies.push(sg.col + sg.span - 1);
            }
        }
    }
    (segs, voies.len())
}


/// Carte de saisie des jours fériés, vacances scolaires et fermetures (affichée dans Paramètres).
pub fn carte_jours(speciaux: &[JourSpecial], aujourdhui: NaiveDate) -> maud::Markup {
    let ecrire = true;
    let d_today = aujourdhui;
    html! {
            div.carte #jours-speciaux {
            h3 { "Jours fériés, vacances scolaires et fermetures" }
            @if ecrire {
                form.barre method="post" action="/calendrier/jours" {
                    select name="genre" {
                        option value="ferie" { "Jour férié" }
                        option value="vacances" { "Vacances scolaires" }
                        option value="fermeture" { "Fermeture" }
                    }
                    input name="libelle" placeholder="Nom (ex. Noël, Semesterferien)" required style="min-width:16em";
                    label.en-ligne { "du " input type="date" name="debut" required; }
                    label.en-ligne { "au " input type="date" name="fin"; }
                    
                    button.principal type="submit" { "Ajouter" }
                }
                p.aide { "Laisser « au » vide pour un seul jour." }
            }
            @let a_venir: Vec<&JourSpecial> = speciaux.iter().filter(|x| x.fin >= d_today - Duration::days(31)).collect();
            @if a_venir.is_empty() {
                p.gris { "Aucun jour enregistré." }
            } @else {
                table.liste {
                    tbody {
                        @for x in &a_venir {
                            tr {
                                td { span class={ "special " (x.genre) } { (x.nom_genre()) } }
                                td { (x.libelle) }
                                td { @if x.debut == x.fin { (x.debut.format("%d/%m/%Y")) } @else { "du " (x.debut.format("%d/%m/%Y")) " au " (x.fin.format("%d/%m/%Y")) } }
                                td {
                                    a.petit href={ "/calendrier?mois=" (x.debut.format("%Y-%m")) } { "voir" }
                                    @if ecrire { " " (bouton_post(&format!("/calendrier/jours/{}/supprimer", x.id), "✕", "petit", Some("Supprimer ce jour ?"))) }
                                }
                            }
                        }
                    }
                }
                @let anciens = speciaux.len() - a_venir.len();
                @if anciens > 0 { p.aide { (anciens) " jour(s) plus ancien(s) non affiché(s) dans cette liste (toujours visibles dans le calendrier)." } }
            }
        }
    }
}

/// Case d'avancement : « – » pas encore fait, ☐ fait, ☑ finalisé.
fn case(nom: &str, etat: Option<bool>, fini: &str, encours: &str) -> maud::Markup {
    html! {
        @match etat {
            Some(ok) => span class={ "case " @if ok { "ok" } } title={ (nom) " : " @if ok { (fini) } @else { (encours) } } { @if ok { "☑ " } @else { "☐ " } (nom) },
            None => span.case.absent title={ (nom) " : pas encore fait" } { "– " (nom) },
        }
    }
}

#[derive(Deserialize)]
pub struct FormJour {
    genre: String,
    libelle: String,
    debut: String,
    #[serde(default)]
    fin: String,
    #[serde(default)]
    mois: String,
}

fn retour_mois(_mois: &str) -> String {
    "/parametres#jours-speciaux".into()
}

pub async fn ajoute_jour(State(etat): State<App>, c: Connecte, axum::Form(f): axum::Form<FormJour>) -> Response {
    let date = |s: &str| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok();
    let r = match date(&f.debut) {
        Some(debut) => {
            let fin = date(&f.fin).unwrap_or(debut);
            let j = JourSpecial { id: 0, genre: f.genre.clone(), libelle: f.libelle.trim().to_string(), debut, fin };
            etat.db(Some(c.role()), |db| db.ajoute_jour_special(&j)).map(|_| format!("« {} » ajouté au calendrier.", j.libelle))
        }
        None => Err("Date de début invalide.".into()),
    };
    resultat(&etat, &c, r, &retour_mois(&f.mois))
}

#[derive(Deserialize, Default)]
pub struct Mois {
    #[serde(default)]
    mois: String,
}

pub async fn supprime_jour(State(etat): State<App>, c: Connecte, axum::extract::Path(id): axum::extract::Path<i64>, Query(q): Query<Mois>) -> Response {
    let r = etat.db(Some(c.role()), |db| db.supprime_jour_special(id)).map(|_| "Jour supprimé du calendrier.".to_string());
    resultat(&etat, &c, r, &retour_mois(&q.mois))
}

/// Crée (ou remplace) le jeton secret du flux .ics.
pub async fn nouveau_lien(State(etat): State<App>, c: Connecte) -> Response {
    use argon2::password_hash::rand_core::{OsRng, RngCore};
    let mut b = [0u8; 20];
    OsRng.fill_bytes(&mut b);
    let jeton: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let r = etat.db(Some(c.role()), |db| {
        db.admin()?;
        db.set_param("calendrier_jeton", &jeton)?;
        Ok("Lien d'abonnement créé.".to_string())
    });
    resultat(&etat, &c, r, "/calendrier")
}

#[derive(Deserialize)]
pub struct Jeton {
    #[serde(default)]
    jeton: String,
}

/// Flux iCalendar : accessible sans connexion, avec le jeton secret.
pub async fn ics(State(etat): State<App>, entetes: HeaderMap, Query(q): Query<Jeton>) -> Response {
    let attendu = etat.db(None, |db| db.param("calendrier_jeton")).unwrap_or_default();
    let egal = attendu.len() == q.jeton.len() && attendu.bytes().zip(q.jeton.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0;
    if attendu.is_empty() || !egal {
        return (StatusCode::NOT_FOUND, "Lien inconnu").into_response();
    }
    let d = match etat.db(Some(Role::Lecture), |db| Donnees::charge(db)) {
        Ok(d) => d,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    };
    let hote = entetes.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("").to_string();
    let nom = format!("Locations — {}", d.etablissement());
    let corps = cal::ics(&d, &nom, |id| if hote.is_empty() { String::new() } else { format!("http://{hote}/devis/{id}") });
    ([(header::CONTENT_TYPE, "text/calendar; charset=utf-8"), (header::CONTENT_DISPOSITION, "inline; filename=\"locations.ics\""), (header::CACHE_CONTROL, "no-store")], corps).into_response()
}

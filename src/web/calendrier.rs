//! Page Calendrier (vue par mois) et flux .ics pour s'abonner depuis un agenda.

use super::reglages::resultat;
use super::{bouton_post, page, titre, App, Connecte};
use crate::calendrier as cal;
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
                span.gris { (nb_mois) " location(s) ce mois-ci · ☐ généré / à encaisser · ☑ signé / payé" }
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
                            div class={ "jour " @if j.month() != m.month() { "hors " } @if j == d.today { "auj " } @if k >= 5 { "we" } }
                                style={ "grid-column:" (k + 1) ";grid-row:1 / span " (voies + 2) } {
                                div.num { (j.day()) }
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
                                @if su != cal::Suivi::default() {
                                    span.suivi {
                                        (case("Contrat", su.contrat, "signé", "généré"))
                                        (case("Acompte", su.acompte, "payé", "à encaisser"))
                                        (case("Facture", su.facture, "payée", "à encaisser"))
                                    }
                                }
                            }
                        }
                    }
                }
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

/// Case d'avancement : rien si pas encore fait, ☐ si fait, ☑ si finalisé.
fn case(nom: &str, etat: Option<bool>, fini: &str, encours: &str) -> maud::Markup {
    html! {
        @if let Some(ok) = etat {
            span class={ "case " @if ok { "ok" } } title={ (nom) " : " @if ok { (fini) } @else { (encours) } } { @if ok { "☑ " } @else { "☐ " } (nom) }
        }
    }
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

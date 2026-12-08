//! Page Calendrier (vue par mois) et flux .ics pour s'abonner depuis un agenda.

use super::reglages::resultat;
use super::{bouton_post, page, titre, App, Connecte};
use crate::calendrier::{self as cal, Occupation};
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
    let jour = |j: NaiveDate| -> Vec<&Occupation> { occ.iter().filter(|o| o.jour == j).collect() };
    let conflit = |o: &Occupation| occ.iter().any(|p| cal::se_genent(o, p));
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
            table.calendrier {
                thead { tr { @for j in JOURS { th { (j) } } } }
                tbody {
                    @for s in 0..semaines {
                        tr {
                            @for k in 0..7 {
                                @let j = debut + Duration::days(s * 7 + k);
                                @let hors = j.month() != m.month();
                                td class={ @if hors { "hors " } @if j == d.today { "auj " } @if k >= 5 { "we" } } {
                                    div.num { (j.day()) }
                                    @for o in jour(j) {
                                        @let su = suivis.get(&o.devis_id).copied().unwrap_or_default();
                                        a class={ "occ " @if !o.ferme() { "option" } @else if su.en_regle(o.fin, d.today) { "ferme complet" } @else { "ferme" } @if conflit(o) { " conflit" } }
                                            href={ "/devis/" (o.devis_id) }
                                            title={ (o.numero) " — " (crate::metier::statut_devis(&o.statut).0) @if conflit(o) { " — double réservation !" } } {
                                            @if conflit(o) { "⚠ " }
                                            strong { (o.client) }
                                            br;
                                            small { (o.libelle_espaces()) }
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

//! Données de démonstration (GESTION_LOCATION_DEMO=1) : base en mémoire, compte « demo » / « Demo#2026 ».

use crate::comptes::Role;
use crate::db::{Charge, Client, Db, Devis, Facture, Ligne, Prevision};
use crate::metier::Donnees;
use crate::pricing;
use chrono::{Datelike, Local};

pub const LOGIN: &str = "demo";
pub const MDP: &str = "Demo#2026";

pub fn remplit(db: &mut Db) {
    db.role = None;
    let t = Local::now().date_naive();
    let _ = db.cree_utilisateur(LOGIN, "Démonstration", MDP, Role::Admin);
    let clients = [
        ("Compagnie du Petit Pont", "Claire Martin", "contact@petitpont.example", "Hauptstrasse 12", "1090", "Wien", "AT"),
        ("Ensemble Vocal Aurore", "Lukas Berger", "chor@aurore.example", "Ringweg 4", "1010", "Wien", "AT"),
        ("Association Danse Libre", "Nora Petit", "info@danselibre.example", "Gartengasse 8", "1050", "Wien", "AT"),
        ("Festival Exemple", "Paul Durand", "paul@festival.example", "Rue des Arts 3", "75011", "Paris", "FR"),
        ("Ciné-club du Quartier", "Anna Weiss", "cine@club.example", "", "1090", "Wien", "AT"),
    ];
    for (i, c) in clients.iter().enumerate() {
        let _ = db.save_client(&Client {
            id: 10 + i as i64,
            nom: c.0.into(),
            contact: c.1.into(),
            email: c.2.into(),
            adresse: c.3.into(),
            code_postal: c.4.into(),
            ville: c.5.into(),
            pays: c.6.into(),
            ..Default::default()
        });
    }
    let mk = |client: i64, decal: i64, motif: i64, studio: f64, foyer: f64, statut: &str, n_jours: i64| {
        let mut d = Devis::nouveau(t - chrono::Duration::days(40 - decal));
        d.client_id = client;
        d.motif_code = Some(motif);
        d.studio = studio;
        d.foyer = foyer;
        d.statut = statut.into();
        d.jours = (0..n_jours).map(|k| t + chrono::Duration::days(decal + k)).collect();
        d
    };
    let mut list = vec![
        mk(10, 12, 101, 3.0, 0.0, "accepte", 3),
        mk(11, 25, 104, 9.0, 0.0, "accepte", 1),
        mk(12, 33, 102, 2.0, 0.0, "envoye", 2),
        mk(13, 48, 106, 0.0, 1.0, "brouillon", 1),
        mk(14, -20, 107, 1.0, 0.0, "accepte", 1),
        mk(11, -60, 105, 9.0, 0.0, "accepte", 1),
    ];
    list[0].tapis = true;
    list[0].repetitions = vec![t + chrono::Duration::days(11)];
    list[1].lignes.push(Ligne { id: 0, fr: "Chambre".into(), de: "Zimmer".into(), quantite: 2.0, prix_unitaire: 70.0 });
    list[2].reunion = 1.0;
    let Ok(donnees) = Donnees::charge(db) else { return };
    for d in list.iter_mut() {
        d.total = donnees.calc(d).total;
        d.numero = pricing::numero_devis(d.version, d.date_devis, d.client_id);
        if d.statut == "accepte" {
            d.date_signature = Some(d.date_devis + chrono::Duration::days(5));
        }
        let _ = db.save_devis(d);
    }
    let Ok(donnees) = Donnees::charge(db) else { return };
    for d in donnees.devis.iter().filter(|d| d.statut == "accepte") {
        let c = donnees.calc(d);
        let num = db.numero_facture_devis(&d.numero, "acompte");
        let paid = d.client_id == 14 || d.client_id == 10;
        let _ = db.insert_facture(&Facture {
            id: 0,
            numero: num,
            devis_id: d.id,
            genre: "acompte".into(),
            date_facture: d.date_signature.unwrap_or(t),
            echeance: d.date_signature.unwrap_or(t) + chrono::Duration::days(30),
            montant: c.acompte,
            statut: if paid { "payee".into() } else { "emise".into() },
            date_paiement: if paid { Some(t) } else { None },
            notes: String::new(),
            docx: None,
            pdf: None,
            titre: String::new(),
        });
    }
    for (k, (i, m, l)) in [("Produits ménagers", 85.5, "Ménage"), ("Ampoules scène", 120.0, "Matériel"), ("Entretien rideaux", 340.0, "Entretien")].iter().enumerate() {
        let _ = db.insert_charge(&Charge { id: 0, jour: t - chrono::Duration::days(10 * k as i64), intitule: i.to_string(), montant: *m, label: l.to_string() });
    }
    let _ = db.insert_prevision(&Prevision { id: 0, annee: t.year() as i64, libelle: "Saison théâtre".into(), montant: 12000.0 });
}

//! Gestion des locations — application web (devis, factures, contrats).
//! Le serveur écoute sur GESTION_LOCATION_ADRESSE (par défaut 0.0.0.0:9080).

// Version web en cours : une partie du code métier (lots, charges, import…) attend ses écrans.
#![allow(dead_code)]

mod comptes;
mod db;
mod demo;
mod documents;
mod docx;
mod historique;
mod import;
mod metier;
mod pdf;
mod pricing;
mod web;

use crate::comptes::Role;

#[tokio::main]
async fn main() {
    let demo = std::env::var("GESTION_LOCATION_DEMO").map(|v| !v.is_empty() && v != "0").unwrap_or(false);
    let mut base = if demo {
        eprintln!("Mode démonstration : base en mémoire, rien n'est enregistré.");
        let mut b = db::Db::memory().expect("base en mémoire");
        demo::remplit(&mut b);
        b
    } else {
        let chemin = metier::db_path();
        match db::Db::open(&chemin) {
            Ok(b) => {
                eprintln!("Base : {}", chemin.display());
                b
            }
            Err(e) => {
                eprintln!("Impossible d'ouvrir la base {} : {e}", chemin.display());
                eprintln!("Dans Docker, le dossier donnees/ doit appartenir à l'utilisateur 1000 : sudo chown -R 1000:1000 donnees documents");
                std::process::exit(1);
            }
        }
    };
    // personne n'est connecté : aucune écriture tant que la connexion n'est pas faite
    base.role = Some(Role::Lecture);
    let etat = web::Etat::new(base);
    let adresse = std::env::var("GESTION_LOCATION_ADRESSE").unwrap_or_else(|_| "0.0.0.0:9080".into());
    let ecoute = match tokio::net::TcpListener::bind(&adresse).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Impossible d'écouter sur {adresse} : {e}");
            std::process::exit(1);
        }
    };
    eprintln!("Gestion des locations : http://{adresse}/");
    let arret = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let arret = async {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signal");
        tokio::select! { _ = arret => {}, _ = term.recv() => {} }
    };
    if let Err(e) = axum::serve(ecoute, web::routes(etat)).with_graceful_shutdown(arret).await {
        eprintln!("Serveur arrêté : {e}");
    }
}

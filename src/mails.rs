//! Mails : modèles (objet + texte avec repères), préparation des pièces jointes, construction du message,
//! envoi par SMTP ou fichier .eml à ouvrir dans sa messagerie, journal des envois.

use crate::db::{Db, Devis};
use crate::documents;
use crate::metier::Donnees;
use crate::pricing::{self, euros};
use lettre::message::header::ContentType;
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{Message, SmtpTransport, Transport};
use rusqlite::params;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

type Res<T> = Result<T, String>;

pub fn schema(conn: &rusqlite::Connection) -> Res<()> {
    conn.execute_batch(
        r#"
CREATE TABLE IF NOT EXISTS modeles_mail (
    id     INTEGER PRIMARY KEY,
    cle    TEXT NOT NULL DEFAULT '',
    langue TEXT NOT NULL DEFAULT 'fr',
    nom    TEXT NOT NULL,
    objet  TEXT NOT NULL,
    corps  TEXT NOT NULL,
    ordre  INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS mails_envoyes (
    id            INTEGER PRIMARY KEY,
    devis_id      INTEGER,
    quand         TEXT NOT NULL,
    destinataires TEXT NOT NULL,
    copie         TEXT NOT NULL DEFAULT '',
    objet         TEXT NOT NULL,
    pieces        TEXT NOT NULL DEFAULT '',
    mode          TEXT NOT NULL CHECK (mode IN ('smtp','eml')),
    par           TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_mails_devis ON mails_envoyes(devis_id);
"#,
    )
    .map_err(|e| e.to_string())?;
    let _ = conn.execute("ALTER TABLE modeles_mail ADD COLUMN langue TEXT NOT NULL DEFAULT 'fr'", []);
    // anciens modèles proposés (français + allemand dans le même texte) : remplacés par la version française
    // seulement s'ils n'ont pas été modifiés
    for (cle, _, _, corps) in ANCIENS_BILINGUES {
        let _ = conn.execute("DELETE FROM modeles_mail WHERE cle=?1 AND corps=?2", params![cle, corps]);
    }
    // modèles proposés manquants (par clé et par langue)
    for (i, (cle, langue, nom, objet, corps)) in MODELES_DEFAUT.iter().enumerate() {
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM modeles_mail WHERE cle=?1 AND langue=?2", params![cle, langue], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if n == 0 {
            conn.execute(
                "INSERT INTO modeles_mail(cle,langue,nom,objet,corps,ordre) VALUES (?1,?2,?3,?4,?5,?6)",
                params![cle, langue, nom, objet, corps, i as i64],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Premiers modèles proposés (version du 6 décembre 2026), à remplacer s'ils n'ont pas été touchés.
const ANCIENS_BILINGUES: [(&str, &str, &str, &str); 4] = [
    (
        "devis",
        "Envoi du devis",
        "Devis {Nb_Devis} — {Lieu} — {Dates}",
        "Bonjour {Contact},\n\nVeuillez trouver ci-joint notre devis {Nb_Devis} pour la mise à disposition de la {Lieu} ({Dates}), d'un montant de {Prix}.\nIl est valable jusqu'au {Validite}.\n\nNous restons à votre disposition pour toute question.\n\n—\n\nGuten Tag {Contact},\n\nanbei erhalten Sie unser Angebot {Nb_Devis} für {Platz} ({Dates_DE}) über {Prix}.\n\nMit freundlichen Grüßen\n\n{Signature}",
    ),
    (
        "convention",
        "Convention et facture d'acompte",
        "Convention et facture d'acompte — {Nb_Devis} — {Asso}",
        "Bonjour {Contact},\n\nVeuillez trouver ci-joint la convention de mise à disposition de la {Lieu} ({Dates}) ainsi que la facture d'acompte de {Acompte}.\nMerci de nous retourner la convention signée et de régler l'acompte avant le {Echeance}.\n\n—\n\nGuten Tag {Contact},\n\nanbei erhalten Sie den Vertrag für {Platz} ({Dates_DE}) sowie die Anzahlungsrechnung über {Acompte}.\nBitte senden Sie uns den unterschriebenen Vertrag zurück.\n\nMit freundlichen Grüßen\n\n{Signature}",
    ),
    (
        "solde",
        "Facture de solde",
        "Facture {Numero_Facture} — {Asso}",
        "Bonjour {Contact},\n\nMerci pour votre venue. Veuillez trouver ci-joint la facture {Numero_Facture} d'un montant de {Montant_Facture}, à régler avant le {Echeance}.\n\n—\n\nGuten Tag {Contact},\n\nvielen Dank für Ihren Besuch. Anbei erhalten Sie die Rechnung {Numero_Facture} über {Montant_Facture}, zahlbar bis {Echeance_DE}.\n\nMit freundlichen Grüßen\n\n{Signature}",
    ),
    (
        "relance",
        "Relance de paiement",
        "Rappel : facture {Numero_Facture} — {Asso}",
        "Bonjour {Contact},\n\nSauf erreur de notre part, la facture {Numero_Facture} d'un montant de {Montant_Facture}, échue le {Echeance}, n'a pas encore été réglée. Vous la trouverez à nouveau ci-jointe.\nSi le paiement a été effectué entre-temps, merci de ne pas tenir compte de ce message.\n\n—\n\nGuten Tag {Contact},\n\nunserer Kenntnis nach ist die Rechnung {Numero_Facture} über {Montant_Facture} (fällig am {Echeance_DE}) noch offen. Sie finden sie anbei erneut.\n\nMit freundlichen Grüßen\n\n{Signature}",
    ),
];

/// Modèles proposés : (clé, langue, nom, objet, texte).
const MODELES_DEFAUT: [(&str, &str, &str, &str, &str); 15] = [
    ("devis", "fr", "Envoi du devis", "Devis {Nb_Devis} — {Lieu} — {Dates}",
     "Bonjour {Contact},\n\nVeuillez trouver ci-joint notre devis {Nb_Devis} pour la mise à disposition de la {Lieu} ({Dates}), d'un montant de {Prix}.\nIl est valable jusqu'au {Validite}.\n\nNous restons à votre disposition pour toute question.\n\nBien cordialement,\n\n{Signature}"),
    ("devis", "de", "Angebot", "Angebot {Nb_Devis} — {Platz} — {Dates_DE}",
     "Guten Tag {Contact},\n\nanbei erhalten Sie unser Angebot {Nb_Devis} für {Platz} ({Dates_DE}) über {Prix}.\nDas Angebot ist gültig bis {Validite_DE}.\n\nFür Fragen stehen wir Ihnen gerne zur Verfügung.\n\nMit freundlichen Grüßen\n\n{Signature}"),
    ("devis", "en", "Quotation", "Quotation {Nb_Devis} — {Dates}",
     "Dear {Contact},\n\nPlease find attached our quotation {Nb_Devis} for the rental of {Lieu} ({Dates}), amounting to {Prix}.\nIt is valid until {Validite}.\n\nPlease do not hesitate to contact us with any questions.\n\nKind regards,\n\n{Signature}"),
    ("convention", "fr", "Convention et facture d'acompte", "Convention et facture d'acompte — {Nb_Devis} — {Asso}",
     "Bonjour {Contact},\n\nVeuillez trouver ci-joint la convention de mise à disposition de la {Lieu} ({Dates}) ainsi que la facture d'acompte de {Acompte}.\nMerci de nous retourner la convention signée et de régler l'acompte avant le {Echeance}.\n\nBien cordialement,\n\n{Signature}"),
    ("convention", "de", "Vertrag und Anzahlungsrechnung", "Vertrag und Anzahlungsrechnung — {Nb_Devis} — {Asso}",
     "Guten Tag {Contact},\n\nanbei erhalten Sie den Vertrag für {Platz} ({Dates_DE}) sowie die Anzahlungsrechnung über {Acompte}.\nBitte senden Sie uns den unterschriebenen Vertrag zurück und überweisen Sie die Anzahlung bis {Echeance_DE}.\n\nMit freundlichen Grüßen\n\n{Signature}"),
    ("convention", "en", "Agreement and deposit invoice", "Rental agreement and deposit invoice — {Nb_Devis} — {Asso}",
     "Dear {Contact},\n\nPlease find attached the rental agreement for {Lieu} ({Dates}) and the deposit invoice of {Acompte}.\nPlease return the signed agreement and pay the deposit by {Echeance}.\n\nKind regards,\n\n{Signature}"),
    ("solde", "fr", "Facture de solde", "Facture {Numero_Facture} — {Asso}",
     "Bonjour {Contact},\n\nMerci pour votre venue. Veuillez trouver ci-joint la facture {Numero_Facture} d'un montant de {Montant_Facture}, à régler avant le {Echeance}.\n\nBien cordialement,\n\n{Signature}"),
    ("solde", "de", "Schlussrechnung", "Rechnung {Numero_Facture} — {Asso}",
     "Guten Tag {Contact},\n\nvielen Dank für Ihren Besuch. Anbei erhalten Sie die Rechnung {Numero_Facture} über {Montant_Facture}, zahlbar bis {Echeance_DE}.\n\nMit freundlichen Grüßen\n\n{Signature}"),
    ("solde", "en", "Final invoice", "Invoice {Numero_Facture} — {Asso}",
     "Dear {Contact},\n\nThank you for your visit. Please find attached invoice {Numero_Facture} for {Montant_Facture}, payable by {Echeance}.\n\nKind regards,\n\n{Signature}"),
    ("relance", "fr", "Relance de paiement", "Rappel : facture {Numero_Facture} — {Asso}",
     "Bonjour {Contact},\n\nSauf erreur de notre part, la facture {Numero_Facture} d'un montant de {Montant_Facture}, échue le {Echeance}, n'a pas encore été réglée. Vous la trouverez à nouveau ci-jointe.\nSi le paiement a été effectué entre-temps, merci de ne pas tenir compte de ce message.\n\nBien cordialement,\n\n{Signature}"),
    ("relance", "de", "Zahlungserinnerung", "Zahlungserinnerung: Rechnung {Numero_Facture} — {Asso}",
     "Guten Tag {Contact},\n\nunserer Kenntnis nach ist die Rechnung {Numero_Facture} über {Montant_Facture} (fällig am {Echeance_DE}) noch offen. Sie finden sie anbei erneut.\nSollten Sie die Zahlung bereits veranlasst haben, betrachten Sie dieses Schreiben bitte als gegenstandslos.\n\nMit freundlichen Grüßen\n\n{Signature}"),
    ("relance", "en", "Payment reminder", "Reminder: invoice {Numero_Facture} — {Asso}",
     "Dear {Contact},\n\nAccording to our records, invoice {Numero_Facture} for {Montant_Facture}, due on {Echeance}, has not yet been paid. Please find it attached again.\nIf you have already made the payment, please disregard this message.\n\nKind regards,\n\n{Signature}"),
    ("groupe", "fr", "Information à tous", "Information — {Etablissement}",
     "Bonjour {Contact},\n\n\n\nBien cordialement,\n\n{Signature}"),
    ("groupe", "de", "Information an alle", "Information — {Etablissement}",
     "Guten Tag {Contact},\n\n\n\nMit freundlichen Grüßen\n\n{Signature}"),
    ("groupe", "en", "Information to all", "Information — {Etablissement}",
     "Dear {Contact},\n\n\n\nKind regards,\n\n{Signature}"),
];

#[derive(Clone, Debug, Default)]
pub struct ModeleMail {
    pub id: i64,
    pub cle: String,
    pub langue: String,
    pub nom: String,
    pub objet: String,
    pub corps: String,
}

#[derive(Clone, Debug)]
pub struct Envoi {
    pub id: i64,
    pub devis_id: Option<i64>,
    pub quand: String,
    pub destinataires: String,
    pub copie: String,
    pub objet: String,
    pub pieces: String,
    pub mode: String,
    pub par: String,
}

impl Db {
    pub fn modeles_mail(&self) -> Res<Vec<ModeleMail>> {
        let mut st = self.conn.prepare("SELECT id,cle,langue,nom,objet,corps FROM modeles_mail ORDER BY CASE langue WHEN 'fr' THEN 0 WHEN 'de' THEN 1 ELSE 2 END, ordre, id").map_err(|e| e.to_string())?;
        let v = st
            .query_map([], |r| Ok(ModeleMail { id: r.get(0)?, cle: r.get(1)?, langue: r.get(2)?, nom: r.get(3)?, objet: r.get(4)?, corps: r.get(5)? }))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(v)
    }

    pub fn save_modele_mail(&self, m: &ModeleMail) -> Res<i64> {
        self.ecrire()?;
        if m.nom.trim().is_empty() || m.objet.trim().is_empty() {
            return Err("Le nom et l'objet du modèle sont obligatoires.".into());
        }
        if m.id == 0 {
            self.conn
                .execute(
                    "INSERT INTO modeles_mail(cle,langue,nom,objet,corps,ordre) VALUES ('',?1,?2,?3,?4,(SELECT COALESCE(MAX(ordre),0)+1 FROM modeles_mail))",
                    params![langue_valide(&m.langue), m.nom.trim(), m.objet.trim(), m.corps],
                )
                .map_err(|e| e.to_string())?;
            Ok(self.conn.last_insert_rowid())
        } else {
            self.conn
                .execute(
                    "UPDATE modeles_mail SET nom=?1, objet=?2, corps=?3, langue=?4 WHERE id=?5",
                    params![m.nom.trim(), m.objet.trim(), m.corps, langue_valide(&m.langue), m.id],
                )
                .map_err(|e| e.to_string())?;
            Ok(m.id)
        }
    }

    pub fn delete_modele_mail(&self, id: i64) -> Res<()> {
        self.ecrire()?;
        self.conn.execute("DELETE FROM modeles_mail WHERE id=?1", [id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn note_envoi(&self, e: &Envoi) -> Res<i64> {
        self.ecrire()?;
        self.conn
            .execute(
                "INSERT INTO mails_envoyes(devis_id,quand,destinataires,copie,objet,pieces,mode,par) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![e.devis_id, e.quand, e.destinataires, e.copie, e.objet, e.pieces, e.mode, e.par],
            )
            .map_err(|e| e.to_string())?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn envois(&self, devis_id: Option<i64>) -> Res<Vec<Envoi>> {
        let mut st = self
            .conn
            .prepare("SELECT id,devis_id,quand,destinataires,copie,objet,pieces,mode,par FROM mails_envoyes WHERE ?1 IS NULL OR devis_id=?1 ORDER BY quand DESC, id DESC LIMIT 200")
            .map_err(|e| e.to_string())?;
        let v = st
            .query_map([devis_id], |r| {
                Ok(Envoi {
                    id: r.get(0)?,
                    devis_id: r.get(1)?,
                    quand: r.get(2)?,
                    destinataires: r.get(3)?,
                    copie: r.get(4)?,
                    objet: r.get(5)?,
                    pieces: r.get(6)?,
                    mode: r.get(7)?,
                    par: r.get(8)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(v)
    }
}

pub fn langue_valide(l: &str) -> &'static str {
    match l {
        "de" => "de",
        "en" => "en",
        _ => "fr",
    }
}

// ------------------------------------------------------------------ réglages d'envoi

/// Réglages d'envoi (Paramètres → Envoi des mails), avec leurs valeurs par défaut.
pub const CLES_MAIL: [(&str, &str); 8] = [
    ("mail_adresse", ""),
    ("mail_nom", ""),
    ("mail_signature", ""),
    ("mail_copie", "1"),
    ("smtp_hote", ""),
    ("smtp_port", "587"),
    ("smtp_securite", "starttls"),
    ("smtp_utilisateur", ""),
];
/// Mot de passe SMTP : enregistré à part, jamais réaffiché.
pub const CLE_MDP: &str = "smtp_mdp";

#[derive(Clone, Debug)]
pub struct Smtp {
    pub hote: String,
    pub port: u16,
    pub securite: String,
    pub utilisateur: String,
    pub mdp: String,
}

/// Expéditeur et serveur d'envoi.
#[derive(Clone, Debug)]
pub struct Reglages {
    pub adresse: String,
    pub nom: String,
    pub signature: String,
    pub copie: bool,
    /// `None` : pas de serveur réglé, seul le fichier .eml est proposé.
    pub smtp: Option<Smtp>,
}

impl Reglages {
    pub fn depuis(p: &BTreeMap<String, String>) -> Reglages {
        let v = |k: &str| p.get(k).cloned().unwrap_or_else(|| CLES_MAIL.iter().find(|(c, _)| *c == k).map(|(_, d)| d.to_string()).unwrap_or_default()).trim().to_string();
        let hote = v("smtp_hote");
        let signature = {
            let s = p.get("mail_signature").cloned().unwrap_or_default();
            if s.trim().is_empty() { p.get("expediteur").cloned().unwrap_or_default() } else { s }
        };
        Reglages {
            adresse: v("mail_adresse"),
            nom: v("mail_nom"),
            signature,
            copie: v("mail_copie") == "1",
            smtp: (!hote.is_empty()).then(|| Smtp {
                hote,
                port: v("smtp_port").parse().unwrap_or(587),
                securite: v("smtp_securite"),
                utilisateur: v("smtp_utilisateur"),
                mdp: p.get(CLE_MDP).cloned().unwrap_or_default(),
            }),
        }
    }

    pub fn expediteur(&self) -> Res<Mailbox> {
        if self.adresse.is_empty() {
            return Err("Indiquez l'adresse d'envoi dans Paramètres → Envoi des mails.".into());
        }
        let nom = if self.nom.is_empty() { None } else { Some(self.nom.clone()) };
        Ok(Mailbox::new(nom, self.adresse.parse().map_err(|_| format!("Adresse d'envoi invalide : {}", self.adresse))?))
    }
}

/// Liste d'adresses séparées par des virgules ou des points-virgules.
pub fn adresses(s: &str) -> Res<Vec<Mailbox>> {
    s.split([',', ';', '\n'])
        .map(|a| a.trim())
        .filter(|a| !a.is_empty())
        .map(|a| a.parse::<Mailbox>().map_err(|_| format!("Adresse invalide : {a}")))
        .collect()
}

// ------------------------------------------------------------------ textes

/// Remplace les repères {Cle} par leur valeur ; les repères inconnus restent visibles.
pub fn remplace(texte: &str, valeurs: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(texte.len());
    let mut reste = texte;
    while let Some(i) = reste.find('{') {
        out.push_str(&reste[..i]);
        let apres = &reste[i + 1..];
        match apres.find('}') {
            Some(j) if j > 0 && j <= 40 && apres[..j].chars().all(|c| c.is_alphanumeric() || c == '_') => {
                let cle = &apres[..j];
                match valeurs.get(cle) {
                    Some(v) => out.push_str(v),
                    None => {
                        out.push('{');
                        out.push_str(cle);
                        out.push('}');
                    }
                }
                reste = &apres[j + 1..];
            }
            _ => {
                out.push('{');
                reste = apres;
            }
        }
    }
    out.push_str(reste);
    out
}

/// Valeurs des repères d'un mail : celles de la convention, plus les montants, la facture choisie et la signature.
pub fn valeurs(d: &Donnees, x: &Devis, facture_id: Option<i64>, r: &Reglages) -> BTreeMap<String, String> {
    let mut v = documents::valeurs_contrat(d, x);
    let calc = d.calc(x);
    v.insert("Prix".into(), euros(calc.total));
    v.insert("Acompte".into(), euros(calc.acompte));
    v.insert("Reste_a_payer".into(), euros(calc.total - d.paye_sum(x.id)));
    let validite = pricing::add_months(x.date_devis, d.regles.validite_mois);
    v.insert("Validite".into(), pricing::date_fr(validite));
    v.insert("Validite_DE".into(), pricing::date_de(validite));
    v.insert("Etablissement".into(), d.etablissement());
    v.insert("Signature".into(), r.signature.trim().to_string());
    let contact = d.client(x.client_id).map(|c| if c.contact.trim().is_empty() { c.nom.clone() } else { c.contact.clone() }).unwrap_or_default();
    v.insert("Contact".into(), contact);
    // facture visée : celle choisie, sinon la dernière à encaisser du devis, sinon la dernière
    let f = facture_id
        .and_then(|id| d.factures.iter().find(|f| f.id == id && f.devis_id == x.id))
        .or_else(|| d.factures.iter().filter(|f| f.devis_id == x.id && f.statut == "emise").max_by_key(|f| (f.date_facture, f.id)))
        .or_else(|| d.factures.iter().filter(|f| f.devis_id == x.id && f.statut != "annulee").max_by_key(|f| (f.date_facture, f.id)));
    if let Some(f) = f {
        v.insert("Numero_Facture".into(), f.numero.clone());
        v.insert("Montant_Facture".into(), euros(f.montant));
        v.insert("Echeance".into(), pricing::date_fr(f.echeance));
        v.insert("Echeance_DE".into(), pricing::date_de(f.echeance));
    } else {
        let ech = d.today + chrono::Duration::days(d.regles.delai_paiement_jours);
        v.insert("Echeance".into(), pricing::date_fr(ech));
        v.insert("Echeance_DE".into(), pricing::date_de(ech));
    }
    v
}

/// Valeurs des repères d'un mail groupé (sans devis) : le client, l'établissement et la signature.
pub fn valeurs_client(d: &Donnees, c: &crate::db::Client, r: &Reglages) -> BTreeMap<String, String> {
    let mut v = BTreeMap::new();
    v.insert("Contact".into(), if c.contact.trim().is_empty() { c.nom.clone() } else { c.contact.clone() });
    v.insert("Asso".into(), c.nom.clone());
    v.insert("Associationent".into(), c.nom.clone());
    v.insert("Ville".into(), c.ville.clone());
    v.insert("Etablissement".into(), d.etablissement());
    v.insert("Signature".into(), r.signature.trim().to_string());
    v.insert("Lieu".into(), d.regles.nom_lieu.clone());
    v
}

// ------------------------------------------------------------------ pièces jointes

#[derive(Clone)]
pub struct Piece {
    pub nom: String,
    pub octets: Vec<u8>,
    pub mime: &'static str,
}

/// Pièce proposée dans le formulaire : (code, libellé). Codes : « devis », « contrat:ID », « facture:ID ».
/// Type MIME d'un fichier joint, d'après son extension.
pub fn type_mime(nom: &str) -> &'static str {
    let ext = std::path::Path::new(nom).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "doc" => "application/msword",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "xls" => "application/vnd.ms-excel",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "txt" => "text/plain",
        "csv" => "text/csv",
        "zip" => "application/zip",
        "ics" => "text/calendar",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
}

/// Taille totale maximale des pièces jointes (la plupart des serveurs refusent au-delà de 20 à 25 Mo).
pub const JOINTS_MAX: usize = 20 * 1024 * 1024;

/// Fichiers ajoutés depuis l'ordinateur → pièces jointes (taille totale contrôlée avec les autres pièces).
pub fn pieces_ajoutees(fichiers: Vec<crate::web::Joint>, deja: &[Piece]) -> Res<Vec<Piece>> {
    let v: Vec<Piece> = fichiers.into_iter().map(|f| Piece { mime: type_mime(&f.nom), nom: f.nom, octets: f.octets }).collect();
    let total: usize = deja.iter().chain(v.iter()).map(|p| p.octets.len()).sum();
    if total > JOINTS_MAX {
        return Err(format!("Pièces jointes trop lourdes : {:.1} Mo au total (maximum {} Mo).", total as f64 / 1_048_576.0, JOINTS_MAX / 1_048_576));
    }
    Ok(v)
}

pub fn pieces_possibles(d: &Donnees, x: &Devis) -> Vec<(String, String)> {
    let mut v = vec![("devis".to_string(), format!("Devis {} (PDF)", x.numero))];
    for k in d.contrats.iter().filter(|k| k.devis_id == x.id) {
        let signee = k.signe.as_deref().map(|p| std::path::Path::new(p).is_file()).unwrap_or(false);
        v.push((format!("contrat:{}", k.id), format!("Convention du {} ({})", pricing::date_fr(k.date_creation), if signee { "version signée" } else { "PDF" })));
    }
    for f in d.factures.iter().filter(|f| f.devis_id == x.id && f.statut != "annulee") {
        v.push((format!("facture:{}", f.id), format!("Facture {} — {} — {} (PDF)", f.numero, crate::metier::genre_facture(&f.genre).to_lowercase(), euros(f.montant))));
    }
    // certificats administratifs et autres documents rattachés au devis
    for doc in d.documents.iter().filter(|doc| doc.devis_id == Some(x.id) && doc.genre == "autre" && std::path::Path::new(&doc.fichier).is_file()) {
        let nom = std::path::Path::new(&doc.fichier).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        v.push((format!("doc:{}", doc.id), nom));
    }
    v
}

fn lit(p: &std::path::Path) -> Res<Vec<u8>> {
    std::fs::read(p).map_err(|e| format!("{} illisible : {e}", p.display()))
}

/// Prépare les pièces choisies (PDF créés ou refaits au besoin).
pub fn prepare_pieces(d: &Donnees, x: &Devis, choix: &[String]) -> Res<Vec<Piece>> {
    let client = d.client(x.client_id).ok_or("client introuvable")?;
    let mut v = vec![];
    for c in choix {
        let (genre, id) = c.split_once(':').map(|(g, i)| (g, i.parse::<i64>().unwrap_or(0))).unwrap_or((c.as_str(), 0));
        match genre {
            "devis" => {
                let out = crate::documents::dossier_location(d, x).join(format!("Devis {}.pdf", x.numero));
                crate::pdf::devis_pdf(&out, &d.entete(), x, client, d.motif(x.motif_code), &d.calc(x), &d.regles)?;
                v.push(Piece { nom: format!("Devis {}.pdf", x.numero), octets: lit(&out)?, mime: "application/pdf" });
            }
            "contrat" => {
                let k = d.contrats.iter().find(|k| k.id == id && k.devis_id == x.id).ok_or("Convention introuvable.")?;
                // version signée déposée : c'est elle qui part
                if let Some(sg) = k.signe.as_deref().map(PathBuf::from).filter(|p| p.is_file()) {
                    let ext = sg.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_else(|| "pdf".into());
                    let nom = format!("Convention {} signée.{ext}", x.numero);
                    v.push(Piece { mime: type_mime(&nom), nom, octets: lit(&sg)? });
                    continue;
                }
                match documents::pdf_a_jour(Some(&k.fichier), k.pdf.as_deref()) {
                    Ok(Some(p)) => v.push(Piece { nom: format!("Convention {}.pdf", x.numero), octets: lit(&p)?, mime: "application/pdf" }),
                    // sans LibreOffice : le Word part tel quel
                    _ => v.push(Piece {
                        nom: format!("Convention {}.docx", x.numero),
                        octets: lit(&PathBuf::from(&k.fichier))?,
                        mime: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                    }),
                }
            }
            "facture" => {
                let f = d.factures.iter().find(|f| f.id == id && f.devis_id == x.id).ok_or("Facture introuvable.")?;
                let p = match documents::pdf_a_jour(f.docx.as_deref(), f.pdf.as_deref()) {
                    Ok(Some(p)) => p,
                    _ => documents::fichiers_facture(d, f)?.1,
                };
                v.push(Piece { nom: format!("{}.pdf", documents::nom_facture(d, f)), octets: lit(&p)?, mime: "application/pdf" });
            }
            "doc" => {
                let doc = d.documents.iter().find(|doc| doc.id == id && doc.devis_id == Some(x.id)).ok_or("Document introuvable.")?;
                let p = std::path::PathBuf::from(&doc.fichier);
                let nom = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "document.pdf".into());
                v.push(Piece { mime: type_mime(&nom), nom, octets: lit(&p)? });
            }
            _ => return Err(format!("Pièce inconnue : {c}")),
        }
    }
    let total: usize = v.iter().map(|p| p.octets.len()).sum();
    if total > 20 * 1024 * 1024 {
        return Err("Pièces jointes trop lourdes (plus de 20 Mo) : retirez-en une.".into());
    }
    Ok(v)
}

// ------------------------------------------------------------------ message et envoi

pub struct Brouillon {
    pub a: Vec<Mailbox>,
    pub cc: Vec<Mailbox>,
    pub objet: String,
    pub corps: String,
}

/// Construit le message (texte + pièces jointes). `copie_cachee` : adresse en copie cachée (soi-même).
pub fn construit(de: Mailbox, b: &Brouillon, pieces: &[Piece], copie_cachee: Option<Mailbox>) -> Res<Message> {
    if b.a.is_empty() {
        return Err("Indiquez au moins un destinataire.".into());
    }
    if b.objet.trim().is_empty() {
        return Err("L'objet du mail est vide.".into());
    }
    let mut m = Message::builder().from(de.clone()).reply_to(de).subject(b.objet.trim());
    for a in &b.a {
        m = m.to(a.clone());
    }
    for c in &b.cc {
        m = m.cc(c.clone());
    }
    if let Some(bcc) = copie_cachee {
        m = m.bcc(bcc);
    }
    let mut corps = MultiPart::mixed().singlepart(SinglePart::plain(b.corps.replace("\r\n", "\n")));
    for p in pieces {
        let ct = ContentType::parse(p.mime).map_err(|e| e.to_string())?;
        corps = corps.singlepart(Attachment::new(p.nom.clone()).body(p.octets.clone(), ct));
    }
    m.multipart(corps).map_err(|e| format!("Mail impossible à construire : {e}"))
}

/// Fichier .eml : s'ouvre comme un brouillon prêt à envoyer (Outlook : X-Unsent ; Thunderbird : « Modifier comme nouveau »).
pub fn eml(m: &Message) -> Vec<u8> {
    let mut v = b"X-Unsent: 1\r\n".to_vec();
    v.extend(m.formatted());
    v
}

/// Envoi par le serveur SMTP réglé.
pub fn envoie(s: &Smtp, m: &Message) -> Res<()> {
    let tls = || TlsParameters::new(s.hote.clone()).map_err(|e| format!("TLS : {e}"));
    let builder = match s.securite.as_str() {
        "tls" => SmtpTransport::builder_dangerous(&s.hote).tls(Tls::Wrapper(tls()?)),
        "aucune" => SmtpTransport::builder_dangerous(&s.hote).tls(Tls::None),
        _ => SmtpTransport::builder_dangerous(&s.hote).tls(Tls::Required(tls()?)),
    };
    let mut builder = builder.port(s.port).timeout(Some(Duration::from_secs(30)));
    if !s.utilisateur.is_empty() {
        builder = builder.credentials(Credentials::new(s.utilisateur.clone(), s.mdp.clone()));
    }
    builder.build().send(m).map(|_| ()).map_err(|e| format!("Envoi refusé par le serveur {} : {e}", s.hote))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reperes_remplaces() {
        let mut v = BTreeMap::new();
        v.insert("Asso".to_string(), "Cie A".to_string());
        v.insert("Prix".to_string(), "1 200 €".to_string());
        assert_eq!(remplace("Bonjour {Asso}, total {Prix}. {Inconnu} {pas une clé} {", &v), "Bonjour Cie A, total 1 200 €. {Inconnu} {pas une clé} {");
    }

    #[test]
    fn adresses_et_message() {
        assert_eq!(adresses("a@b.org; Claire <c@d.at>, ").unwrap().len(), 2);
        assert!(adresses("pas-une-adresse").is_err());
        let b = Brouillon { a: adresses("client@exemple.org").unwrap(), cc: vec![], objet: "Convention".into(), corps: "Bonjour\nà bientôt".into() };
        let de: Mailbox = "Studio <studio@exemple.org>".parse().unwrap();
        let m = construit(de.clone(), &b, &[Piece { nom: "Facture 1.pdf".into(), octets: b"%PDF-1.4 essai".to_vec(), mime: "application/pdf" }], Some(de.clone())).unwrap();
        let e = String::from_utf8_lossy(&eml(&m)).to_string();
        assert!(e.starts_with("X-Unsent: 1\r\n"));
        assert!(e.contains("To: client@exemple.org") && e.contains("Subject: Convention"));
        assert!(e.contains("filename=\"Facture 1.pdf\""));
        assert!(!e.contains("Bcc:"), "la copie cachée ne figure pas dans le fichier");
        let vide = Brouillon { a: vec![], cc: vec![], objet: "x".into(), corps: String::new() };
        assert!(construit(de, &vide, &[], None).is_err());
    }

    #[test]
    fn modeles_par_defaut() {
        let db = Db::memory().unwrap();
        let m = db.modeles_mail().unwrap();
        assert_eq!(m.len(), 15);
        for l in ["fr", "de", "en"] {
            assert!(m.iter().any(|x| x.cle == "relance" && x.langue == l), "{l}");
        }
        // les anciens modèles bilingues non modifiés sont remplacés, une seule fois
        let (cle, nom, objet, corps) = ANCIENS_BILINGUES[0];
        db.conn.execute("DELETE FROM modeles_mail WHERE cle='devis' AND langue='fr'", []).unwrap();
        db.conn.execute("INSERT INTO modeles_mail(cle,langue,nom,objet,corps) VALUES (?1,'fr',?2,?3,?4)", params![cle, nom, objet, corps]).unwrap();
        schema(&db.conn).unwrap();
        schema(&db.conn).unwrap();
        let m = db.modeles_mail().unwrap();
        assert_eq!(m.len(), 15);
        assert!(!m.iter().any(|x| x.corps == corps));
    }
}

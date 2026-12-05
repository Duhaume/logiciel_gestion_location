//! Devis et factures bilingues (FR / DE) en PDF.

use crate::db::{Client, Devis, Facture, Motif};
use crate::pricing::{self, Calcul, Regles};
use printpdf::*;
use std::io::BufWriter;
use std::path::Path;

static FONT: &[u8] = include_bytes!("../assets/DejaVuSans.ttf");
static FONT_BOLD: &[u8] = include_bytes!("../assets/DejaVuSans-Bold.ttf");

/// Textes fixes du document (modifiables dans Paramètres).
#[derive(Clone, Debug)]
pub struct Entete {
    /// Nom de l'établissement (Paramètres → Établissement).
    pub etablissement: String,
    /// Logo principal (en-tête) et logo secondaire (pied de page), fichiers image facultatifs.
    pub logo: Option<std::path::PathBuf>,
    pub logo2: Option<std::path::PathBuf>,
    pub expediteur: Vec<String>,
    pub pied: Vec<String>,
    pub conditions: Vec<String>,
    pub mention_tva: String,
    pub iban: String,
    pub bic: String,
    pub banque: String,
    pub ville: String,
}

const H: f32 = 297.0;

struct P {
    layer: PdfLayerReference,
    font: IndirectFontRef,
    bold: IndirectFontRef,
}

fn c(r: f32, g: f32, b: f32) -> Color {
    Color::Rgb(Rgb::new(r, g, b, None))
}

impl P {
    fn text(&self, x: f32, y: f32, size: f32, bold: bool, s: &str) {
        self.layer.use_text(s, size, Mm(x), Mm(H - y), if bold { &self.bold } else { &self.font });
    }
    fn width(size: f32, bold: bool, s: &str) -> f32 {
        // largeur moyenne DejaVu Sans ≈ 0,58 em (0,66 en gras) ; 1 pt = 0,3528 mm
        s.chars().count() as f32 * size * if bold { 0.66 } else { 0.58 } * 0.3528
    }
    fn text_right(&self, xr: f32, y: f32, size: f32, bold: bool, s: &str) {
        self.text(xr - Self::width(size, bold, s), y, size, bold, s);
    }
    fn color(&self, col: Color) {
        self.layer.set_fill_color(col);
    }
    fn rect(&self, x: f32, y: f32, w: f32, h: f32, col: Color) {
        self.layer.set_fill_color(col);
        self.layer.add_rect(Rect::new(Mm(x), Mm(H - y - h), Mm(x + w), Mm(H - y)).with_mode(path::PaintMode::Fill));
        self.layer.set_fill_color(c(0.0, 0.0, 0.0));
    }
    fn hline(&self, x1: f32, x2: f32, y: f32, col: Color) {
        self.layer.set_outline_color(col);
        self.layer.set_outline_thickness(0.6);
        self.layer.add_line(Line {
            points: vec![(Point::new(Mm(x1), Mm(H - y)), false), (Point::new(Mm(x2), Mm(H - y)), false)],
            is_closed: false,
        });
    }
    /// Texte avec retour à la ligne ; renvoie la nouvelle position y.
    fn para(&self, x: f32, mut y: f32, width_mm: f32, size: f32, bold: bool, s: &str) -> f32 {
        let max_chars = (width_mm / (size * 0.56 * 0.3528)).max(10.0) as usize;
        for line in wrap(s, max_chars) {
            self.text(x, y, size, bold, &line);
            y += size * 0.3528 * 1.35;
        }
        y
    }
}

fn wrap(s: &str, max: usize) -> Vec<String> {
    let mut lines = vec![];
    let mut cur = String::new();
    for w in s.split(' ').filter(|w| !w.is_empty()) {
        if cur.chars().count() + w.chars().count() + 1 > max && !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(w);
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

fn new_doc(title: &str) -> Result<(PdfDocumentReference, P), String> {
    let (doc, page, layer) = PdfDocument::new(title, Mm(210.0), Mm(H), "Calque 1");
    let font = doc.add_external_font_with_subsetting(FONT, true).map_err(|e| e.to_string())?;
    let bold = doc.add_external_font_with_subsetting(FONT_BOLD, true).map_err(|e| e.to_string())?;
    let layer = doc.get_page(page).get_layer(layer);
    Ok((doc, P { layer, font, bold }))
}

fn save(doc: PdfDocumentReference, out: &Path) -> Result<(), String> {
    if let Some(p) = out.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let f = std::fs::File::create(out).map_err(|e| format!("Impossible d'écrire {} : {e}", out.display()))?;
    doc.save(&mut BufWriter::new(f)).map_err(|e| e.to_string())
}

const ACCENT: (f32, f32, f32) = (0.55, 0.12, 0.16);

/// Charge une image (PNG, JPEG…) en aplatissant la transparence sur fond blanc.
fn charge_logo(chemin: &Path) -> Option<image_crate::DynamicImage> {
    let img = image_crate::open(chemin).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let mut rgb = image_crate::RgbImage::new(w, h);
    for (x, y, px) in img.enumerate_pixels() {
        let a = px[3] as f32 / 255.0;
        let m = |v: u8| (v as f32 * a + 255.0 * (1.0 - a)).round() as u8;
        rgb.put_pixel(x, y, image_crate::Rgb([m(px[0]), m(px[1]), m(px[2])]));
    }
    Some(image_crate::DynamicImage::ImageRgb8(rgb))
}

/// Place un logo dans le cadre (x, y_haut, largeur max, hauteur max) en mm ; renvoie sa largeur réelle.
fn place_logo(p: &P, chemin: &Path, x: f32, y_haut: f32, max_w: f32, max_h: f32, aligne_droite: bool) -> Option<(f32, f32)> {
    let img = charge_logo(chemin)?;
    let (w, h) = (img.width() as f32, img.height() as f32);
    if w < 1.0 || h < 1.0 {
        return None;
    }
    // dpi tel que l'image tienne dans le cadre (1 pouce = 25,4 mm)
    let dpi = (h * 25.4 / max_h).max(w * 25.4 / max_w);
    let (lw, lh) = (w * 25.4 / dpi, h * 25.4 / dpi);
    let x0 = if aligne_droite { x - lw } else { x };
    Image::from_dynamic_image(&img).add_to_layer(
        p.layer.clone(),
        ImageTransform { translate_x: Some(Mm(x0)), translate_y: Some(Mm(H - y_haut - lh)), dpi: Some(dpi), ..Default::default() },
    );
    Some((lw, lh))
}

fn bandeau(p: &P, e: &Entete, titre: &str, numero: &str, date_txt: &str) {
    p.rect(0.0, 0.0, 210.0, 8.0, c(ACCENT.0, ACCENT.1, ACCENT.2));
    // logo de l'établissement (Paramètres), sinon un repère graphique neutre
    let nom = e.etablissement.to_uppercase();
    match e.logo.as_deref().and_then(|l| place_logo(p, l, 18.0, 11.0, 45.0, 16.0, false)) {
        // avec logo : le nom passe sous le logo, à gauche, sans toucher le numéro du document à droite
        Some((_, lh)) => {
            let taille = (85.0 / (nom.chars().count().max(1) as f32 * 0.66 * 0.3528)).clamp(7.0, 11.0);
            p.text(18.0, 11.0 + lh + 4.5, taille, true, &nom);
        }
        None => {
            p.rect(18.0, 16.0, 10.0, 10.0, c(ACCENT.0, ACCENT.1, ACCENT.2));
            p.rect(21.0, 19.0, 4.0, 4.0, c(1.0, 1.0, 1.0));
            let taille = (70.0 / (nom.chars().count().max(1) as f32 * 0.66 * 0.3528)).clamp(8.0, 16.0);
            p.text(32.0, 23.5, taille, true, &nom);
        }
    }
    p.color(c(0.35, 0.35, 0.35));
    p.text_right(192.0, 18.0, 9.0, false, date_txt);
    p.color(c(0.0, 0.0, 0.0));
    p.text_right(192.0, 25.0, 12.0, true, &format!("{titre} N° {numero}"));
}

fn blocs_adresses(p: &P, e: &Entete, client: &Client, y: f32) -> f32 {
    p.color(c(0.45, 0.45, 0.45));
    p.text(18.0, y, 8.0, true, "EXPÉDITEUR / ABSENDER");
    p.text(112.0, y, 8.0, true, "DESTINATAIRE / EMPFÄNGER");
    p.color(c(0.0, 0.0, 0.0));
    let mut y1 = y + 5.5;
    for l in &e.expediteur {
        p.text(18.0, y1, 9.5, false, l);
        y1 += 4.6;
    }
    let mut y2 = y + 5.5;
    let mut lignes = vec![client.nom.clone()];
    if !client.contact.is_empty() {
        lignes.push(client.contact.clone());
    }
    let adr = client.adresse_complete();
    if !adr.is_empty() {
        lignes.push(adr);
    }
    if !client.pays.is_empty() {
        lignes.push(client.pays.clone());
    }
    if !client.email.is_empty() {
        lignes.push(client.email.clone());
    }
    for (i, l) in lignes.iter().enumerate() {
        p.text(112.0, y2, 9.5, i == 0, l);
        y2 += 4.6;
    }
    y1.max(y2) + 4.0
}

fn pied(p: &P, e: &Entete) {
    p.hline(18.0, 192.0, 272.0, c(0.75, 0.75, 0.75));
    // logo secondaire (tutelle, partenaire…) en bas à droite
    if let Some(l) = e.logo2.as_deref() {
        place_logo(p, l, 192.0, 274.0, 40.0, 14.0, true);
    }
    let mut y = 277.0;
    p.color(c(0.4, 0.4, 0.4));
    for l in &e.pied {
        p.text(18.0, y, 7.5, false, l);
        y += 3.8;
    }
    p.color(c(0.0, 0.0, 0.0));
}

pub fn devis_pdf(
    out: &Path,
    e: &Entete,
    d: &Devis,
    client: &Client,
    motif: Option<&Motif>,
    calc: &Calcul,
    r: &Regles,
) -> Result<(), String> {
    let (doc, p) = new_doc(&format!("Devis {}", d.numero))?;
    bandeau(&p, e, "Devis / Angebot", &d.numero, &format!("{}, le {}", e.ville, pricing::date_fr(d.date_devis)));
    let mut y = blocs_adresses(&p, e, client, 40.0);

    // tableau
    y += 4.0;
    p.rect(18.0, y - 4.5, 174.0, 7.0, c(0.93, 0.91, 0.90));
    p.text(20.0, y, 9.0, true, "Désignation / Bezeichnung");
    p.text(112.0, y, 9.0, true, "Détail");
    p.text_right(190.0, y, 9.0, true, "Montant");
    y += 8.0;
    p.text(20.0, y, 10.5, true, &format!("{} ……", calc.titre_fr));
    p.text_right(190.0, y, 10.5, true, &pricing::euros(calc.forfait));
    y += 4.5;
    p.color(c(0.35, 0.35, 0.35));
    p.text(20.0, y, 9.0, false, &calc.titre_de);
    y += 6.0;
    let nb_forfait = calc.lignes.len() - d.lignes.len();
    for l in calc.lignes.iter().take(nb_forfait) {
        p.text(24.0, y, 8.5, false, &format!("{} / {}", l.fr, l.de));
        p.text(112.0, y, 8.5, false, &l.detail);
        p.text_right(190.0, y, 8.5, false, &pricing::euros(l.montant));
        y += 4.4;
    }
    p.color(c(0.0, 0.0, 0.0));
    for l in calc.lignes.iter().skip(nb_forfait) {
        y += 2.0;
        p.text(20.0, y, 10.0, true, &l.fr);
        p.text(112.0, y, 9.0, false, &l.detail);
        p.text_right(190.0, y, 10.0, true, &pricing::euros(l.montant));
        y += 4.4;
        if !l.de.is_empty() {
            p.color(c(0.35, 0.35, 0.35));
            p.text(20.0, y, 9.0, false, &l.de);
            p.color(c(0.0, 0.0, 0.0));
            y += 4.4;
        }
    }
    y += 2.0;
    p.hline(112.0, 192.0, y, c(0.2, 0.2, 0.2));
    y += 6.0;
    p.text(112.0, y, 11.0, true, "Total / Gesamt");
    p.text_right(190.0, y, 12.0, true, &pricing::euros(calc.total));
    y += 10.0;

    // Pour / lieu / dates
    let rows: Vec<(&str, String, String)> = vec![
        ("Pour / Für", motif.map(|m| m.fr.clone()).unwrap_or_default(), motif.map(|m| m.de.clone()).unwrap_or_default()),
        ("Lieu / Platz", calc.lieu_fr.clone(), calc.lieu_de.clone()),
        ("Dates / Datum", pricing::texte_dates(d).0, pricing::texte_dates(d).1),
    ];
    for (k, fr, de) in rows {
        p.text(18.0, y, 9.5, true, k);
        let y_fr = p.para(50.0, y, 140.0, 9.5, false, &fr);
        if !de.is_empty() && de != fr {
            p.color(c(0.35, 0.35, 0.35));
            y = p.para(50.0, y_fr, 140.0, 9.0, false, &de);
            p.color(c(0.0, 0.0, 0.0));
        } else {
            y = y_fr;
        }
        y += 2.5;
    }
    if d.tapis {
        y = p.para(18.0, y, 174.0, 9.0, false, "Installation tapis de danse incluse / Installation der Tanzmatte im Lieferumfang enthalten");
        y += 2.0;
    }

    // conditions
    y += 4.0;
    p.rect(18.0, y - 4.5, 174.0, 7.0, c(0.93, 0.91, 0.90));
    p.text(20.0, y, 9.0, true, "Conditions / Bedingungen");
    y += 7.0;
    let validite = pricing::add_months(d.date_devis, r.validite_mois);
    y = p.para(
        18.0,
        y,
        174.0,
        9.0,
        false,
        &format!(
            "Devis valide {} mois (jusqu'au {}) // Angebot gültig {} Monate (bis {})",
            r.validite_mois,
            pricing::date_fr(validite),
            r.validite_mois,
            pricing::date_de(validite)
        ),
    );
    y += 1.5;
    y = p.para(
        18.0,
        y,
        174.0,
        9.0,
        true,
        &format!(
            "Un acompte (non remboursable) de {} % vous sera demandé à la signature du contrat, soit : {}",
            r.acompte_pct,
            pricing::euros(calc.acompte)
        ),
    );
    y = p.para(
        18.0,
        y,
        174.0,
        8.5,
        false,
        &format!(
            "Eine Anzahlung (nicht rückzahlbar) von {} % wird bei Vertragsunterzeichnung verlangt, d.h. : {}",
            r.acompte_pct,
            pricing::euros(calc.acompte)
        ),
    );
    y += 1.5;
    for cond in &e.conditions {
        if y > 262.0 {
            break;
        }
        y = p.para(18.0, y, 174.0, 8.5, false, cond);
        y += 1.0;
    }
    if !e.mention_tva.is_empty() {
        p.para(18.0, y + 1.0, 174.0, 8.5, true, &e.mention_tva);
    }
    pied(&p, e);
    save(doc, out)
}

#[allow(clippy::too_many_arguments)]
pub fn facture_pdf(
    out: &Path,
    e: &Entete,
    f: &Facture,
    d: &Devis,
    client: &Client,
    motif: Option<&Motif>,
    calc: &Calcul,
    deja_facture: f64,
) -> Result<(), String> {
    let (doc, p) = new_doc(&format!("Facture {}", f.numero))?;
    bandeau(&p, e, "Facture / Rechnung", &f.numero, &format!("{}, le {}", e.ville, pricing::date_fr(f.date_facture)));
    let mut y = blocs_adresses(&p, e, client, 40.0);
    y += 2.0;
    let infos = [
        ("Devis / Angebot", d.numero.clone()),
        ("Date / Datum", pricing::date_fr(f.date_facture)),
        ("Échéance / Fällig am", pricing::date_fr(f.echeance)),
        ("Objet / Betreff", format!("{} — {}", calc.titre_fr, motif.map(|m| m.fr.clone()).unwrap_or_default())),
        ("Dates / Datum", pricing::texte_dates(d).0),
    ];
    for (k, v) in infos {
        p.text(18.0, y, 9.0, true, k);
        y = p.para(62.0, y, 130.0, 9.0, false, &v);
        y += 1.0;
    }
    y += 6.0;
    p.rect(18.0, y - 4.5, 174.0, 7.0, c(0.93, 0.91, 0.90));
    p.text(20.0, y, 9.0, true, "Désignation / Bezeichnung");
    p.text_right(190.0, y, 9.0, true, "Montant");
    y += 8.0;
    match f.genre.as_str() {
        "acompte" => {
            p.text(20.0, y, 10.0, true, &format!("Acompte sur le devis N° {} ({})", d.numero, calc.titre_fr));
            p.text_right(190.0, y, 10.0, true, &pricing::euros(f.montant));
            y += 4.5;
            p.color(c(0.35, 0.35, 0.35));
            p.text(20.0, y, 9.0, false, &format!("Anzahlung auf Angebot Nr. {} — Gesamtbetrag {}", d.numero, pricing::euros(calc.total)));
            p.color(c(0.0, 0.0, 0.0));
            y += 7.0;
        }
        _ => {
            p.text(20.0, y, 10.0, true, &format!("{} ……", calc.titre_fr));
            p.text_right(190.0, y, 10.0, true, &pricing::euros(calc.forfait));
            y += 4.5;
            p.color(c(0.35, 0.35, 0.35));
            p.text(20.0, y, 9.0, false, &calc.titre_de);
            y += 5.0;
            let nb_forfait = calc.lignes.len() - d.lignes.len();
            for l in calc.lignes.iter().take(nb_forfait) {
                p.text(24.0, y, 8.5, false, &format!("{} / {} — {}", l.fr, l.de, l.detail));
                p.text_right(190.0, y, 8.5, false, &pricing::euros(l.montant));
                y += 4.2;
            }
            p.color(c(0.0, 0.0, 0.0));
            for l in calc.lignes.iter().skip(nb_forfait) {
                y += 1.5;
                p.text(20.0, y, 10.0, true, &format!("{} / {} ({})", l.fr, l.de, l.detail));
                p.text_right(190.0, y, 10.0, true, &pricing::euros(l.montant));
                y += 4.4;
            }
            y += 2.0;
            p.hline(96.0, 192.0, y, c(0.2, 0.2, 0.2));
            y += 5.5;
            p.text(96.0, y, 9.5, false, "Total du devis / Gesamtbetrag");
            p.text_right(190.0, y, 9.5, false, &pricing::euros(calc.total));
            y += 5.0;
            if deja_facture > 0.0 {
                p.text(96.0, y, 9.5, false, "Acompte(s) facturé(s) / Anzahlung");
                p.text_right(190.0, y, 9.5, false, &pricing::euros(-deja_facture));
                y += 5.0;
            }
        }
    }
    p.hline(112.0, 192.0, y, c(0.2, 0.2, 0.2));
    y += 6.5;
    p.rect(110.0, y - 5.0, 82.0, 8.0, c(ACCENT.0, ACCENT.1, ACCENT.2));
    p.color(c(1.0, 1.0, 1.0));
    p.text(112.0, y, 10.5, true, "À payer / Zu zahlen");
    p.text_right(190.0, y, 11.5, true, &pricing::euros(f.montant));
    p.color(c(0.0, 0.0, 0.0));
    y += 14.0;
    p.text(18.0, y, 9.5, true, "Règlement / Zahlung");
    y += 5.0;
    let mut pay = vec![format!(
        "Merci de régler avant le {} en indiquant le numéro {} / Bitte bis {} unter Angabe der Nummer {} überweisen.",
        pricing::date_fr(f.echeance),
        f.numero,
        pricing::date_de(f.echeance),
        f.numero
    )];
    if !e.banque.is_empty() {
        pay.push(format!("Banque / Bank : {}", e.banque));
    }
    if !e.iban.is_empty() {
        pay.push(format!("IBAN : {}", e.iban));
    }
    if !e.bic.is_empty() {
        pay.push(format!("BIC : {}", e.bic));
    }
    for l in pay {
        y = p.para(18.0, y, 174.0, 9.0, false, &l);
        y += 0.5;
    }
    if f.statut == "payee" {
        y += 4.0;
        p.color(c(0.1, 0.5, 0.2));
        p.text(18.0, y, 11.0, true, &format!(
            "PAYÉE / BEZAHLT {}",
            f.date_paiement.map(pricing::date_fr).unwrap_or_default()
        ));
        p.color(c(0.0, 0.0, 0.0));
        y += 4.0;
    }
    if !e.mention_tva.is_empty() {
        p.para(18.0, y + 6.0, 174.0, 8.5, true, &e.mention_tva);
    }
    pied(&p, e);
    save(doc, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Db, Ligne};
    #[test]
    fn devis_et_facture() {
        let db = Db::memory().unwrap();
        let tarifs = db.tarifs().unwrap();
        let motifs = db.motifs().unwrap();
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let mut d = Devis::nouveau(today);
        d.client_id = 81;
        d.numero = pricing::numero_devis(1, today, 81);
        d.studio = 3.0;
        d.reunion = 1.0;
        d.tapis = true;
        d.technicien = 1;
        d.remise = 2;
        d.motif_code = Some(104);
        d.jours = vec![today + chrono::Duration::days(20), today + chrono::Duration::days(21), today + chrono::Duration::days(22)];
        d.repetitions = vec![today + chrono::Duration::days(19)];
        d.lignes.push(Ligne { id: 0, fr: "Chambre".into(), de: "Zimmer".into(), quantite: 4.0, prix_unitaire: 70.0 });
        let r = Regles::default();
        let c = pricing::calcule(&d, &tarifs, &r);
        // 3000 + 250 + 200 + 240 - 200 = 3490 ; + 280 = 3770
        assert_eq!(c.forfait, 3490.0);
        assert_eq!(c.total, 3770.0);
        assert_eq!(c.acompte, 942.5);
        // logo d'essai : un dégradé avec transparence
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shots");
        std::fs::create_dir_all(&dir).unwrap();
        let chemin_logo = dir.join("logo-test.png");
        image_crate::RgbaImage::from_fn(240, 120, |x, y| image_crate::Rgba([140, (y * 2) as u8, (x / 2) as u8, if x < 20 { 0 } else { 255 }]))
            .save(&chemin_logo)
            .unwrap();
        let logo_test = Some(chemin_logo);
        let client = Client { id: 81, nom: "Compagnie Exemple".into(), contact: "Claire Martin".into(), adresse: "Hauptstrasse 12".into(), code_postal: "1090".into(), ville: "Wien".into(), pays: "AT".into(), email: "contact@example.org".into(), ..Default::default() };
        let e = Entete {
            etablissement: "Établissement Exemple".into(),
            logo: logo_test.clone(),
            logo2: logo_test,
            expediteur: vec!["Expéditeur ligne 1".into(), "Ligne 2".into()],
            pied: vec!["Pied de page — adresse".into()],
            conditions: vec!["Le forfait inclut le nettoyage. // In der Pauschale sind die Reinigungsdienste inkludiert.".into()],
            mention_tva: "Non assujetti à la TVA. // Umsatzsteuerfrei.".into(),
            iban: "AT00 0000 0000 0000 0000".into(),
            bic: "XXXXATWW".into(),
            banque: "Banque Exemple".into(),
            ville: "Vienne".into(),
        };
        let m = motifs.iter().find(|m| m.code == 104);
        devis_pdf(&dir.join("devis-test.pdf"), &e, &d, &client, m, &c, &r).unwrap();
        let f = Facture { id: 1, numero: "2026000001".into(), devis_id: 1, genre: "solde".into(), date_facture: today, echeance: today + chrono::Duration::days(30), montant: c.total - c.acompte, statut: "emise".into(), date_paiement: None, notes: String::new(), docx: None, pdf: None };
        facture_pdf(&dir.join("facture-test.pdf"), &e, &f, &d, &client, m, &c, c.acompte).unwrap();
    }
}

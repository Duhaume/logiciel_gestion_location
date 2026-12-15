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
    /// Image de la signature (champ {Signature_Image} des conventions et certificats).
    pub signature: Option<std::path::PathBuf>,
    /// Hauteur de la signature en mm.
    pub signature_hauteur: f32,
    pub expediteur: Vec<String>,
    pub pied: Vec<String>,
    pub conditions: Vec<String>,
    pub mention_tva: String,
    pub iban: String,
    pub bic: String,
    pub banque: String,
    /// Titulaire du compte bancaire.
    pub titulaire: String,
    pub ville: String,
    /// Mise en page (Paramètres → Mise en page des documents).
    pub trame: Trame,
}

/// Trame de mise en page des devis et factures, modifiable depuis le navigateur.
#[derive(Clone, Debug)]
pub struct Trame {
    pub couleur: (f32, f32, f32),
    pub fond_titres: (f32, f32, f32),
    pub bandeau: bool,
    pub logo_droite: bool,
    /// Second logo en haut, à côté du premier (sinon en pied de page).
    pub logo2_haut: bool,
    pub logo_hauteur: f32,
    pub nom_etab: bool,
    pub echelle: f32,
    pub titre_devis: String,
    pub titre_facture: String,
    pub libelle_expediteur: String,
    pub libelle_destinataire: String,
    pub intro_facture: String,
    pub texte_reglement: String,
    pub conclusion_facture: String,
    pub banque: bool,
    pub tva: bool,
    pub pied: bool,
    /// Texte justifié dans les documents en Markdown (convention, certificats, factures texte).
    pub justifie: bool,
    /// En-tête centré : logo à gauche, second logo à droite, titre centré dessous.
    pub entete_centre: bool,
}

/// Réglages de la trame : (clé, valeur par défaut). Les clés sont enregistrées dans les paramètres.
pub const TRAME_CLES: [(&str, &str); 20] = [
    ("trame_couleur", "#8c1f29"),
    ("trame_fond_titres", "#ede8e6"),
    ("trame_bandeau", "1"),
    ("trame_logo_droite", "0"),
    ("trame_logo2_haut", "0"),
    ("trame_logo_hauteur", "16"),
    ("trame_nom_etab", "1"),
    ("trame_echelle", "100"),
    ("trame_titre_devis", "Devis / Angebot"),
    ("trame_titre_facture", "Facture / Rechnung"),
    ("trame_libelle_expediteur", "EXPÉDITEUR / ABSENDER"),
    ("trame_libelle_destinataire", "DESTINATAIRE / EMPFÄNGER"),
    ("trame_intro_facture", ""),
    (
        "trame_texte_reglement",
        "Merci de régler avant le {echeance} en indiquant le numéro {numero} / Bitte bis {echeance_de} unter Angabe der Nummer {numero} überweisen.",
    ),
    ("trame_conclusion_facture", ""),
    ("trame_banque", "1"),
    ("trame_tva", "1"),
    ("trame_pied", "1"),
    ("trame_justifie", "0"),
    ("trame_entete_centre", "0"),
];

/// Couleur « #rrggbb » en composantes 0–1.
pub fn couleur(hex: &str) -> Option<(f32, f32, f32)> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(|x| x as f32 / 255.0);
    Some((v(0)?, v(2)?, v(4)?))
}

impl Trame {
    /// Trame lue depuis les paramètres (valeur absente ou invalide : valeur par défaut).
    pub fn depuis(get: impl Fn(&str) -> Option<String>) -> Trame {
        let val = |k: &str| {
            let d = TRAME_CLES.iter().find(|(c, _)| *c == k).map(|(_, d)| d.to_string()).unwrap_or_default();
            get(k).unwrap_or(d)
        };
        let oui = |k: &str| val(k).trim() == "1";
        let nombre = |k: &str, min: f32, max: f32, d: f32| val(k).replace(',', ".").trim().parse::<f32>().ok().filter(|x| x.is_finite()).map(|x| x.clamp(min, max)).unwrap_or(d);
        Trame {
            couleur: couleur(&val("trame_couleur")).unwrap_or((0.55, 0.12, 0.16)),
            fond_titres: couleur(&val("trame_fond_titres")).unwrap_or((0.93, 0.91, 0.90)),
            bandeau: oui("trame_bandeau"),
            logo_droite: oui("trame_logo_droite"),
            logo2_haut: oui("trame_logo2_haut"),
            logo_hauteur: nombre("trame_logo_hauteur", 8.0, 30.0, 16.0),
            nom_etab: oui("trame_nom_etab"),
            echelle: nombre("trame_echelle", 85.0, 115.0, 100.0) / 100.0,
            titre_devis: val("trame_titre_devis"),
            titre_facture: val("trame_titre_facture"),
            libelle_expediteur: val("trame_libelle_expediteur"),
            libelle_destinataire: val("trame_libelle_destinataire"),
            intro_facture: val("trame_intro_facture"),
            texte_reglement: val("trame_texte_reglement"),
            conclusion_facture: val("trame_conclusion_facture"),
            banque: oui("trame_banque"),
            tva: oui("trame_tva"),
            pied: oui("trame_pied"),
            justifie: oui("trame_justifie"),
            entete_centre: oui("trame_entete_centre"),
        }
    }
}

impl Default for Trame {
    fn default() -> Self {
        Trame::depuis(|_| None)
    }
}

const H: f32 = 297.0;

struct P {
    layer: PdfLayerReference,
    font: IndirectFontRef,
    bold: IndirectFontRef,
    /// Taille des textes (1 = normale), réglée dans la trame.
    echelle: f32,
}

fn c(r: f32, g: f32, b: f32) -> Color {
    Color::Rgb(Rgb::new(r, g, b, None))
}

impl P {
    fn text(&self, x: f32, y: f32, size: f32, bold: bool, s: &str) {
        self.layer.use_text(s, size * self.echelle, Mm(x), Mm(H - y), if bold { &self.bold } else { &self.font });
    }
    fn width(&self, size: f32, bold: bool, s: &str) -> f32 {
        largeur(size * self.echelle, bold, s)
    }
    fn text_center(&self, xc: f32, y: f32, size: f32, bold: bool, s: &str) {
        self.text(xc - self.width(size, bold, s) / 2.0, y, size, bold, s);
    }
    fn text_right(&self, xr: f32, y: f32, size: f32, bold: bool, s: &str) {
        self.text(xr - self.width(size, bold, s), y, size, bold, s);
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
        for line in wrap(s, width_mm, size * self.echelle, bold) {
            self.text(x, y, size, bold, &line);
            y += size * self.echelle * 0.3528 * 1.35;
        }
        y
    }
}

/// Largeur exacte d'un texte en mm (métriques de la police DejaVu embarquée).
pub fn largeur(size_pt: f32, bold: bool, s: &str) -> f32 {
    use std::sync::OnceLock;
    static NORMALE: OnceLock<Option<ttf_parser::Face<'static>>> = OnceLock::new();
    static GRASSE: OnceLock<Option<ttf_parser::Face<'static>>> = OnceLock::new();
    let face = if bold { GRASSE.get_or_init(|| ttf_parser::Face::parse(FONT_BOLD, 0).ok()) } else { NORMALE.get_or_init(|| ttf_parser::Face::parse(FONT, 0).ok()) };
    match face {
        Some(f) => {
            let em = f.units_per_em() as f32;
            let unites: f32 = s
                .chars()
                .map(|ch| f.glyph_index(ch).and_then(|g| f.glyph_hor_advance(g)).map(|a| a as f32).unwrap_or(em * 0.6))
                .sum();
            unites / em * size_pt * 0.3528
        }
        None => s.chars().count() as f32 * size_pt * if bold { 0.66 } else { 0.58 } * 0.3528,
    }
}

/// Découpe un texte en lignes qui tiennent dans `largeur_mm`.
fn wrap(s: &str, largeur_mm: f32, size_pt: f32, bold: bool) -> Vec<String> {
    let mut lines = vec![];
    let mut cur = String::new();
    for w in s.split(' ').filter(|w| !w.is_empty()) {
        let essai = if cur.is_empty() { w.to_string() } else { format!("{cur} {w}") };
        if !cur.is_empty() && largeur(size_pt, bold, &essai) > largeur_mm {
            lines.push(std::mem::replace(&mut cur, w.to_string()));
        } else {
            cur = essai;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

fn new_doc(title: &str, t: &Trame) -> Result<(PdfDocumentReference, P), String> {
    let (doc, page, layer) = PdfDocument::new(title, Mm(210.0), Mm(H), "Calque 1");
    let font = doc.add_external_font_with_subsetting(FONT, true).map_err(|e| e.to_string())?;
    let bold = doc.add_external_font_with_subsetting(FONT_BOLD, true).map_err(|e| e.to_string())?;
    let layer = doc.get_page(page).get_layer(layer);
    Ok((doc, P { layer, font, bold, echelle: t.echelle }))
}

fn save(doc: PdfDocumentReference, out: &Path) -> Result<(), String> {
    if let Some(p) = out.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let f = std::fs::File::create(out).map_err(|e| format!("Impossible d'écrire {} : {e}", out.display()))?;
    doc.save(&mut BufWriter::new(f)).map_err(|e| e.to_string())
}

fn rgb(t: (f32, f32, f32)) -> Color {
    c(t.0, t.1, t.2)
}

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

/// En-tête du document. Renvoie le décalage vertical (mm) à ajouter au contenu qui suit.
/// `date_obligatoire` : le lieu et la date restent en haut même en en-tête centré (devis : seule date du document).
fn bandeau(p: &P, e: &Entete, titre: &str, numero: &str, date_txt: &str, date_obligatoire: bool) -> f32 {
    let t = &e.trame;
    if t.bandeau {
        p.rect(0.0, 0.0, 210.0, 8.0, rgb(t.couleur));
    }
    let titre_complet = format!("{titre} N° {numero}");
    if t.entete_centre {
        return bandeau_centre(p, e, &titre_complet, if date_obligatoire { Some(date_txt) } else { None });
    }
    let droite = t.logo_droite;
    // place libre pour les logos et le nom, du côté opposé au titre du document
    let zone = (174.0 - p.width(12.0, true, &titre_complet).max(p.width(9.0, false, date_txt)) - 8.0).max(30.0);
    let logos: Vec<&Path> = [e.logo.as_deref(), if t.logo2_haut { e.logo2.as_deref() } else { None }].into_iter().flatten().collect();
    let max_w = if logos.len() > 1 { ((zone - 5.0) / 2.0).min(t.logo_hauteur * 2.8) } else { zone.min(t.logo_hauteur * 2.8) };
    let mut x = if droite { 192.0 } else { 18.0 };
    let deux_logos = logos.len() > 1;
    let mut h_logos: f32 = 0.0;
    for l in logos {
        if let Some((w, h)) = place_logo(p, l, x, 11.0, max_w, t.logo_hauteur, droite) {
            h_logos = h_logos.max(h);
            x = if droite { x - w - 5.0 } else { x + w + 5.0 };
        }
    }
    let nom = e.etablissement.to_uppercase();
    let un_pt = p.width(1.0, true, &nom).max(0.1);
    if h_logos > 0.0 {
        // avec un logo : le nom peut passer dessous ; avec deux logos, les logos suffisent
        if t.nom_etab && !deux_logos {
            let taille = (zone / un_pt).clamp(6.0, 11.0);
            let y = 11.0 + h_logos + 4.5;
            if droite { p.text_right(192.0, y, taille, true, &nom) } else { p.text(18.0, y, taille, true, &nom) }
        }
    } else {
        // sans logo : un repère graphique neutre
        let x0 = if droite { 182.0 } else { 18.0 };
        p.rect(x0, 16.0, 10.0, 10.0, rgb(t.couleur));
        p.rect(x0 + 3.0, 19.0, 4.0, 4.0, c(1.0, 1.0, 1.0));
        if t.nom_etab {
            let taille = ((zone - 14.0) / un_pt).clamp(6.0, 16.0);
            if droite { p.text_right(178.0, 23.5, taille, true, &nom) } else { p.text(32.0, 23.5, taille, true, &nom) }
        }
    }
    let x_texte = if droite { 18.0 } else { 192.0 };
    p.color(c(0.35, 0.35, 0.35));
    if droite {
        p.text(x_texte, 18.0, 9.0, false, date_txt);
        p.color(c(0.0, 0.0, 0.0));
        p.text(x_texte, 25.0, 12.0, true, &titre_complet);
    } else {
        p.text_right(x_texte, 18.0, 9.0, false, date_txt);
        p.color(c(0.0, 0.0, 0.0));
        p.text_right(x_texte, 25.0, 12.0, true, &titre_complet);
    }
    0.0
}

/// En-tête centré : premier logo à gauche, second logo à droite, titre centré dessous (sans lieu ni date).
fn bandeau_centre(p: &P, e: &Entete, titre_complet: &str, date_txt: Option<&str>) -> f32 {
    let t = &e.trame;
    let max_w = (174.0_f32 / 2.0 - 10.0).min(t.logo_hauteur * 3.5);
    let mut h_logos: f32 = 0.0;
    if let Some(l) = e.logo.as_deref() {
        if let Some((_, h)) = place_logo(p, l, 18.0, 11.0, max_w, t.logo_hauteur, false) {
            h_logos = h_logos.max(h);
        }
    }
    if let Some(l) = e.logo2.as_deref() {
        if let Some((_, h)) = place_logo(p, l, 192.0, 11.0, max_w, t.logo_hauteur, true) {
            h_logos = h_logos.max(h);
        }
    }
    let mut y = 11.0 + h_logos.max(6.0) + 8.0;
    if h_logos <= 0.0 && t.nom_etab {
        p.text_center(105.0, 18.0, 14.0, true, &e.etablissement.to_uppercase());
        y = 28.0;
    }
    p.text_center(105.0, y, 13.0, true, titre_complet);
    // lieu et date : en bas du document (« Fait à …, le … »), sauf pour le devis
    if let Some(dt) = date_txt {
        p.color(c(0.35, 0.35, 0.35));
        p.text_center(105.0, y + 5.5, 9.0, false, dt);
        p.color(c(0.0, 0.0, 0.0));
        y += 5.5;
    }
    // la mise en page classique finit vers 30 mm
    (y - 27.0).max(0.0)
}

fn blocs_adresses(p: &P, e: &Entete, client: &Client, y: f32) -> f32 {
    p.color(c(0.45, 0.45, 0.45));
    p.text(18.0, y, 8.0, true, &e.trame.libelle_expediteur);
    p.text(112.0, y, 8.0, true, &e.trame.libelle_destinataire);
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
    if !e.trame.pied {
        return;
    }
    p.hline(18.0, 192.0, 272.0, c(0.75, 0.75, 0.75));
    // logo secondaire (tutelle, partenaire…) en bas à droite, s'il n'est pas déjà en haut
    if let Some(l) = e.logo2.as_deref().filter(|_| !(e.trame.logo2_haut || e.trame.entete_centre)) {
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
    let (doc, p) = new_doc(&format!("Devis {}", d.numero), &e.trame)?;
    let fond = rgb(e.trame.fond_titres);
    let dy = bandeau(&p, e, &e.trame.titre_devis, &d.numero, &format!("{}, le {}", e.ville, pricing::date_fr(d.date_devis)), true);
    let mut y = blocs_adresses(&p, e, client, 40.0 + dy);

    // tableau
    y += 4.0;
    p.rect(18.0, y - 4.5, 174.0, 7.0, fond.clone());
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
    p.rect(18.0, y - 4.5, 174.0, 7.0, fond);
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
    if e.trame.tva && !e.mention_tva.is_empty() {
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
    let t = &e.trame;
    let (doc, p) = new_doc(&format!("Facture {}", f.numero), t)?;
    let dy = bandeau(&p, e, &t.titre_facture, &f.numero, &format!("{}, le {}", e.ville, pricing::date_fr(f.date_facture)), false);
    let mut y = blocs_adresses(&p, e, client, 40.0 + dy);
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
    if !t.intro_facture.trim().is_empty() {
        y += 3.0;
        for l in t.intro_facture.lines().filter(|l| !l.trim().is_empty()) {
            y = p.para(18.0, y, 174.0, 9.0, false, l.trim());
        }
    }
    y = tableau_facture(&p, e, f, d, calc, deja_facture, y);
    y += 14.0;
    p.text(18.0, y, 9.5, true, "Règlement / Zahlung");
    y += 5.0;
    let mut pay = vec![t
        .texte_reglement
        .replace("{echeance_de}", &pricing::date_de(f.echeance))
        .replace("{echeance}", &pricing::date_fr(f.echeance))
        .replace("{numero}", &f.numero)
        .replace("{montant}", &pricing::euros(f.montant))];
    if t.banque {
        if !e.titulaire.is_empty() {
            pay.push(format!("Titulaire / Kontoinhaber : {}", e.titulaire));
        }
        if !e.banque.is_empty() {
            pay.push(format!("Banque / Bank : {}", e.banque));
        }
        if !e.iban.is_empty() {
            pay.push(format!("IBAN : {}", e.iban));
        }
        if !e.bic.is_empty() {
            pay.push(format!("BIC : {}", e.bic));
        }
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
    if t.tva && !e.mention_tva.is_empty() {
        y = p.para(18.0, y + 6.0, 174.0, 8.5, true, &e.mention_tva);
    }
    if !t.conclusion_facture.trim().is_empty() {
        y += 6.0;
        for l in t.conclusion_facture.lines().filter(|l| !l.trim().is_empty()) {
            if y > 266.0 {
                break;
            }
            y = p.para(18.0, y, 174.0, 9.0, false, l.trim());
        }
    }
    pied(&p, e);
    save(doc, out)
}

/// Tableau des lignes d'une facture (désignation, montants, total) et cadre « À payer », à partir de `y`.
/// Renvoie la position sous le cadre.
fn tableau_facture(p: &P, e: &Entete, f: &Facture, d: &Devis, calc: &Calcul, deja_facture: f64, y0: f32) -> f32 {
    let t = &e.trame;
    let mut y = y0;
    y += 6.0;
    p.rect(18.0, y - 4.5, 174.0, 7.0, rgb(t.fond_titres));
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
    p.rect(110.0, y - 5.0, 82.0, 8.0, rgb(t.couleur));
    p.color(c(1.0, 1.0, 1.0));
    p.text(112.0, y, 10.5, true, "À payer / Zu zahlen");
    p.text_right(190.0, y, 11.5, true, &pricing::euros(f.montant));
    p.color(c(0.0, 0.0, 0.0));
    y
}

/// Hauteur approximative du tableau d'une facture (pour ne pas le couper en bas de page).
fn hauteur_tableau_facture(f: &Facture, d: &Devis, calc: &Calcul) -> f32 {
    if f.genre == "acompte" {
        40.0
    } else {
        let nb_forfait = calc.lignes.len().saturating_sub(d.lignes.len());
        45.0 + nb_forfait as f32 * 4.2 + d.lignes.len() as f32 * 5.9
    }
}

/// Facture en texte (Markdown) : en-tête, adresses, puis le texte ; {Tableau_Facture} place le tableau des lignes.
#[allow(clippy::too_many_arguments)]
pub fn facture_md_pdf(out: &Path, e: &Entete, f: &Facture, d: &Devis, client: &Client, calc: &Calcul, deja_facture: f64, blocs: &[Bloc]) -> Result<(), String> {
    let titre = e.trame.titre_facture.clone();
    let h = hauteur_tableau_facture(f, d, calc);
    let dessine = |p: &P, y: f32| -> f32 {
        let mut y = tableau_facture(p, e, f, d, calc, deja_facture, y + 2.0);
        if f.statut == "payee" {
            y += 8.0;
            p.color(c(0.1, 0.5, 0.2));
            p.text(18.0, y, 11.0, true, &format!("PAYÉE / BEZAHLT {}", f.date_paiement.map(pricing::date_fr).unwrap_or_default()));
            p.color(c(0.0, 0.0, 0.0));
        }
        y + 6.0
    };
    document_md(out, e, &titre, &f.numero, f.date_facture, client, blocs, true, Some((&dessine, h)))
}

// ================================================================== convention (texte Markdown)

use crate::convention::{Bloc, Morceau};


/// Paragraphe ou cellule réduit au champ {Signature_Image}.
fn est_signature(m: &[Morceau]) -> bool {
    est_marque(m, crate::convention::MARQUE_SIGNATURE)
}

fn est_marque(m: &[Morceau], marque: &str) -> bool {
    let t: String = m.iter().map(|x| x.texte.as_str()).collect();
    t.trim() == marque
}

/// Bas de la zone de texte (au-dessus du pied de page).
fn bas_de_page(e: &Entete) -> f32 {
    if e.trame.pied { 266.0 } else { 282.0 }
}

struct Pages<'a> {
    doc: PdfDocumentReference,
    p: P,
    e: &'a Entete,
    y: f32,
    n: usize,
}

impl Pages<'_> {
    fn numero_page(&self) {
        self.p.color(c(0.5, 0.5, 0.5));
        self.p.text_right(192.0, 291.0, 7.5, false, &format!("{}", self.n));
        self.p.color(c(0.0, 0.0, 0.0));
    }
    fn nouvelle(&mut self) {
        pied(&self.p, self.e);
        self.numero_page();
        let (pg, ly) = self.doc.add_page(Mm(210.0), Mm(H), "Calque 1");
        self.p.layer = self.doc.get_page(pg).get_layer(ly);
        self.n += 1;
        if self.e.trame.bandeau {
            self.p.rect(0.0, 0.0, 210.0, 3.0, rgb(self.e.trame.couleur));
        }
        self.y = 18.0;
    }
    /// Passe à la page suivante si `h` mm ne tiennent plus.
    fn place(&mut self, h: f32) {
        if self.y + h > bas_de_page(self.e) {
            self.nouvelle();
        }
    }
}

/// Mots d'un texte enrichi, rangés en lignes : (texte, gras, décalage x en mm).
fn lignes_riches(p: &P, morceaux: &[Morceau], largeur_mm: f32, size: f32, gras_force: bool) -> Vec<Vec<(String, bool, f32)>> {
    // jetons : (mot, gras, espace avant)
    let mut jetons: Vec<(String, bool, bool)> = vec![];
    let mut espace = false;
    for m in morceaux {
        let gras = m.gras || gras_force;
        let mut mot = String::new();
        for ch in m.texte.chars() {
            if ch.is_whitespace() {
                if !mot.is_empty() {
                    jetons.push((std::mem::take(&mut mot), gras, espace));
                }
                espace = true;
            } else {
                mot.push(ch);
            }
        }
        if !mot.is_empty() {
            jetons.push((mot, gras, espace));
            espace = false;
        }
    }
    let blanc = p.width(size, false, " ");
    let mut lignes: Vec<Vec<(String, bool, f32)>> = vec![];
    let mut cur: Vec<(String, bool, f32)> = vec![];
    // pour chaque mot de la ligne en cours : précédé d'un blanc ?
    let mut blancs: Vec<bool> = vec![];
    let mut x = 0.0;
    for (mot, gras, esp) in jetons {
        let w = p.width(size, gras, &mot);
        let avant = if esp && !cur.is_empty() { blanc } else { 0.0 };
        if !cur.is_empty() && x + avant + w > largeur_mm {
            // un morceau collé (ponctuation après du **gras**) part à la ligne avec le mot qui le précède
            let debut_groupe = if esp { cur.len() } else { blancs.iter().rposition(|b| *b).unwrap_or(0) };
            let mut suite: Vec<(String, bool, f32)> = if debut_groupe > 0 { cur.split_off(debut_groupe) } else { vec![] };
            blancs.truncate(cur.len());
            lignes.push(std::mem::take(&mut cur));
            blancs.clear();
            x = 0.0;
            for (m, g, _) in suite.drain(..) {
                let wm = p.width(size, g, &m);
                cur.push((m, g, x));
                blancs.push(false);
                x += wm;
            }
            cur.push((mot, gras, x));
            blancs.push(false);
            x += w;
        } else {
            blancs.push(esp && !cur.is_empty());
            x += avant;
            cur.push((mot, gras, x));
            x += w;
        }
    }
    if !cur.is_empty() {
        lignes.push(cur);
    }
    lignes
}

fn hauteur_ligne(p: &P, size: f32) -> f32 {
    size * p.echelle * 0.3528 * 1.4
}

/// Écrit un texte enrichi sur une ou plusieurs lignes (et pages) ; renvoie la hauteur utilisée sur la dernière page.
fn ecrit_riche(pg: &mut Pages, x: f32, largeur: f32, size: f32, morceaux: &[Morceau], gras: bool) {
    ecrit_riche_aligne(pg, x, largeur, size, morceaux, gras, false)
}

/// Comme `ecrit_riche` ; `justifie` : les lignes (sauf la dernière du paragraphe) occupent toute la largeur.
#[allow(clippy::too_many_arguments)]
fn ecrit_riche_aligne(pg: &mut Pages, x: f32, largeur: f32, size: f32, morceaux: &[Morceau], gras: bool, justifie: bool) {
    let h = hauteur_ligne(&pg.p, size);
    let lignes = lignes_riches(&pg.p, morceaux, largeur, size, gras);
    let n = lignes.len();
    for (i, ligne) in lignes.into_iter().enumerate() {
        pg.place(h);
        let decalages = if justifie && i + 1 < n { justification(&pg.p, &ligne, largeur, size) } else { vec![0.0; ligne.len()] };
        for ((mot, b, dx), plus) in ligne.iter().zip(decalages) {
            pg.p.text(x + dx + plus, pg.y + h * 0.72, size, *b, mot);
        }
        pg.y += h;
    }
}

/// Décalage de chaque mot pour justifier une ligne : l'espace restant est réparti entre les mots séparés par un blanc.
fn justification(p: &P, ligne: &[(String, bool, f32)], largeur: f32, size: f32) -> Vec<f32> {
    let fins: Vec<f32> = ligne.iter().map(|(m, b, dx)| dx + p.width(size, *b, m)).collect();
    // mots précédés d'un blanc (pas les morceaux collés, ex. « **gras**, »)
    let blanc: Vec<bool> = (0..ligne.len()).map(|i| i > 0 && ligne[i].2 > fins[i - 1] + 0.05).collect();
    let nb = blanc.iter().filter(|b| **b).count();
    let reste = largeur - fins.last().copied().unwrap_or(largeur);
    // pas de justification pour une ligne très courte (évite les grands trous)
    if nb == 0 || reste <= 0.0 || reste > largeur * 0.35 {
        return vec![0.0; ligne.len()];
    }
    let pas = reste / nb as f32;
    let mut cumul = 0.0;
    blanc.iter().map(|b| { if *b { cumul += pas; } cumul }).collect()
}

/// Convention mise en page avec la trame : en-tête, blocs adresse (option), texte Markdown, pied de page.
#[allow(clippy::too_many_arguments)]
pub fn convention_pdf(out: &Path, e: &Entete, titre: &str, numero: &str, jour: chrono::NaiveDate, client: &Client, blocs: &[Bloc], adresses: bool) -> Result<(), String> {
    document_md(out, e, titre, numero, jour, client, blocs, adresses, None)
}

/// Bloc dessiné par l'appelant (tableau d'une facture) : fonction (page, y) → y, et sa hauteur estimée.
type Special<'a> = Option<(&'a dyn Fn(&P, f32) -> f32, f32)>;

#[allow(clippy::too_many_arguments)]
fn document_md(out: &Path, e: &Entete, titre: &str, numero: &str, jour: chrono::NaiveDate, client: &Client, blocs: &[Bloc], adresses: bool, special: Special) -> Result<(), String> {
    let t = &e.trame;
    // hauteur de l'image de signature (mm), réglable dans Paramètres
    #[allow(non_snake_case)]
    let HAUT_SIGNATURE: f32 = e.signature_hauteur;
    let (doc, p) = new_doc(&format!("{titre} {numero}"), t)?;
    let dy = bandeau(&p, e, titre, numero, &format!("{}, le {}", e.ville, pricing::date_fr(jour)), false);
    let y = if adresses { blocs_adresses(&p, e, client, 44.0 + dy) + 6.0 } else { 46.0 + dy };
    let mut pg = Pages { doc, p, e, y, n: 1 };
    let (x0, largeur) = (18.0, 174.0);
    let mut precedent_titre = false;
    let mut precedent_puce = false;
    let mut justifie = t.justifie;
    for b in blocs {
        if let Bloc::Justifie(j) = b {
            justifie = *j;
            continue;
        }
        if precedent_puce && !matches!(b, Bloc::Puce(..)) {
            pg.y += 2.0;
        }
        precedent_puce = matches!(b, Bloc::Puce(..));
        match b {
            Bloc::Titre(n, m) => {
                let size = match n { 1 => 14.0, 2 => 11.5, _ => 10.5 };
                // un titre ne reste pas seul en bas de page
                pg.place(hauteur_ligne(&pg.p, size) * 2.0 + 12.0);
                if !precedent_titre { pg.y += if *n == 1 { 3.0 } else { 2.5 }; }
                if *n != 2 { pg.p.color(rgb(t.couleur)); }
                ecrit_riche(&mut pg, x0, largeur, size, m, true);
                pg.p.color(c(0.0, 0.0, 0.0));
                pg.y += 1.5;
                precedent_titre = true;
                continue;
            }
            Bloc::Para(m) if est_marque(m, crate::convention::MARQUE_TABLEAU) => {
                if let Some((dessine, h)) = special {
                    pg.place(h);
                    pg.y = dessine(&pg.p, pg.y);
                }
            }
            Bloc::Para(m) if est_signature(m) => {
                pg.place(HAUT_SIGNATURE + 2.0);
                if let Some(s) = &e.signature {
                    place_logo(&pg.p, s, x0, pg.y, 120.0, HAUT_SIGNATURE, false);
                }
                pg.y += HAUT_SIGNATURE + 2.0;
            }
            Bloc::Para(m) => {
                ecrit_riche_aligne(&mut pg, x0, largeur, 9.5, m, false, justifie);
                pg.y += 2.2;
            }
            Bloc::Puce(marque, m) => {
                let h = hauteur_ligne(&pg.p, 9.5);
                pg.place(h);
                pg.p.text(x0 + 1.0, pg.y + h * 0.72, 9.5, false, marque);
                ecrit_riche_aligne(&mut pg, x0 + 7.0, largeur - 7.0, 9.5, m, false, justifie);
                pg.y += 1.0;
            }
            Bloc::Citation(m) => {
                let debut = pg.y;
                pg.p.color(c(0.35, 0.35, 0.35));
                ecrit_riche_aligne(&mut pg, x0 + 6.0, largeur - 6.0, 9.5, m, false, justifie);
                pg.p.color(c(0.0, 0.0, 0.0));
                if pg.y > debut {
                    pg.p.rect(x0 + 1.0, debut + 0.8, 1.0, pg.y - debut - 0.8, rgb(t.couleur));
                }
                pg.y += 2.2;
            }
            Bloc::Tableau { lignes, entete } => {
                let n = lignes.iter().map(|l| l.len()).max().unwrap_or(1).max(1);
                let col = largeur / n as f32;
                let size = 9.0;
                let h = hauteur_ligne(&pg.p, size);
                pg.y += 1.0;
                // un tableau qui tient sur une page n'est pas coupé (ex. signatures)
                let total: f32 = lignes
                    .iter()
                    .enumerate()
                    .map(|(i, rang)| {
                        let gras = *entete && i == 0;
                        let nb = rang.iter().map(|m| lignes_riches(&pg.p, m, col - 4.0, size, gras).len()).max().unwrap_or(0).max(1);
                        let sig = if rang.iter().any(|m| est_signature(m)) { HAUT_SIGNATURE + 2.4 } else { 0.0 };
                        (nb as f32 * h + 2.4).max(sig)
                    })
                    .sum();
                if total <= bas_de_page(e) - 18.0 {
                    pg.place(total);
                }
                for (i, rang) in lignes.iter().enumerate() {
                    let gras = *entete && i == 0;
                    let sig: Vec<bool> = (0..n).map(|k| rang.get(k).map(|m| est_signature(m)).unwrap_or(false)).collect();
                    let cellules: Vec<Vec<Vec<(String, bool, f32)>>> = (0..n)
                        .map(|k| if sig[k] { vec![] } else { rang.get(k).map(|m| lignes_riches(&pg.p, m, col - 4.0, size, gras)).unwrap_or_default() })
                        .collect();
                    let nb = cellules.iter().map(|c| c.len()).max().unwrap_or(0).max(1);
                    let haut = (nb as f32 * h + 2.4).max(if sig.contains(&true) { HAUT_SIGNATURE + 2.4 } else { 0.0 });
                    pg.place(haut);
                    if gras {
                        pg.p.rect(x0, pg.y, largeur, haut, rgb(t.fond_titres));
                    }
                    if let Some(s) = &e.signature {
                        for k in (0..n).filter(|&k| sig[k]) {
                            place_logo(&pg.p, s, x0 + k as f32 * col + 2.0, pg.y + 1.2, col - 4.0, HAUT_SIGNATURE, false);
                        }
                    }
                    for (k, cel) in cellules.iter().enumerate() {
                        for (j, ligne) in cel.iter().enumerate() {
                            for (mot, b, dx) in ligne {
                                pg.p.text(x0 + k as f32 * col + 2.0 + dx, pg.y + 1.2 + j as f32 * h + h * 0.72, size, *b, mot);
                            }
                        }
                    }
                    pg.y += haut;
                    pg.p.hline(x0, x0 + largeur, pg.y, c(0.85, 0.83, 0.82));
                }
                pg.y += 3.0;
            }
            Bloc::Ligne => {
                pg.place(6.0);
                pg.p.hline(x0, x0 + largeur, pg.y + 2.0, c(0.75, 0.75, 0.75));
                pg.y += 5.0;
            }
            Bloc::SautPage => pg.nouvelle(),
            Bloc::Justifie(_) => {}
            Bloc::Espace => {
                pg.y += hauteur_ligne(&pg.p, 9.5);
                if pg.y > bas_de_page(e) {
                    pg.nouvelle();
                }
            }
        }
        precedent_titre = false;
    }
    pied(&pg.p, e);
    if pg.n > 1 {
        pg.numero_page();
    }
    save(pg.doc, out)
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
            signature: None,
            signature_hauteur: 16.0,
            expediteur: vec!["Expéditeur ligne 1".into(), "Ligne 2".into()],
            pied: vec!["Pied de page — adresse".into()],
            conditions: vec!["Le forfait inclut le nettoyage. // In der Pauschale sind die Reinigungsdienste inkludiert.".into()],
            mention_tva: "Non assujetti à la TVA. // Umsatzsteuerfrei.".into(),
            iban: "AT00 0000 0000 0000 0000".into(),
            bic: "XXXXATWW".into(),
            banque: "Banque Exemple".into(),
            titulaire: String::new(),
            ville: "Vienne".into(),
            trame: Trame::default(),
        };
        let m = motifs.iter().find(|m| m.code == 104);
        devis_pdf(&dir.join("devis-test.pdf"), &e, &d, &client, m, &c, &r).unwrap();
        let f = Facture { id: 1, numero: "2026000001".into(), devis_id: 1, genre: "solde".into(), date_facture: today, echeance: today + chrono::Duration::days(30), montant: c.total - c.acompte, statut: "emise".into(), date_paiement: None, notes: String::new(), docx: None, pdf: None, titre: String::new() };
        facture_pdf(&dir.join("facture-test.pdf"), &e, &f, &d, &client, m, &c, c.acompte).unwrap();
    }
}

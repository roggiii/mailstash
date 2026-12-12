//! Text from PDF attachments. Works for PDFs that contain text (most supplier invoices). A PDF
//! that is only a scanned picture has no text; it is reported as [`PdfText::NoText`] so the UI can
//! say "OCR needed" instead of silently showing an invoice with no amounts.

/// Largest PDF we try to read. Bigger files are skipped, not parsed.
const MAX_PDF_BYTES: usize = 25 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PdfText {
    Text(String),
    /// A valid PDF without readable text: probably a scan.
    NoText,
    Failed(String),
}

pub fn looks_like_pdf(name: &str, bytes: &[u8]) -> bool {
    bytes.starts_with(b"%PDF") || name.to_lowercase().ends_with(".pdf")
}

/// Reads the text of a PDF. Never panics: a damaged PDF from a mail must not crash the program.
pub fn extract_text(bytes: &[u8]) -> PdfText {
    if bytes.len() > MAX_PDF_BYTES {
        return PdfText::Failed("PDF zu groß".into());
    }
    let result = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes));
    match result {
        Ok(Ok(text)) => {
            let text = normalise(&text);
            if text.chars().filter(|c| c.is_alphanumeric()).count() < 5 {
                PdfText::NoText
            } else {
                PdfText::Text(text)
            }
        }
        Ok(Err(err)) => PdfText::Failed(err.to_string()),
        Err(_) => PdfText::Failed("PDF konnte nicht gelesen werden".into()),
    }
}

/// One rendered page: premultiplied RGBA, ready for a texture.
pub struct PageImage {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// Number of pages, or 0 if the PDF cannot be opened.
pub fn page_count(bytes: &[u8]) -> usize {
    std::panic::catch_unwind(|| hayro::hayro_syntax::Pdf::new(bytes.to_vec()).map_or(0, |pdf| pdf.pages().len()))
        .unwrap_or(0)
}

/// Draws one page (0-based) so it is `width_px` wide, whatever its paper size. `None` if the PDF or
/// page cannot be drawn.
pub fn render_page(bytes: &[u8], page: usize, width_px: f32) -> Option<PageImage> {
    if bytes.len() > MAX_PDF_BYTES {
        return None;
    }
    std::panic::catch_unwind(|| {
        let pdf = hayro::hayro_syntax::Pdf::new(bytes.to_vec()).ok()?;
        let (page_width, _) = pdf.pages().get(page)?.render_dimensions();
        if page_width < 1.0 {
            return None;
        }
        let scale = (width_px / page_width).clamp(0.05, 8.0);
        let pixmaps = hayro::render_pdf(
            &pdf,
            scale,
            hayro::hayro_interpret::InterpreterSettings::default(),
            &hayro::RenderSettings::default(),
            Some(page..=page),
        )?;
        let pixmap = pixmaps.into_iter().next()?;
        Some(PageImage {
            width: usize::from(pixmap.width()),
            height: usize::from(pixmap.height()),
            rgba: pixmap.data_as_u8_slice().to_vec(),
        })
    })
    .ok()
    .flatten()
}

/// A character of a page and the box it covers, in parts of the page's width and height (0..1,
/// from the top left corner).
#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    pub text: String,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    /// Which line of the page it is on, counted from the top.
    pub line: usize,
}

/// The characters of one page in reading order (line by line, left to right), for selecting and
/// copying text on the drawn page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageText {
    pub glyphs: Vec<Glyph>,
}

impl PageText {
    /// Sorts loose characters into lines.
    fn from_loose(mut glyphs: Vec<Glyph>) -> Self {
        let middle = |g: &Glyph| (g.y0 + g.y1) / 2.0;
        glyphs.sort_by(|a, b| middle(a).total_cmp(&middle(b)));
        let mut line = 0;
        let mut bottom = f32::MIN;
        for g in &mut glyphs {
            // A character whose middle is below the line so far starts the next one.
            if (g.y0 + g.y1) / 2.0 > bottom {
                if bottom > f32::MIN {
                    line += 1;
                }
                bottom = g.y1 - (g.y1 - g.y0) * 0.25;
            }
            g.line = line;
        }
        glyphs.sort_by(|a, b| a.line.cmp(&b.line).then(a.x0.total_cmp(&b.x0)));
        Self { glyphs }
    }

    /// The character closest to a point of the page: first the closest line, then within it.
    pub fn nearest(&self, x: f32, y: f32) -> Option<usize> {
        let away = |value: f32, from: f32, to: f32| (from - value).max(value - to).max(0.0);
        let key = |g: &Glyph| (away(y, g.y0, g.y1), away(x, g.x0, g.x1));
        (0..self.glyphs.len()).min_by(|&a, &b| {
            let (a, b) = (key(&self.glyphs[a]), key(&self.glyphs[b]));
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        })
    }

    /// The first and last character of the word around `index`.
    pub fn word_at(&self, index: usize) -> (usize, usize) {
        let joined = |a: usize| {
            let (left, right) = (&self.glyphs[a], &self.glyphs[a + 1]);
            left.line == right.line && !gap(left, right) && !blank(left) && !blank(right)
        };
        let (mut from, mut to) = (index, index);
        while from > 0 && joined(from - 1) {
            from -= 1;
        }
        while to + 1 < self.glyphs.len() && joined(to) {
            to += 1;
        }
        (from, to)
    }

    /// The text from one character to another, both included, in either order.
    pub fn text(&self, a: usize, b: usize) -> String {
        let (from, to) = (a.min(b), a.max(b));
        let mut out = String::new();
        let mut previous: Option<&Glyph> = None;
        for g in self.glyphs.iter().take(to + 1).skip(from) {
            if let Some(p) = previous {
                if p.line != g.line {
                    out.truncate(out.trim_end().len());
                    out.push('\n');
                } else if gap(p, g) && !blank(p) && !blank(g) {
                    out.push(' ');
                }
            }
            out.push_str(&g.text);
            previous = Some(g);
        }
        out.trim().to_string()
    }
}

fn blank(g: &Glyph) -> bool {
    g.text.trim().is_empty()
}

/// Whether there is room between two neighbours of a line that reads as a space.
fn gap(left: &Glyph, right: &Glyph) -> bool {
    right.x0 - left.x1 > (left.y1 - left.y0) * 0.15
}

/// The characters of one page (0-based) with their places. Empty for scans, for damaged files and
/// for pages that are turned or cropped, where the places would not fit the drawn picture.
pub fn page_text(bytes: &[u8], page: usize) -> PageText {
    if bytes.len() > MAX_PDF_BYTES {
        return PageText::default();
    }
    std::panic::catch_unwind(|| {
        let pdf = hayro::hayro_syntax::Pdf::new(bytes.to_vec()).ok()?;
        let drawn = pdf.pages().get(page)?.render_dimensions();
        let mut doc = pdf_extract::Document::load_mem(bytes).ok()?;
        if doc.is_encrypted() {
            doc.decrypt("").ok()?;
        }
        let mut places = Places {
            drawn,
            origin: None,
            glyphs: Vec::new(),
        };
        let number = u32::try_from(page + 1).ok()?;
        pdf_extract::output_doc_page(&doc, &mut places, number).ok()?;
        Some(PageText::from_loose(places.glyphs))
    })
    .ok()
    .flatten()
    .unwrap_or_default()
}

struct Places {
    /// Width and height of the page as it is drawn.
    drawn: (f32, f32),
    /// Lower left corner of the page; `None` when the page's box does not match the drawn one.
    origin: Option<(f64, f64)>,
    glyphs: Vec<Glyph>,
}

impl pdf_extract::OutputDev for Places {
    fn begin_page(
        &mut self,
        _page: u32,
        media: &pdf_extract::MediaBox,
        _art: Option<(f64, f64, f64, f64)>,
    ) -> Result<(), pdf_extract::OutputError> {
        let fits = |a: f64, b: f32| (a - f64::from(b)).abs() < 1.0;
        let same = fits(media.urx - media.llx, self.drawn.0) && fits(media.ury - media.lly, self.drawn.1);
        self.origin = same.then_some((media.llx, media.lly));
        Ok(())
    }

    fn output_character(
        &mut self,
        trm: &pdf_extract::Transform,
        width: f64,
        _spacing: f64,
        font_size: f64,
        text: &str,
    ) -> Result<(), pdf_extract::OutputError> {
        let Some((left, bottom)) = self.origin else {
            return Ok(());
        };
        // Height of the font on the page, whatever scaling the PDF uses.
        let size = ((trm.m11 * font_size + trm.m21 * font_size) * (trm.m12 * font_size + trm.m22 * font_size))
            .abs()
            .sqrt();
        let (width_pt, height_pt) = (f64::from(self.drawn.0), f64::from(self.drawn.1));
        let x = trm.m31 - left;
        let baseline = height_pt - (trm.m32 - bottom);
        let part = |v: f64, of: f64| (v / of) as f32;
        self.glyphs.push(Glyph {
            text: text.to_string(),
            x0: part(x, width_pt),
            y0: part(baseline - 0.8 * size, height_pt),
            x1: part(x + width * size, width_pt),
            y1: part(baseline + 0.25 * size, height_pt),
            line: 0,
        });
        Ok(())
    }

    fn end_page(&mut self) -> Result<(), pdf_extract::OutputError> {
        Ok(())
    }
    fn begin_word(&mut self) -> Result<(), pdf_extract::OutputError> {
        Ok(())
    }
    fn end_word(&mut self) -> Result<(), pdf_extract::OutputError> {
        Ok(())
    }
    fn end_line(&mut self) -> Result<(), pdf_extract::OutputError> {
        Ok(())
    }
}

/// Trims trailing blanks per line and collapses runs of empty lines, keeping the layout the invoice
/// reader relies on (columns stay separated by several spaces).
fn normalise(text: &str) -> String {
    let mut out = String::new();
    let mut blank = 0;
    for line in text.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_string()
}

#[cfg(test)]
pub(crate) fn test_pdf(lines: &[&str]) -> Vec<u8> {
    // A minimal one-page PDF with Helvetica text, with a correct cross-reference table.
    let mut content = String::from("BT /F1 11 Tf 14 TL 50 780 Td\n");
    for line in lines {
        let escaped = line.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
        content.push_str(&format!("({escaped}) Tj T*\n"));
    }
    content.push_str("ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, obj) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n{obj}\nendobj\n", i + 1).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for o in offsets {
        pdf.extend(format!("{o:010} 00000 n \n").as_bytes());
    }
    pdf.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_read_from_a_pdf() {
        let pdf = test_pdf(&["Rechnungsnummer: 4711", "Nettobetrag: 100,00 EUR"]);
        match extract_text(&pdf) {
            PdfText::Text(t) => {
                assert!(t.contains("Rechnungsnummer: 4711"), "{t:?}");
                assert!(t.contains("Nettobetrag: 100,00 EUR"), "{t:?}");
            }
            other => panic!("expected text, got {other:?}"),
        }
    }

    #[test]
    fn a_pdf_without_text_is_reported_as_such() {
        assert_eq!(extract_text(&test_pdf(&[])), PdfText::NoText);
    }

    #[test]
    fn damaged_input_fails_without_panicking() {
        assert!(matches!(extract_text(b"%PDF-1.4 kaputt"), PdfText::Failed(_)));
        assert!(matches!(extract_text(b""), PdfText::Failed(_)));
    }

    #[test]
    fn a_page_can_be_drawn_and_has_some_ink() {
        let pdf = test_pdf(&["Rechnungsnummer: 4711"]);
        assert_eq!(page_count(&pdf), 1);
        let img = render_page(&pdf, 0, 595.0).expect("page renders");
        assert_eq!((img.width, img.height), (595, 842));
        assert_eq!(img.rgba.len(), 595 * 842 * 4);
        // White paper with some dark text pixels on it.
        assert!(img.rgba.chunks(4).any(|p| p[0] < 128));
        assert!(render_page(&pdf, 5, 595.0).is_none());
        assert!(render_page(b"kaputt", 0, 595.0).is_none());
        // Any paper size ends up the requested width.
        assert_eq!(render_page(&pdf, 0, 300.0).expect("smaller").width, 300);
        assert_eq!(page_count(b"kaputt"), 0);
    }

    #[test]
    fn characters_have_places_and_can_be_copied_by_range_and_word() {
        let pdf = test_pdf(&["Artikel: TBX006 Kabel", "Netto 12,50 EUR"]);
        let page = page_text(&pdf, 0);
        let all = page.text(0, page.glyphs.len() - 1);
        assert_eq!(all, "Artikel: TBX006 Kabel\nNetto 12,50 EUR");
        // The first line sits near the top left, at 50 and 780 points of an A4 page.
        let first = &page.glyphs[0];
        assert!((first.x0 - 50.0 / 595.0).abs() < 0.01, "{first:?}");
        assert!(
            first.y0 < 1.0 - 780.0 / 842.0 && first.y1 > 1.0 - 780.0 / 842.0,
            "{first:?}"
        );
        // A click on the article number gets the whole word, in any drag direction the same text.
        let t = page.glyphs.iter().position(|g| g.text == "T").unwrap();
        let g = &page.glyphs[t + 2];
        let hit = page.nearest((g.x0 + g.x1) / 2.0, (g.y0 + g.y1) / 2.0).unwrap();
        let (from, to) = page.word_at(hit);
        assert_eq!(page.text(from, to), "TBX006");
        assert_eq!(page.text(to, from), "TBX006");
        assert!(page_text(&test_pdf(&[]), 0).glyphs.is_empty());
        assert!(page_text(b"kaputt", 0).glyphs.is_empty());
        assert!(page_text(&pdf, 3).glyphs.is_empty());
    }

    #[test]
    fn pdfs_are_recognised_by_content_or_name() {
        assert!(looks_like_pdf("x.bin", b"%PDF-1.7"));
        assert!(looks_like_pdf("Rechnung.PDF", b"zzz"));
        assert!(!looks_like_pdf("a.txt", b"hallo"));
    }
}

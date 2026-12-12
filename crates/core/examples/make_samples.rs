//! Writes the invented invoice mails in `samples/rechnungen`: `.eml` files with PDF attachments
//! whose layouts imitate common German invoices. Every company, person, article and number is made
//! up; nothing is taken from a real mail. The output is the same on every run.
//! `cargo run -p mailstash-core --example make_samples`
use std::fmt::Write as _;
use std::path::Path;

/// One line of a page: pieces of text at their distance from the left edge, in points.
enum Row {
    Text(Vec<(u32, String)>),
    Bold(Vec<(u32, String)>),
    Gap,
}

fn t(text: &str) -> Row {
    Row::Text(vec![(50, text.into())])
}
fn b(text: &str) -> Row {
    Row::Bold(vec![(50, text.into())])
}
fn cols(cells: &[(u32, &str)]) -> Row {
    Row::Text(cells.iter().map(|(x, s)| (*x, (*s).to_string())).collect())
}
fn head(cells: &[(u32, &str)]) -> Row {
    Row::Bold(cells.iter().map(|(x, s)| (*x, (*s).to_string())).collect())
}

/// Text in the PDF's WinAnsi encoding, escaped for a literal string.
fn win_ansi(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for c in text.chars() {
        let byte = match c {
            '€' => 0x80,
            '–' => 0x96,
            c if u32::from(c) < 256 => u32::from(c) as u8,
            _ => b'?',
        };
        if matches!(byte, b'(' | b')' | b'\\') {
            out.push(b'\\');
        }
        out.push(byte);
    }
    out
}

fn page_content(rows: &[Row]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut y = 800;
    for row in rows {
        let (font, cells) = match row {
            Row::Text(cells) => ("F1", cells),
            Row::Bold(cells) => ("F2", cells),
            Row::Gap => {
                y -= 12;
                continue;
            }
        };
        for (x, text) in cells {
            out.extend(format!("BT /{font} 9 Tf 1 0 0 1 {x} {y} Tm (").into_bytes());
            out.extend(win_ansi(text));
            out.extend_from_slice(b") Tj ET\n");
        }
        y -= 12;
    }
    out
}

/// A minimal PDF from the content streams of its pages; `picture` can be drawn as `/Scan`.
fn pdf_with(contents: &[Vec<u8>], picture: Option<Vec<u8>>) -> Vec<u8> {
    let font = |name: &str| {
        format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>").into_bytes()
    };
    let page_ids: Vec<usize> = (0..contents.len()).map(|i| 5 + i * 2).collect();
    let kids: String = page_ids.iter().map(|id| format!("{id} 0 R ")).collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", contents.len()).into_bytes(),
        font("Helvetica"),
        font("Helvetica-Bold"),
    ];
    // The picture is the object after those of the pages.
    let scan = picture.as_ref().map_or_else(String::new, |_| {
        format!(" /XObject << /Scan {} 0 R >>", 5 + contents.len() * 2)
    });
    for (content, id) in contents.iter().zip(&page_ids) {
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 3 0 R /F2 4 0 R >>{scan} >> /Contents {} 0 R >>",
                id + 1
            )
            .into_bytes(),
        );
        let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
        stream.extend_from_slice(content);
        stream.extend_from_slice(b"\nendstream");
        objects.push(stream);
    }
    objects.extend(picture);
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).into_bytes());
        out.extend_from_slice(object);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    let mut tail = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for offset in offsets {
        let _ = writeln!(tail, "{offset:010} 00000 n ");
    }
    let _ = write!(
        tail,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    );
    out.extend(tail.into_bytes());
    out
}

fn pdf(pages: &[Vec<Row>]) -> Vec<u8> {
    let contents: Vec<Vec<u8>> = pages.iter().map(|p| page_content(p)).collect();
    pdf_with(&contents, None)
}

/// A scanned invoice: one page that is only a picture (of an invented invoice), without any text.
fn scanned_pdf() -> Vec<u8> {
    const SCAN: &[u8] = include_bytes!("scan_hoftor.jpg");
    let mut picture = format!(
        "<< /Type /XObject /Subtype /Image /Width 1240 /Height 1754 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
        SCAN.len()
    )
    .into_bytes();
    picture.extend_from_slice(SCAN);
    picture.extend_from_slice(b"\nendstream");
    pdf_with(&[b"q 595 0 0 842 0 0 cm /Scan Do Q".to_vec()], Some(picture))
}

/// Sender block, recipient and invoice data as they open most invoices.
fn letterhead(company: &str, street: &str, town: &str, title: &str, data: &[(&str, &str)]) -> Vec<Row> {
    let mut rows = vec![
        b(company),
        t(&format!("{street} · {town}")),
        Row::Gap,
        t("Beispielkunde GmbH"),
        t("Frau Erika Beispiel"),
        t("Musterweg 1"),
        t("12345 Musterstadt"),
        Row::Gap,
        b(title),
    ];
    rows.extend(data.iter().map(|(k, v)| cols(&[(50, k), (180, v)])));
    rows.push(Row::Gap);
    rows
}

fn footer(company: &str) -> Vec<Row> {
    vec![
        Row::Gap,
        Row::Gap,
        t(&format!(
            "{company} · Geschäftsführung: Max Mustermann · Amtsgericht Musterstadt HRB 00000"
        )),
        t("IBAN: DE00 0000 0000 0000 0000 00 · BIC: MUSTDEXXXXX · USt-IdNr.: DE000000000"),
    ]
}

struct Sample {
    file: &'static str,
    from_name: &'static str,
    from_address: &'static str,
    subject: &'static str,
    date: &'static str,
    body: &'static str,
    pdfs: Vec<(&'static str, Vec<u8>)>,
}

fn samples() -> Vec<Sample> {
    vec![
        table_without_articles(),
        article_blocks(),
        prices_first(),
        gross_prices(),
        simple_table(),
        vat_column(),
        reminder(),
        portal_link(),
        credit_note(),
        scan(),
    ]
}

fn table_without_articles() -> Sample {
    const COMPANY: &str = "Kabelwerk Nordlicht GmbH";
    let mut page1 = letterhead(
        COMPANY,
        "Hafenstraße 12",
        "20000 Beispielhafen",
        "Rechnung",
        &[
            ("Rechnungsnummer:", "KN-2026-40017"),
            ("Datum:", "03.11.2026"),
            ("Kundennummer:", "100200"),
        ],
    );
    page1.push(head(&[
        (50, "Pos."),
        (80, "Menge"),
        (150, "Bezeichnung"),
        (390, "Einzelpreis"),
        (480, "Gesamtpreis"),
    ]));
    for row in [
        ["1", "2 Stk", "KT2544 Kabeltrommel 25 m IP44", "39,90 €", "79,80 €"],
        ["2", "10 Stk", "VS2001 Verschraubung M20 grau", "1,20 €", "12,00 €"],
        ["3", "1 Stk", "Crimpzange für Aderendhülsen", "48,50 €", "48,50 €"],
    ] {
        page1.push(cols(&[
            (50, row[0]),
            (80, row[1]),
            (150, row[2]),
            (400, row[3]),
            (490, row[4]),
        ]));
    }
    page1.extend([
        Row::Gap,
        t("Summe netto: 140,30 €"),
        t("zzgl. 19 % MwSt: 26,66 €"),
        t("Rechnungsbetrag: 166,96 €"),
        t("Zahlbar innerhalb von 14 Tagen ohne Abzug."),
        t("Seite 1 von 2"),
    ]);
    page1.extend(footer(COMPANY));
    let page2 = vec![
        b("Lieferhinweise"),
        t("Die Ware wurde in zwei Paketen versendet."),
        t("Bitte prüfen Sie die Sendung bei Erhalt auf Vollständigkeit."),
        t("Seite 2 von 2"),
    ];
    let terms = vec![
        b("Allgemeine Lieferbedingungen"),
        t("1. Die Ware bleibt bis zur vollständigen Zahlung unser Eigentum."),
        t("2. Rücksendungen bitte vorher anmelden."),
        t("3. Es gilt deutsches Recht."),
    ];
    Sample {
        file: "01_tabelle_mehrseitig_mit_agb.eml",
        from_name: "Kabelwerk Nordlicht",
        from_address: "rechnung@kabelwerk-nordlicht.example",
        subject: "Ihre Rechnung KN-2026-40017",
        date: "Tue, 03 Nov 2026 08:15:00 +0100",
        body: "Guten Tag,\n\nim Anhang finden Sie Ihre Rechnung und unsere Lieferbedingungen.\n\nViele Grüße\nKabelwerk Nordlicht",
        pdfs: vec![
            ("Rechnung_KN-2026-40017.pdf", pdf(&[page1, page2])),
            ("Lieferbedingungen.pdf", pdf(&[terms])),
        ],
    }
}

fn article_blocks() -> Sample {
    const COMPANY: &str = "Steuerungstechnik Sonnenfeld AG";
    let mut page = letterhead(
        COMPANY,
        "Industriering 7",
        "30000 Beispieldorf",
        "Rechnung Nr. 8800123",
        &[
            ("Datum:", "12.11.2026"),
            ("Kundennummer:", "55012"),
            ("Ihr Zeichen:", "Lager"),
        ],
    );
    page.push(head(&[(50, "Pos."), (80, "Art.-Nr."), (150, "Bezeichnung")]));
    page.push(head(&[
        (150, "Lieferschein"),
        (240, "Datum"),
        (320, "Menge"),
        (390, "Einzelpreis"),
        (480, "Gesamt"),
    ]));
    page.extend([
        cols(&[(50, "1"), (80, "200431"), (150, "Wandgehäuse KASTOR 604021 -")]),
        cols(&[
            (150, "7700012"),
            (240, "12.11.2026"),
            (320, "1 Stk"),
            (390, "149,00€"),
            (480, "149,00€"),
        ]),
        cols(&[(150, "Wandgehäuse aus Stahlblech, Tür grau, Zweipunktverschluss,")]),
        cols(&[(150, "Schutzart IP66, inklusive Montageplatte")]),
        cols(&[(150, "Gewicht: 9,4 kg")]),
        cols(&[(50, "2"), (80, "200487"), (150, "Schlosseinsatz KASTOR 1242 -")]),
        cols(&[
            (150, "7700012"),
            (240, "12.11.2026"),
            (320, "2 Stk"),
            (390, "6,40€"),
            (480, "12,80€"),
        ]),
        Row::Gap,
        t("Summe netto: 161,80 €"),
        t("Umsatzsteuer 19 %: 30,74 €"),
        t("Gesamtbetrag: 192,54 €"),
        t("Zahlbar bis 26.11.2026."),
    ]);
    page.extend(footer(COMPANY));
    Sample {
        file: "02_artikelnummer_mehrzeilig.eml",
        from_name: "Sonnenfeld Buchhaltung",
        from_address: "buchhaltung@sonnenfeld.example",
        subject: "Rechnung 8800123",
        date: "Thu, 12 Nov 2026 10:02:00 +0100",
        body: "Sehr geehrte Damen und Herren,\n\nanbei erhalten Sie die Rechnung zu Ihrer Bestellung.\n\nMit freundlichen Grüßen\nSonnenfeld",
        pdfs: vec![("Rechnung_8800123.pdf", pdf(&[page]))],
    }
}

fn prices_first() -> Sample {
    const COMPANY: &str = "Funkbau Talblick GmbH";
    let mut page = letterhead(
        COMPANY,
        "Talweg 3",
        "40000 Beispieltal",
        "Rechnung RE90012345",
        &[("Datum:", "17.11.2026"), ("Bestellung:", "B-4471")],
    );
    page.extend([
        head(&[
            (50, "Einzelpreis"),
            (130, "Gesamtpreis"),
            (210, "Pos."),
            (245, "Menge"),
            (310, "Artikel"),
        ]),
        cols(&[
            (50, "15,00 €"),
            (130, "45,00 €"),
            (210, "1"),
            (245, "3 Stk."),
            (310, "TBX006"),
        ]),
        cols(&[(310, "Befestigungssatz für Mastmontage")]),
        cols(&[
            (50, "129,00 €"),
            (130, "129,00 €"),
            (210, "2"),
            (245, "1 Stk."),
            (310, "TBA240 Richtantenne 24 dBi"),
        ]),
        Row::Gap,
        t("Summe netto: 174,00 €"),
        t("MwSt 19 %: 33,06 €"),
        t("Gesamtbetrag: 207,06 €"),
        t("Der Betrag wurde per Kreditkarte bezahlt."),
    ]);
    page.extend(footer(COMPANY));
    Sample {
        file: "03_preise_vor_artikel_bezahlt.eml",
        from_name: "Funkbau Talblick",
        from_address: "order@funkbau-talblick.example",
        subject: "Rechnung zu Ihrer Bestellung B-4471",
        date: "Tue, 17 Nov 2026 14:40:00 +0100",
        body: "Hallo,\n\nvielen Dank für Ihre Bestellung. Die Rechnung hängt an.\n\nIhr Talblick-Team",
        pdfs: vec![("RE90012345.pdf", pdf(&[page]))],
    }
}

fn gross_prices() -> Sample {
    const COMPANY: &str = "Marktplatz Morgenrot eG";
    let mut page = letterhead(
        COMPANY,
        "Ringstraße 40",
        "50000 Beispielstadt",
        "Rechnung",
        &[("Rechnungsnummer:", "MM-77120"), ("Datum:", "20.11.2026")],
    );
    page.extend([
        head(&[
            (50, "Pos."),
            (80, "Artikel"),
            (320, "Menge"),
            (380, "Preis brutto"),
            (450, "MwSt"),
            (500, "Summe"),
        ]),
        cols(&[(50, "1"), (80, "Etikettendrucker tragbar")]),
        cols(&[(80, "Art.-Nr.: 3300781")]),
        cols(&[(80, "1 Stück 59,50 € 19 % 59,50 €")]),
        Row::Gap,
        cols(&[(50, "2"), (80, "Schriftband schwarz auf weiß")]),
        cols(&[(80, "Art.-Nr.: 3300799")]),
        cols(&[(80, "5 Stück 11,90 € 19 % 59,50 €")]),
        Row::Gap,
        cols(&[
            (50, "3"),
            (80, "Versandkosten"),
            (320, "1"),
            (380, "5,95 €"),
            (450, "19 %"),
            (500, "5,95 €"),
        ]),
        Row::Gap,
        t("Gesamtbetrag: 124,95 €"),
        t("enthaltene MwSt 19 %: 19,95 €"),
        t("Bereits bezahlt per PayPal."),
    ]);
    page.extend(footer(COMPANY));
    Sample {
        file: "04_bruttopreise_paypal.eml",
        from_name: "Marktplatz Morgenrot",
        from_address: "service@morgenrot.example",
        subject: "Ihre Rechnung zur Bestellung 77120",
        date: "Fri, 20 Nov 2026 07:55:00 +0100",
        body: "Liebe Kundin, lieber Kunde,\n\nIhre Rechnung finden Sie im Anhang. Die Zahlung ist bereits eingegangen.",
        pdfs: vec![("Rechnung_MM-77120.pdf", pdf(&[page]))],
    }
}

fn simple_table() -> Sample {
    const COMPANY: &str = "Elektrohandel Wiesengrund KG";
    let mut page = letterhead(
        COMPANY,
        "Wiesengrund 5",
        "60000 Beispielau",
        "Rechnung",
        &[("Rechnungs-Nr.:", "2026-3391"), ("Datum:", "24.11.2026")],
    );
    page.extend([
        head(&[
            (50, "Anzahl"),
            (120, "Bezeichnung"),
            (390, "Einzelpreis"),
            (480, "Gesamtpreis"),
        ]),
        cols(&[
            (50, "4 Stk."),
            (120, "Aufputzsteckdose zweifach"),
            (400, "7,50 €"),
            (490, "30,00 €"),
        ]),
        cols(&[
            (50, "1 Stk."),
            (120, "VK1212 Verteilerkasten 12 TE"),
            (400, "34,90 €"),
            (490, "34,90 €"),
        ]),
        Row::Gap,
        t("Summe netto: 64,90 €"),
        t("Mehrwertsteuer 19 %: 12,33 €"),
        t("Gesamtbetrag: 77,23 €"),
        t("Bitte überweisen Sie den Betrag bis zum 08.12.2026."),
    ]);
    page.extend(footer(COMPANY));
    Sample {
        file: "05_einfache_tabelle_offen.eml",
        from_name: "Elektrohandel Wiesengrund",
        from_address: "info@wiesengrund.example",
        subject: "Rechnung 2026-3391",
        date: "Tue, 24 Nov 2026 16:20:00 +0100",
        body: "Guten Tag,\n\ndie Rechnung zu Ihrem Einkauf liegt bei.\n\nGruß aus Beispielau",
        pdfs: vec![("2026-3391.pdf", pdf(&[page]))],
    }
}

/// A VAT rate between description and prices: the reader does not understand these positions yet.
fn vat_column() -> Sample {
    const COMPANY: &str = "Großhandel Eichenhof SE";
    let mut page = letterhead(
        COMPANY,
        "Eichenallee 90",
        "70000 Beispielforst",
        "Lieferschein/Rechnung",
        &[
            ("Rechnungsdatum:", "26.11.2026"),
            ("Kundennummer:", "9000001"),
            ("Rechnung Nr.:", "4400556"),
        ],
    );
    page.extend([
        head(&[
            (50, "Pos."),
            (80, "Menge"),
            (140, "Art.Nummer"),
            (220, "Bezeichnung"),
            (370, "MWST"),
            (430, "Einzelpreis"),
            (500, "Gesamtpreis"),
        ]),
        cols(&[
            (50, "10"),
            (80, "2 ST"),
            (140, "40012345"),
            (220, "Klemmleiste 12-polig"),
            (370, "19,00%"),
            (440, "4,20"),
            (510, "8,40"),
        ]),
        cols(&[
            (50, "20"),
            (80, "1 ST"),
            (140, "40098765"),
            (220, "Spannungsprüfer zweipolig"),
            (370, "19,00%"),
            (440, "38,00"),
            (510, "38,00"),
        ]),
        t("Summe EUR 46,40"),
        t("Brutto EUR 55,22"),
        t("Der Betrag wurde bereits per PayPal bezahlt."),
    ]);
    page.extend(footer(COMPANY));
    Sample {
        file: "06_mwst_spalte.eml",
        from_name: "Eichenhof Versand",
        from_address: "versand@eichenhof.example",
        subject: "Ihr Einkauf bei Eichenhof",
        date: "Thu, 26 Nov 2026 11:05:00 +0100",
        body: "Hallo,\n\nIhre Ware ist unterwegs. Der Beleg liegt als PDF bei.",
        pdfs: vec![("Beleg_4400556.pdf", pdf(&[page]))],
    }
}

fn reminder() -> Sample {
    const COMPANY: &str = "Werkzeugverleih Bergkamm GmbH";
    let mut page = letterhead(
        COMPANY,
        "Kammstraße 8",
        "80000 Beispielberg",
        "Mahnung zur Rechnung WB-1180",
        &[("Datum:", "01.12.2026"), ("Rechnungsdatum:", "02.11.2026")],
    );
    page.extend([
        t("zu der folgenden Rechnung konnten wir noch keinen Zahlungseingang feststellen."),
        t("Rechnungsbetrag: 238,00 €"),
        t("Bitte zahlen Sie bis zum 10.12.2026."),
    ]);
    page.extend(footer(COMPANY));
    Sample {
        file: "07_mahnung.eml",
        from_name: "Bergkamm Mahnwesen",
        from_address: "mahnung@bergkamm.example",
        subject: "Zahlungserinnerung: Rechnung WB-1180",
        date: "Tue, 01 Dec 2026 09:00:00 +0100",
        body: "Sehr geehrte Damen und Herren,\n\nsicher ist es Ihnen nur entgangen: Unsere Rechnung WB-1180 ist noch offen.\n\nMit freundlichen Grüßen",
        pdfs: vec![("Mahnung_WB-1180.pdf", pdf(&[page]))],
    }
}

fn portal_link() -> Sample {
    Sample {
        file: "08_nur_link_ohne_pdf.eml",
        from_name: "Cloudspeicher Wolkental",
        from_address: "billing@wolkental.example",
        subject: "Ihre monatliche Abrechnung ist verfügbar",
        date: "Wed, 02 Dec 2026 03:12:00 +0100",
        body: "Hallo,\n\nIhre Rechnung für November steht im Kundenportal bereit:\nhttps://portal.wolkental.example/rechnungen\n\nDer Betrag von 11,90 EUR wird per Lastschrift eingezogen.",
        pdfs: vec![],
    }
}

fn credit_note() -> Sample {
    const COMPANY: &str = "Kabelwerk Nordlicht GmbH";
    let mut page = letterhead(
        COMPANY,
        "Hafenstraße 12",
        "20000 Beispielhafen",
        "Gutschrift",
        &[("Gutschrift-Nr.:", "GS-2026-0042"), ("Datum:", "04.12.2026")],
    );
    page.extend([
        t("Wir schreiben Ihnen den folgenden Betrag gut:"),
        cols(&[(50, "Rücksendung Kabeltrommel"), (480, "-39,90 €")]),
        t("zzgl. 19 % MwSt: -7,58 €"),
        t("Gutschriftbetrag: -47,48 €"),
    ]);
    page.extend(footer(COMPANY));
    Sample {
        file: "09_gutschrift.eml",
        from_name: "Kabelwerk Nordlicht",
        from_address: "rechnung@kabelwerk-nordlicht.example",
        subject: "Gutschrift GS-2026-0042",
        date: "Fri, 04 Dec 2026 13:30:00 +0100",
        body: "Guten Tag,\n\nanbei Ihre Gutschrift zur Rücksendung.\n\nViele Grüße",
        pdfs: vec![("Gutschrift_GS-2026-0042.pdf", pdf(&[page]))],
    }
}

fn scan() -> Sample {
    Sample {
        file: "10_gescannte_rechnung.eml",
        from_name: "Schlosserei Ambossfeld",
        from_address: "buero@ambossfeld.example",
        subject: "Rechnung Reparatur Hoftor",
        date: "Mon, 07 Dec 2026 17:45:00 +0100",
        body: "Servus,\n\ndie Rechnung habe ich eingescannt und angehängt.\n\nSchöne Grüße",
        pdfs: vec![("Scan_0001.pdf", scanned_pdf())],
    }
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = u32::from_be_bytes([0, b[0], b[1], b[2]]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn wrapped_base64(bytes: &[u8]) -> String {
    let encoded = base64(bytes);
    let lines: Vec<&str> = encoded
        .as_bytes()
        .chunks(76)
        .map(|line| std::str::from_utf8(line).unwrap_or_default())
        .collect();
    lines.join("\r\n")
}

fn header_text(text: &str) -> String {
    if text.is_ascii() {
        text.into()
    } else {
        format!("=?utf-8?B?{}?=", base64(text.as_bytes()))
    }
}

fn to_eml(sample: &Sample) -> String {
    let id = sample.file.trim_end_matches(".eml");
    let domain = sample.from_address.rsplit('@').next().unwrap_or("example");
    let mut out = format!(
        "From: {} <{}>\r\nTo: Erika Beispiel <erika@beispielkunde.example>\r\nSubject: {}\r\nDate: {}\r\nMessage-ID: <{id}@{domain}>\r\nMIME-Version: 1.0\r\n",
        header_text(sample.from_name),
        sample.from_address,
        header_text(sample.subject),
        sample.date,
    );
    let text = format!(
        "Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n",
        wrapped_base64(sample.body.replace('\n', "\r\n").as_bytes())
    );
    if sample.pdfs.is_empty() {
        out.push_str(&text);
        return out;
    }
    let boundary = format!("----=_Teil_{id}");
    let _ = write!(
        out,
        "Content-Type: multipart/mixed; boundary=\"{boundary}\"\r\n\r\n--{boundary}\r\n{text}"
    );
    for (name, data) in &sample.pdfs {
        let _ = write!(
            out,
            "--{boundary}\r\nContent-Type: application/pdf; name=\"{name}\"\r\nContent-Transfer-Encoding: base64\r\nContent-Disposition: attachment; filename=\"{name}\"\r\n\r\n{}\r\n",
            wrapped_base64(data)
        );
    }
    let _ = write!(out, "--{boundary}--\r\n");
    out
}

fn main() {
    let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/rechnungen"));
    std::fs::create_dir_all(dir).expect("sample folder");
    let samples = samples();
    for sample in &samples {
        std::fs::write(dir.join(sample.file), to_eml(sample)).expect("write sample");
    }
    println!("{} mails written to samples/rechnungen", samples.len());
}

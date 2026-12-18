//! The HTML of a mail, shown the way a mail program shows it: headings, bold and italic text,
//! lists, quotes, tables as lines, links as underlined text.
//!
//! Nothing is loaded from the internet (no pictures, no style sheets) and nothing is run: the HTML
//! is only read into blocks of text, which egui then draws. A link is only shown, it cannot be
//! clicked; its address appears when the pointer rests on it.

use scraper::{ElementRef, Html, Node};

use crate::*;

/// A stretch of text with one look.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) text: String,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    mono: bool,
    pub(crate) link: Option<String>,
}

/// A paragraph, a heading, a list item, a table row or a rule.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Block {
    pub(crate) runs: Vec<Run>,
    /// 1 to 6 for a heading, else 0.
    heading: u8,
    indent: u8,
    quote: bool,
    rule: bool,
}

impl Block {
    /// The text of the block without the look.
    #[cfg(test)]
    fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

/// What is inherited by what stands inside.
#[derive(Clone, Default)]
struct Look {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    mono: bool,
    link: Option<String>,
}

#[derive(Default)]
struct Reader {
    blocks: Vec<Block>,
    runs: Vec<Run>,
    heading: u8,
    indent: u8,
    quotes: u8,
    /// One entry per open list: the number of the next item, `None` for a bulleted list.
    lists: Vec<Option<usize>>,
    pre: bool,
}

/// What is never shown.
const HIDDEN: [&str; 9] = [
    "head", "script", "style", "title", "noscript", "template", "meta", "link", "svg",
];

const BLOCKS: [&str; 33] = [
    "p",
    "div",
    "section",
    "article",
    "header",
    "footer",
    "nav",
    "aside",
    "main",
    "form",
    "table",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "ul",
    "ol",
    "li",
    "dl",
    "dt",
    "dd",
    "blockquote",
    "pre",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "center",
    "figure",
    "address",
    "fieldset",
];

/// Reads the HTML into blocks.
pub(crate) fn parse(html: &str) -> Vec<Block> {
    let document = Html::parse_document(html);
    let mut reader = Reader::default();
    reader.element(document.root_element(), &Look::default());
    reader.flush();
    reader.blocks
}

/// Whether the style hides the element, as the preheaders and tracking pixels of newsletters do.
fn hidden(element: ElementRef) -> bool {
    let value = element.value();
    if value.attr("hidden").is_some() || value.attr("aria-hidden") == Some("true") {
        return true;
    }
    let style: String = value.attr("style").unwrap_or_default().split_whitespace().collect();
    let style = style.to_lowercase();
    style.contains("display:none") || style.contains("visibility:hidden") || style.contains("max-height:0")
}

impl Reader {
    fn element(&mut self, element: ElementRef, inherited: &Look) {
        let name = element.value().name();
        if HIDDEN.contains(&name) || hidden(element) {
            return;
        }
        let mut look = inherited.clone();
        match name {
            "b" | "strong" | "th" => look.bold = true,
            "i" | "em" | "cite" | "dfn" | "address" => look.italic = true,
            "u" | "ins" => look.underline = true,
            "s" | "strike" | "del" => look.strike = true,
            "code" | "tt" | "kbd" | "samp" | "pre" => look.mono = true,
            "a" => {
                if let Some(href) = element.value().attr("href") {
                    look.link = Some(href.trim().to_string());
                    look.underline = true;
                }
            }
            _ => {}
        }
        match name {
            "br" => {
                self.push("\n", &look);
                return;
            }
            "hr" => {
                self.flush();
                self.blocks.push(Block {
                    rule: true,
                    ..Block::default()
                });
                return;
            }
            "img" => {
                // A picture is not loaded; what it says instead is shown, a pixel is not.
                let alt = element.value().attr("alt").unwrap_or_default().trim();
                if !alt.is_empty() {
                    self.push(&format!("[{alt}]"), &look);
                }
                return;
            }
            _ => {}
        }
        let block = BLOCKS.contains(&name);
        let before = (self.heading, self.indent, self.quotes, self.pre);
        if block {
            self.flush();
        }
        match name {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.heading = name.as_bytes()[1] - b'0';
                look.bold = true;
            }
            "ul" => self.lists.push(None),
            "ol" => self.lists.push(Some(1)),
            "blockquote" => {
                self.quotes += 1;
                self.indent += 1;
            }
            "dd" => self.indent += 1,
            "pre" => self.pre = true,
            "li" => {
                let depth = self.lists.len().saturating_sub(1);
                let bullet = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        let text = format!("{n}. ");
                        *n += 1;
                        text
                    }
                    _ => "• ".to_string(),
                };
                self.indent = before.1 + u8::try_from(depth + 1).unwrap_or(1);
                self.push(&bullet, &Look::default());
            }
            // The cells of a row stand side by side.
            "td" | "th" if self.runs.iter().any(|r| !r.text.trim().is_empty()) => self.push("   ", &look),
            _ => {}
        }
        for child in element.children() {
            match child.value() {
                Node::Text(text) => self.text(text, &look),
                Node::Element(_) => {
                    if let Some(inner) = ElementRef::wrap(child) {
                        self.element(inner, &look);
                    }
                }
                _ => {}
            }
        }
        if block {
            self.flush();
        }
        if matches!(name, "ul" | "ol") {
            self.lists.pop();
        }
        (self.heading, self.indent, self.quotes, self.pre) = before;
    }

    /// Text between the tags: runs of blanks and line breaks are one blank, as in a browser.
    fn text(&mut self, text: &str, look: &Look) {
        if self.pre {
            self.push(text, look);
            return;
        }
        let mut collapsed = String::with_capacity(text.len());
        let last_blank = self.runs.last().is_none_or(|r| r.text.ends_with(char::is_whitespace));
        let mut blank = last_blank;
        for c in text.chars() {
            if c.is_whitespace() && c != '\u{a0}' {
                if !blank {
                    collapsed.push(' ');
                }
                blank = true;
            } else {
                collapsed.push(if c == '\u{a0}' { ' ' } else { c });
                blank = false;
            }
        }
        self.push(&collapsed, look);
    }

    fn push(&mut self, text: &str, look: &Look) {
        if text.is_empty() {
            return;
        }
        self.runs.push(Run {
            text: text.to_string(),
            bold: look.bold,
            italic: look.italic,
            underline: look.underline,
            strike: look.strike,
            mono: look.mono,
            link: look.link.clone(),
        });
    }

    /// Ends the block that is being read; one without anything to see is dropped.
    fn flush(&mut self) {
        let mut runs = std::mem::take(&mut self.runs);
        if !self.pre {
            if let Some(first) = runs.first_mut() {
                first.text = first.text.trim_start().to_string();
            }
            if let Some(last) = runs.last_mut() {
                last.text = last.text.trim_end().to_string();
            }
        }
        runs.retain(|r| !r.text.is_empty());
        if runs.iter().all(|r| r.text.trim().is_empty()) {
            return;
        }
        self.blocks.push(Block {
            runs,
            heading: self.heading,
            indent: self.indent,
            quote: self.quotes > 0,
            rule: false,
        });
    }
}

/// The text of a block as egui draws it.
fn layout(ui: &egui::Ui, block: &Block) -> egui::text::LayoutJob {
    let body = ui.style().text_styles[&egui::TextStyle::Body].size;
    let scale = match block.heading {
        1 => 1.6,
        2 => 1.4,
        3 => 1.2,
        4..=6 => 1.1,
        _ => 1.0,
    };
    let mut job = egui::text::LayoutJob::default();
    for run in &block.runs {
        let font = if run.mono {
            egui::FontId::monospace(body * scale * 0.95)
        } else {
            egui::FontId::proportional(body * scale)
        };
        let color = if run.link.is_some() {
            OUTLOOK_BLUE
        } else if run.bold {
            ui.visuals().strong_text_color()
        } else {
            ui.visuals().text_color()
        };
        let line = egui::Stroke::new(1.0, color);
        job.append(
            &run.text,
            0.0,
            egui::TextFormat {
                font_id: font,
                color,
                italics: run.italic,
                underline: if run.underline { line } else { egui::Stroke::NONE },
                strikethrough: if run.strike { line } else { egui::Stroke::NONE },
                ..egui::TextFormat::default()
            },
        );
    }
    job
}

/// Draws the blocks one below the other.
pub(crate) fn show(ui: &mut egui::Ui, blocks: &[Block]) {
    for block in blocks {
        if block.rule {
            ui.separator();
            continue;
        }
        let left = i8::try_from(u32::from(block.indent.min(8)) * 14).unwrap_or(0);
        let shown = egui::Frame::NONE
            .inner_margin(egui::Margin {
                left,
                ..egui::Margin::ZERO
            })
            .show(ui, |ui| {
                ui.add(egui::Label::new(layout(ui, block)));
            });
        if block.quote {
            let rect = shown.response.rect;
            let x = rect.left() + f32::from(left) - 6.0;
            let stroke = egui::Stroke::new(2.0, ui.visuals().widgets.noninteractive.bg_stroke.color);
            ui.painter().vline(x, rect.y_range(), stroke);
        }
        // A link tells where it goes when the pointer rests on it: this block only has the text.
        if let Some(link) = block.runs.iter().find_map(|r| r.link.as_deref()) {
            shown.response.on_hover_text(link);
        }
        ui.add_space(if block.heading > 0 { 8.0 } else { 4.0 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(html: &str) -> Vec<String> {
        parse(html).iter().map(Block::text).collect()
    }

    #[test]
    fn paragraphs_lists_and_headings_become_blocks_and_scripts_are_dropped() {
        let html = "<html><head><title>T</title><style>p{}</style></head><body>\
            <h1>Titel</h1><p>Hallo <b>Welt</b>,\n  schön &amp; gut.</p>\
            <ul><li>eins</li><li>zwei</li></ul><ol><li>a</li><li>b</li></ol>\
            <script>alert(1)</script></body></html>";
        assert_eq!(
            texts(html),
            ["Titel", "Hallo Welt, schön & gut.", "• eins", "• zwei", "1. a", "2. b"]
        );
        let blocks = parse(html);
        assert_eq!(blocks[0].heading, 1);
        assert!(blocks[1].runs.iter().any(|r| r.bold && r.text == "Welt"));
    }

    #[test]
    fn a_link_keeps_its_address_and_a_picture_only_its_description() {
        let blocks = parse(
            "<p>Siehe <a href=\"https://x.example/a\">hier</a> <img src=\"p.gif\" width=1> <img alt=\"Logo\" src=\"l.png\"></p>",
        );
        assert_eq!(blocks[0].text(), "Siehe hier [Logo]");
        let link = blocks[0].runs.iter().find(|r| r.text == "hier").unwrap();
        assert_eq!(link.link.as_deref(), Some("https://x.example/a"));
        assert!(link.underline);
    }

    #[test]
    fn table_cells_stand_in_a_line_and_hidden_things_are_not_shown() {
        let html = "<div style=\"display: none\">Vorschau</div>\
            <table><tr><td>Menge</td><td>Preis</td></tr><tr><td>2</td><td>9,00</td></tr></table>\
            <p>a<br>b</p><blockquote>Zitat</blockquote><hr>";
        let blocks = parse(html);
        let text: Vec<String> = blocks.iter().map(Block::text).collect();
        assert_eq!(text, ["Menge   Preis", "2   9,00", "a\nb", "Zitat", ""]);
        assert!(blocks[3].quote && blocks[3].indent == 1);
        assert!(blocks[4].rule);
    }

    #[test]
    fn preformatted_text_keeps_its_lines() {
        assert_eq!(texts("<pre>eins\n  zwei</pre>"), ["eins\n  zwei"]);
    }
}

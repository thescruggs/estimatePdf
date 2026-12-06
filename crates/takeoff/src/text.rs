//! The text on a page: tags to count, the sheet number in the title block, the scale note.
//!
//! Text is read line by line from the page's own content with PdfCraft's text reader. Lettering
//! that a CAD program exported as linework is not text and is not seen here, nor is text inside
//! blocks (Form XObjects).

use pdfcraft_content::Matrix;
use pdfcraft_cos::Document;
use serde::Serialize;

use crate::{
    Rect,
    extract::Page,
    job::TextQuery,
    scale::{Scale, Unit},
    symbol::Hit,
};

/// No more lines than this are kept from one page.
const MAX_LINES: usize = 200_000;

/// One line of text and its box in display space.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Text {
    pub text: String,
    pub rect: Rect,
}

/// The lines of text on a page, in display space. A page whose text can't be read has none.
pub(crate) fn lines(doc: &Document, index: usize, base: &Matrix) -> Vec<Text> {
    let Ok(lines) = pdfcraft_edit::text::text_lines(doc, index) else {
        return Vec::new();
    };
    lines
        .into_iter()
        .filter(|l| l.rect.iter().all(|v| v.is_finite()))
        .take(MAX_LINES)
        .map(|l| Text {
            text: l.text.split_whitespace().collect::<Vec<_>>().join(" "),
            rect: base.bbox(l.rect),
        })
        .filter(|t| !t.text.is_empty())
        .collect()
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric()
}

/// Where `needle` occurs in `hay`, as character ranges; both are compared without case.
fn occurrences(hay: &[char], needle: &[char], whole_word: bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    if needle.is_empty() || needle.len() > hay.len() {
        return out;
    }
    let same = |a: char, b: char| a.to_lowercase().eq(b.to_lowercase());
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        let end = i + needle.len();
        let matches = hay[i..end].iter().zip(needle).all(|(a, b)| same(*a, *b));
        let bounded = !whole_word
            || ((i == 0 || !word_char(hay[i - 1]) || !word_char(needle[0]))
                && (end == hay.len()
                    || !word_char(hay[end])
                    || !word_char(needle[needle.len() - 1])));
        if matches && bounded {
            out.push((i, end));
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

/// Every place the text is written on the page, as hits a count item can hold. Where it is
/// part of a longer line, the hit is the part of the line's box it takes up.
pub fn find_text(page: &Page, query: &TextQuery) -> Vec<Hit> {
    let needle: Vec<char> = query.text.trim().chars().collect();
    let mut out = Vec::new();
    for line in &page.texts {
        let hay: Vec<char> = line.text.chars().collect();
        for (from, to) in occurrences(&hay, &needle, query.whole_word) {
            let r = line.rect;
            let n = hay.len().max(1) as f64;
            let (a, b) = (from as f64 / n, to as f64 / n);
            // Text runs along the longer side of its box.
            let rect = if r[2] - r[0] >= r[3] - r[1] {
                let w = r[2] - r[0];
                [r[0] + w * a, r[1], r[0] + w * b, r[3]]
            } else {
                let h = r[3] - r[1];
                [r[0], r[1] + h * a, r[2], r[1] + h * b]
            };
            out.push(Hit {
                center: [(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0],
                rect,
                angle: 0.0,
                mirrored: false,
                score: 1.0,
                clutter: 0.0,
            });
        }
    }
    out
}

/// Whether text reads as a sheet number: `E-101`, `A3.01`, `M201A`, `A-3`.
fn sheet_number_like(s: &str) -> bool {
    let c: Vec<char> = s.chars().collect();
    if !(2..=9).contains(&c.len()) {
        return false;
    }
    let mut i = 0;
    while i < c.len() && c[i].is_ascii_uppercase() {
        i += 1;
    }
    if !(1..=3).contains(&i) {
        return false;
    }
    if i < c.len() && matches!(c[i], '-' | '.' | ' ') {
        i += 1;
    }
    let digits = i;
    while i < c.len() && c[i].is_ascii_digit() {
        i += 1;
    }
    if i == digits {
        return false;
    }
    if i + 1 < c.len() && matches!(c[i], '.' | '-') && c[i + 1].is_ascii_digit() {
        i += 1;
        while i < c.len() && c[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i < c.len() && c[i].is_ascii_uppercase() {
        i += 1;
    }
    i == c.len()
}

/// The sheet number in the title block, if one can be told: text that reads as a sheet number,
/// preferring large lettering low on the sheet and towards the right, where title blocks are.
/// A guess to be confirmed, not a fact.
pub fn sheet_number(page: &Page) -> Option<String> {
    if page.width <= 0.0 || page.height <= 0.0 {
        return None;
    }
    let mut best: Option<(f64, &str)> = None;
    for t in &page.texts {
        let text = t.text.trim();
        if !sheet_number_like(text) {
            continue;
        }
        let r = t.rect;
        let size = (r[3] - r[1]).min(r[2] - r[0]).max(0.1);
        let (x, y) = (
            (r[0] + r[2]) / 2.0 / page.width,
            (r[1] + r[3]) / 2.0 / page.height,
        );
        // In the body of the drawing a sheet-number look-alike is a device tag.
        let edge = y.max(x);
        if edge < 0.8 {
            continue;
        }
        let score = size * (1.0 + 2.0 * y + x);
        if best.is_none_or(|(b, _)| score > b) {
            best = Some((score, text));
        }
    }
    best.map(|(_, text)| text.to_string())
}

/// The scales written on the sheet (`SCALE: 1/8" = 1'-0"`, `SCALE 1:100`), as text the scale
/// field accepts, most prominent first. `NTS` and the like give nothing.
pub fn scale_notes(page: &Page, unit: Unit) -> Vec<String> {
    let mut found: Vec<(f64, String)> = Vec::new();
    for t in &page.texts {
        // Typographic quotes are feet and inches all the same.
        let plain = t
            .text
            .replace(['\u{2019}', '\u{2018}', '\u{2032}'], "'")
            .replace(['\u{201d}', '\u{201c}', '\u{2033}'], "\"");
        let t = &Text {
            text: plain,
            rect: t.rect,
        };
        let upper = t.text.to_uppercase();
        let candidate = match upper.find("SCALE") {
            Some(i) => {
                let rest = t.text.get(i + 5..).unwrap_or_default();
                rest.trim_start_matches([':', '=', ' ', '-', '.']).trim()
            }
            // A scale written without the word: only the unmistakable `1/8" = 1'-0"` form.
            None if t.text.contains('=') && t.text.contains('"') && t.text.contains('\'') => {
                t.text.trim()
            }
            None => continue,
        };
        // Keep what reads as a scale: up to the first thing that can't be part of one.
        let text: String = candidate
            .chars()
            .take_while(|c| {
                c.is_ascii_digit() || " /\"'=:.-".contains(*c) || "INFTMCinftmc".contains(*c)
            })
            .collect();
        let text = text.trim().trim_end_matches(['.', '-']).trim().to_string();
        if text.is_empty() || Scale::parse(&text, unit).is_err() {
            continue;
        }
        let size = (t.rect[3] - t.rect[1]).min(t.rect[2] - t.rect[0]);
        if !found.iter().any(|f| f.1 == text) {
            found.push((size, text));
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.into_iter().map(|f| f.1).take(4).collect()
}

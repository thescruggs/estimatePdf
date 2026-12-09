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
    /// The box of the ink of each character of `text` that is not a space, in order, read
    /// from the letters' outlines. Empty when they could not be told (see [`crate::ink`]).
    #[serde(skip)]
    pub ink: Vec<[f32; 4]>,
}

/// The lines of text on a page, in display space. A page whose text can't be read has none.
pub(crate) fn lines(
    doc: &Document,
    index: usize,
    base: &Matrix,
    width: f64,
    height: f64,
) -> Vec<Text> {
    let Ok(lines) = pdfcraft_edit::text::text_lines(doc, index) else {
        return Vec::new();
    };
    let mut lines: Vec<Text> = lines
        .into_iter()
        .filter(|l| l.rect.iter().all(|v| v.is_finite()))
        .take(MAX_LINES)
        .map(|l| Text {
            text: l.text.split_whitespace().collect::<Vec<_>>().join(" "),
            rect: base.bbox(l.rect),
            ink: Vec::new(),
        })
        .filter(|t| !t.text.is_empty())
        .collect();
    if !lines.is_empty() {
        inked(&mut lines, &crate::ink::letters(doc, index, width, height));
    }
    lines
}

/// Give each line the ink of its letters. Lines and letters are both in the order the page
/// draws them, so each line's letters are looked for after the line before's: the next run of
/// letters that spells it and lies where the line is. A line whose letters aren't found (drawn
/// in a font without outlines, or read differently by the two readers) keeps none.
fn inked(lines: &mut [Text], letters: &[crate::ink::Letter]) {
    /// How many letters may be looked at in all: a page where nothing matches is given up on.
    const BUDGET: usize = 20_000_000;
    let mut spent = 0;
    let mut from = 0;
    for line in lines.iter_mut() {
        let want: Vec<char> = line.text.chars().filter(|c| !c.is_whitespace()).collect();
        if want.is_empty() || want.len() > letters.len() {
            continue;
        }
        let r = line.rect;
        let near = |l: &crate::ink::Letter| {
            let (x, y) = (
                f64::from(l.rect[0] + l.rect[2]) / 2.0,
                f64::from(l.rect[1] + l.rect[3]) / 2.0,
            );
            crate::in_rect([x, y], r, 2.0)
        };
        let mut at = from;
        while at + want.len() <= letters.len() && spent < BUDGET {
            spent += 1;
            let run = &letters[at..at + want.len()];
            // The first letter is where the line starts, whatever the font says of the rest.
            if run[0].ch == want[0]
                && near(&run[0])
                && run.iter().zip(&want).all(|(l, c)| l.ch == *c)
            {
                line.ink = run.iter().map(|l| l.rect).collect();
                from = at + want.len();
                break;
            }
            at += 1;
        }
    }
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

/// How far along a line each character starts, as fractions of the line's length: `n + 1`
/// values from 0 to 1. The line's own font is not known here, so the letters are given the
/// widths of an ordinary sans-serif, which puts a tag inside a longer line far closer to
/// where it is than taking every character to be equally wide.
fn stops(hay: &[char]) -> Vec<f64> {
    let mut at = Vec::with_capacity(hay.len() + 1);
    let mut x = 0.0;
    at.push(x);
    let mut buf = [0u8; 4];
    for c in hay {
        x += pdfcraft_fonts::helvetica_width(c.encode_utf8(&mut buf), 1.0).max(0.1);
        at.push(x);
    }
    let total = x.max(f64::EPSILON);
    at.iter().map(|v| v / total).collect()
}

/// The share of a line's box below the baseline and above the capitals. The box runs from the
/// font's descent to its ascent, which is taller than the lettering of a tag.
const BELOW: f64 = 0.17;
const ABOVE: f64 = 0.09;
/// How much bigger than its lettering a hit's box is, about the lettering's centre.
const GROW: f64 = 1.1;

/// The part of a line's box that characters `from..to` of it take up, closed in on the
/// letters: without the room for descenders when there are none, and without the room above
/// the capitals. Text runs along the longer side of its box; upright text reads left to right
/// and text on its side reads upwards, as drawings letter it.
fn part(line: &Text, hay: &[char], stops: &[f64], from: usize, to: usize) -> Rect {
    // The ink of those characters, where the page's letters were read: the box is then what
    // is drawn, whatever the font says of its size.
    let solid = |upto: usize| hay[..upto].iter().filter(|c| !c.is_whitespace()).count();
    if line.ink.len() == solid(hay.len())
        && let Some(r) = crate::rect_of(line.ink[solid(from)..solid(to)].iter().flat_map(|r| {
            [
                [f64::from(r[0]), f64::from(r[1])],
                [f64::from(r[2]), f64::from(r[3])],
            ]
        }))
    {
        return r;
    }
    let (r, shown) = (line.rect, &hay[from..to]);
    let (a, b) = (stops[from], stops[to]);
    let hangs = shown.iter().any(|c| {
        matches!(
            c,
            'g' | 'j' | 'p' | 'q' | 'y' | ',' | ';' | '(' | ')' | '[' | ']'
        )
    });
    let below = if hangs { 0.0 } else { BELOW };
    let (w, h) = (r[2] - r[0], r[3] - r[1]);
    let tight = if w >= h {
        [
            r[0] + w * a,
            r[1] + h * ABOVE,
            r[0] + w * b,
            r[3] - h * below,
        ]
    } else {
        [
            r[0] + w * ABOVE,
            r[3] - h * b,
            r[2] - w * below,
            r[3] - h * a,
        ]
    };
    // A little room all round, the same on every side, so the box stays centred on the
    // lettering.
    let (gx, gy) = (
        (tight[2] - tight[0]) * (GROW - 1.0) / 2.0,
        (tight[3] - tight[1]) * (GROW - 1.0) / 2.0,
    );
    [tight[0] - gx, tight[1] - gy, tight[2] + gx, tight[3] + gy]
}

/// What joins the two lines of a tag written on two lines, in the text of a [`TextQuery`]
/// and of a [`Tag`]: `P1 / 4` is `P1` with `4` written under it, as a light fixture's type is
/// written over its circuit.
pub const STACK: &str = " / ";

/// A word on a line of its own, short enough to be one line of a tag.
fn lone(t: &Text) -> bool {
    !t.text.contains(' ') && t.text.chars().count() <= 12
}

/// Whether a line reads up the sheet (turned a quarter turn) and not across it, told from
/// where its letters are drawn; `None` for a single letter, or where they could not be read.
fn reads_up(t: &Text) -> Option<bool> {
    let (first, last) = (t.ink.first()?, t.ink.last()?);
    let mid = |r: &[f32; 4]| [f64::from(r[0] + r[2]) / 2.0, f64::from(r[1] + r[3]) / 2.0];
    let (a, b) = (mid(first), mid(last));
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    (dx.abs().max(dy.abs()) > 0.5).then_some(dy.abs() > dx.abs() && dy < 0.0)
}

/// Whether `under` is written directly under `over` as its second line: the same size of
/// lettering, the next line down, and one of them centred on the other or nearly. Lines that
/// read up the sheet stack to the right. Gives the space between the two lines, as a part of
/// the height of a line.
fn stacked(over: &Text, under: &Text) -> Option<f64> {
    let up = match (reads_up(over), reads_up(under)) {
        (Some(a), Some(b)) if a != b => return None,
        (a, b) => a.or(b).unwrap_or(false),
    };
    // Each line as (where it runs from and to, its top and bottom), as it is read. How far
    // it runs is taken from its letters where they were read: a font's own idea of its
    // widths can be well off.
    let frame = |t: &Text| -> ([f64; 2], [f64; 2]) {
        let r = t.rect;
        let i = crate::rect_of(t.ink.iter().flat_map(|r| {
            [
                [f64::from(r[0]), f64::from(r[1])],
                [f64::from(r[2]), f64::from(r[3])],
            ]
        }))
        .unwrap_or(r);
        if up {
            ([-i[3], -i[1]], [r[0], r[2]])
        } else {
            ([i[0], i[2]], [r[1], r[3]])
        }
    };
    let ((over_run, over_rows), (under_run, under_rows)) = (frame(over), frame(under));
    let (a, b) = (over_rows[1] - over_rows[0], under_rows[1] - under_rows[0]);
    let h = a.min(b);
    if h <= 0.0 || a.max(b) > h * 1.6 {
        return None;
    }
    let gap = under_rows[0] - over_rows[1];
    if !(-0.45 * h..=0.6 * h).contains(&gap) {
        return None;
    }
    let (narrow, wide) = if over_run[1] - over_run[0] <= under_run[1] - under_run[0] {
        (over_run, under_run)
    } else {
        (under_run, over_run)
    };
    let mid = (narrow[0] + narrow[1]) / 2.0;
    (mid >= wide[0] - 0.2 * h && mid <= wide[1] + 0.2 * h).then_some(gap / h)
}

/// The tags written on two lines: pairs of lines of `texts`, the upper first, each a word on
/// its own with the other directly under it. Each word goes with the word nearest it, so
/// one two-line tag drawn under another makes two tags. Words evenly spaced, one under the
/// other, are a column of a table or a list, not tags, and no pair is made of them.
pub fn stacks(texts: &[Text]) -> Vec<(usize, usize)> {
    use std::collections::HashMap;
    const CELL: f64 = 40.0;
    let cell = |t: &Text| {
        let q = |v: f64| (v / CELL).floor().clamp(-1e9, 1e9) as i64;
        (
            q((t.rect[0] + t.rect[2]) / 2.0),
            q((t.rect[1] + t.rect[3]) / 2.0),
        )
    };
    let mut near: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, t) in texts.iter().enumerate().filter(|(_, t)| lone(t)) {
        near.entry(cell(t)).or_default().push(i);
    }
    // For each word, the words under it and the words over it, with the space between.
    let mut under: HashMap<usize, Vec<(usize, f64)>> = HashMap::new();
    let mut over: HashMap<usize, Vec<(usize, f64)>> = HashMap::new();
    for (i, t) in texts.iter().enumerate().filter(|(_, t)| lone(t)) {
        // Lettering taller than a cell is a title, not a tag.
        if (t.rect[2] - t.rect[0]).min(t.rect[3] - t.rect[1]) > CELL / 2.0 {
            continue;
        }
        let (x, y) = cell(t);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for j in near.get(&(x + dx, y + dy)).into_iter().flatten() {
                    if *j != i
                        && let Some(gap) = stacked(t, &texts[*j])
                    {
                        under.entry(i).or_default().push((*j, gap));
                        over.entry(*j).or_default().push((i, gap));
                    }
                }
            }
        }
    }
    /// A line this much further off than the nearest (as a part of a line's height) is
    /// another tag's, not one of a column's.
    const APART: f64 = 0.15;
    // The nearest of some words, if it is clearly nearer than the others and than `than`.
    let nearest = |all: Option<&Vec<(usize, f64)>>| -> Option<(usize, f64)> {
        let all = all?;
        let best = all.iter().copied().min_by(|a, b| a.1.total_cmp(&b.1))?;
        all.iter()
            .all(|o| o.0 == best.0 || o.1 >= best.1 + APART)
            .then_some(best)
    };
    let clear = |others: Option<&Vec<(usize, f64)>>, gap: f64| {
        others.is_none_or(|o| o.iter().all(|o| o.1 >= gap + APART))
    };
    let mut out: Vec<(usize, usize)> = under
        .keys()
        .filter_map(|i| {
            let (j, gap) = nearest(under.get(i))?;
            (nearest(over.get(&j)).is_some_and(|o| o.0 == *i)
                && clear(over.get(i), gap)
                && clear(under.get(&j), gap))
            .then_some((*i, j))
        })
        .collect();
    out.sort_unstable();
    out
}

/// The box of a whole line's lettering.
fn whole(line: &Text) -> Rect {
    let hay: Vec<char> = line.text.chars().collect();
    part(line, &hay, &stops(&hay), 0, hay.len())
}

/// Where `over` is written with `under` directly under it, among the two-line tags
/// `pairs` of the page ([`stacks`]): one box around both lines for each. The upper line may
/// have punctuation around it; case doesn't matter.
fn find_stacked(page: &Page, pairs: &[(usize, usize)], over: &str, under: &str) -> Vec<Hit> {
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    pairs
        .iter()
        .filter_map(|(i, j)| Some((page.texts.get(*i)?, page.texts.get(*j)?)))
        .filter(|(a, b)| same(bare(&a.text), bare(over)) && same(b.text.trim(), under))
        .map(|(a, b)| {
            let (a, b) = (whole(a), whole(b));
            let rect = [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ];
            Hit {
                center: [(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0],
                rect,
                angle: 0.0,
                mirrored: false,
                score: 1.0,
                clutter: 0.0,
            }
        })
        .collect()
}

/// Every place the text is written on the page, as hits a count item can hold. Where it is
/// part of a longer line, the hit is the part of the line's box it takes up. Text with
/// [`STACK`] in it (`P1 / 4`) is also looked for as a tag on two lines, `P1` with `4` written
/// under it, each a word on its own: the hit is then the box around both.
pub fn find_text(page: &Page, query: &TextQuery) -> Vec<Hit> {
    let needle: Vec<char> = query.text.trim().chars().collect();
    let mut out = Vec::new();
    if let Some((over, under)) = query.text.split_once(STACK)
        && !over.trim().is_empty()
        && !under.trim().is_empty()
    {
        out = find_stacked(page, &stacks(&page.texts), over.trim(), under.trim());
    }
    for line in &page.texts {
        let hay: Vec<char> = line.text.chars().collect();
        let found = occurrences(&hay, &needle, query.whole_word);
        if found.is_empty() {
            continue;
        }
        let stops = stops(&hay);
        for (from, to) in found {
            let rect = part(line, &hay, &stops, from, to);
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

/// A tag written on the drawings, and how often.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Tag {
    pub text: String,
    /// How many times it is written on each page given, as counting it would find.
    pub counts: Vec<usize>,
}

impl Tag {
    pub fn count(&self) -> usize {
        self.counts.iter().sum()
    }

    /// How many of the pages it is written on.
    pub fn pages(&self) -> usize {
        self.counts.iter().filter(|n| **n > 0).count()
    }
}

/// What follows a number in a rating or a size rather than in a tag: `120V`, `20A`, `3P`.
const UNITS: &[&str] = &[
    "V", "KV", "A", "KA", "MA", "W", "KW", "MW", "VA", "KVA", "MVA", "HP", "HZ", "P", "PH", "AF",
    "AT", "AWG", "KCMIL", "MCM", "C", "MM", "CM", "M", "FT", "IN", "X", "D", "ST", "ND", "RD",
    "TH", "AM", "PM", "LB", "LBS", "PSI", "CFM", "GPM", "F",
];

/// A word with the punctuation around it taken off.
fn bare(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric())
}

/// Whether a word reads as a tag: capitals and digits, with both, such as `LP-1`, `EF3`,
/// `81O` or `P-101A`. Ratings and sizes (`120V`, `20A`, `2X4`) are not tags.
pub fn tag_like(word: &str) -> bool {
    let c: Vec<char> = word.chars().collect();
    if !(2..=12).contains(&c.len()) {
        return false;
    }
    let part = |ch: &char| ch.is_ascii_uppercase() || ch.is_ascii_digit();
    if !c
        .iter()
        .all(|ch| part(ch) || matches!(ch, '-' | '.' | '/' | '_'))
    {
        return false;
    }
    if !c.first().is_some_and(part) || !c.last().is_some_and(part) {
        return false;
    }
    if !c.iter().any(char::is_ascii_uppercase) || !c.iter().any(char::is_ascii_digit) {
        return false;
    }
    // A number, then a unit: a rating. A number, `X`, a number: a size.
    let number = |ch: &char| ch.is_ascii_digit() || matches!(ch, '.' | '/' | '-');
    let digits = c.iter().take_while(|ch| number(ch)).count();
    if digits > 0 {
        let rest: String = c[digits..].iter().collect();
        if UNITS.contains(&rest.as_str()) {
            return false;
        }
        if let Some(after) = rest.strip_prefix('X')
            && !after.is_empty()
            && after.chars().all(|ch| number(&ch))
        {
            return false;
        }
    }
    true
}

/// A key that sorts tags as a reader would: `LP-2` before `LP-10`.
fn natural(s: &str) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = Vec::new();
    let mut letters = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(d) = c.to_digit(10) {
            let mut n = u64::from(d);
            while let Some(d) = chars.peek().and_then(|c| c.to_digit(10)) {
                n = n.saturating_mul(10).saturating_add(u64::from(d));
                chars.next();
            }
            out.push((std::mem::take(&mut letters), n));
        } else {
            letters.push(c);
        }
    }
    if !letters.is_empty() {
        out.push((letters, 0));
    }
    out
}

/// The tags written on the pages: words that read as tags ([`tag_like`]) and are written on
/// their own or with a word or two, not in a sentence of notes. At most `limit` of them, the
/// most frequent, in the order a reader would list them; each with the count that counting it
/// as whole-tag text gives. A page's own sheet number is not a tag. A suggestion list: what
/// reads as a tag is a guess.
///
/// A tag with a second line written under it is offered as well, with that line: `P1 / 4`
/// for the `P1` fixtures on circuit 4, beside `P1` for all of them ([`STACK`], [`stacks`]).
pub fn tags(pages: &[&Page], limit: usize) -> Vec<Tag> {
    /// A line with more words than this is a note, and tags are not looked for in it.
    const WORDS: usize = 3;
    /// A second line longer than this is not part of a tag.
    const UNDER: usize = 8;
    let numbers: Vec<String> = pages.iter().filter_map(|p| sheet_number(p)).collect();
    // Tags on two lines: per page, and how often each is written in all.
    let pairs: Vec<Vec<(usize, usize)>> = pages.iter().map(|p| stacks(&p.texts)).collect();
    let mut twos: std::collections::HashMap<(&str, &str), usize> = std::collections::HashMap::new();
    for (page, pairs) in pages.iter().zip(&pairs) {
        for (i, j) in pairs {
            let (over, under) = (bare(&page.texts[*i].text), page.texts[*j].text.trim());
            if tag_like(over)
                && !numbers.iter().any(|n| n == over)
                && !tag_like(bare(under))
                && under.chars().count() <= UNDER
                && under.chars().any(char::is_alphanumeric)
            {
                *twos.entry((over, under)).or_default() += 1;
            }
        }
    }
    let mut seen: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for page in pages {
        for line in &page.texts {
            if line.text.split(' ').count() > WORDS {
                continue;
            }
            for word in line.text.split(' ').map(bare) {
                if tag_like(word) && !numbers.iter().any(|n| n == word) {
                    *seen.entry(word).or_default() += 1;
                }
            }
        }
    }
    // One list of both kinds, the most frequent kept.
    let mut words: Vec<((&str, Option<&str>), usize)> = seen
        .into_iter()
        .map(|(word, n)| ((word, None), n))
        .chain(
            twos.into_iter()
                .map(|((over, under), n)| ((over, Some(under)), n)),
        )
        .collect();
    words.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    words.truncate(limit);
    let mut out: Vec<Tag> = words
        .into_iter()
        .map(|((word, under), _)| match under {
            None => {
                let query = TextQuery {
                    text: word.to_string(),
                    whole_word: true,
                };
                Tag {
                    text: word.to_string(),
                    counts: pages.iter().map(|p| find_text(p, &query).len()).collect(),
                }
            }
            Some(under) => Tag {
                text: format!("{word}{STACK}{under}"),
                counts: pages
                    .iter()
                    .zip(&pairs)
                    .map(|(p, pairs)| find_stacked(p, pairs, word, under).len())
                    .collect(),
            },
        })
        .filter(|t| t.count() > 0)
        .collect();
    out.sort_by(|a, b| {
        natural(&a.text)
            .cmp(&natural(&b.text))
            .then(a.text.cmp(&b.text))
    });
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
            ink: Vec::new(),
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

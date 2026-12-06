//! Finding symbols nobody pointed at: small pieces of connected linework that repeat.
//!
//! Long lines (conductors, borders, walls) are set aside, what is left is grouped into pieces
//! whose lines touch, and pieces of the same make-up are taken to be copies of one symbol. Each
//! such symbol is then counted with the ordinary matcher, so its count is the one a hand-picked
//! symbol would get. This is a suggestion list, not a verdict: lettering drawn as lines repeats
//! too, and the user chooses what to keep.

use std::collections::HashMap;

use crate::{
    Point, Rect, dist,
    extract::Page,
    grid::SegGrid,
    point_segment_distance,
    symbol::{Hit, MatchOptions, PageIndex, Template, find, template_from_region},
};

/// Lines longer than this (points) are not part of a symbol: they join symbols.
const LONG: f64 = 48.0;
/// Lines shorter than this are ignored: the end caps of lines drawn as thin filled shapes.
const TINY: f64 = 0.75;
/// How close two lines must come to belong to the same piece.
const TOUCH: f64 = 0.5;
/// A symbol's longer side is at most this, and at least `MIN_SIDE`.
const MAX_SIDE: f64 = 96.0;
const MIN_SIDE: f64 = 5.0;
/// Fewer lines than this is too plain to tell apart from stray linework.
const MIN_SEGMENTS: usize = 3;

/// One piece of connected linework on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Cluster {
    pub rect: Rect,
    pub segments: usize,
    /// Total length of its lines.
    pub length: f64,
    /// The largest distance between two of its line ends: the same however it is turned.
    pub diameter: f64,
}

/// A symbol found on a set of pages.
#[derive(Clone, Debug, PartialEq)]
pub struct Discovered {
    /// The page (index into the pages given) and box of the copy the template was taken from.
    pub page: usize,
    pub rect: Rect,
    pub template: Template,
    /// The matcher's hits, per page given.
    pub hits: Vec<Vec<Hit>>,
}

impl Discovered {
    pub fn count(&self) -> usize {
        self.hits.iter().map(Vec::len).sum()
    }
}

fn root(parent: &mut [u32], mut i: u32) -> u32 {
    while parent[i as usize] != i {
        let up = parent[parent[i as usize] as usize];
        parent[i as usize] = up;
        i = up;
    }
    i
}

fn contains(outer: Rect, inner: Rect) -> bool {
    inner[0] >= outer[0] - TOUCH
        && inner[1] >= outer[1] - TOUCH
        && inner[2] <= outer[2] + TOUCH
        && inner[3] <= outer[3] + TOUCH
}

fn side(r: Rect) -> f64 {
    (r[2] - r[0]).max(r[3] - r[1])
}

/// The pieces of connected short linework on a page that are the size of a symbol.
pub fn clusters(page: &Page) -> Vec<Cluster> {
    let keep = |s: &crate::Segment| {
        let l = s.length();
        l.is_finite() && (TINY..=LONG).contains(&l)
    };
    let n = page.segments.len();
    let grid = SegGrid::build(&page.segments, 4.0, keep);
    let mut parent: Vec<u32> = (0..n as u32).collect();
    for (i, s) in page.segments.iter().enumerate().filter(|(_, s)| keep(s)) {
        for end in [s.a, s.b] {
            grid.near(end, TOUCH, |j| {
                if j as usize != i
                    && let Some(t) = page.segments.get(j as usize)
                    && point_segment_distance(end, t.a, t.b) <= TOUCH
                {
                    let (a, b) = (root(&mut parent, i as u32), root(&mut parent, j));
                    if a != b {
                        parent[a as usize] = b;
                    }
                }
            });
        }
    }
    struct Piece {
        rect: Rect,
        segments: usize,
        length: f64,
        ends: Vec<Point>,
    }
    let mut pieces: HashMap<u32, Piece> = HashMap::new();
    for (i, s) in page.segments.iter().enumerate().filter(|(_, s)| keep(s)) {
        let p = pieces.entry(root(&mut parent, i as u32)).or_insert(Piece {
            rect: [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ],
            segments: 0,
            length: 0.0,
            ends: Vec::new(),
        });
        for q in [s.a, s.b] {
            p.rect = [
                p.rect[0].min(q[0]),
                p.rect[1].min(q[1]),
                p.rect[2].max(q[0]),
                p.rect[3].max(q[1]),
            ];
        }
        p.segments += 1;
        p.length += s.length();
        if p.ends.len() < 1200 {
            p.ends.extend([s.a, s.b]);
        }
    }
    let mut pieces: Vec<Piece> = pieces
        .into_values()
        .filter(|p| side(p.rect) <= MAX_SIDE)
        .collect();
    // Largest first, and in a fixed order whatever the hash map's was.
    pieces.sort_by(|a, b| {
        let area = |r: Rect| (r[2] - r[0]) * (r[3] - r[1]);
        area(b.rect)
            .total_cmp(&area(a.rect))
            .then(a.rect[0].total_cmp(&b.rect[0]))
            .then(a.rect[1].total_cmp(&b.rect[1]))
    });
    // A piece inside another's box belongs to it: the letter in a circle, the bar in a box.
    let mut out: Vec<Cluster> = Vec::new();
    let merge = pieces.len() <= 6000;
    for p in pieces {
        if merge
            && let Some(outer) = out
                .iter_mut()
                .find(|o| o.segments >= MIN_SEGMENTS && contains(o.rect, p.rect))
        {
            outer.segments += p.segments;
            outer.length += p.length;
            continue;
        }
        let mut diameter: f64 = 0.0;
        for (i, a) in p.ends.iter().enumerate() {
            for b in &p.ends[i + 1..] {
                diameter = diameter.max(dist(*a, *b));
            }
        }
        out.push(Cluster {
            rect: p.rect,
            segments: p.segments,
            length: p.length,
            diameter,
        });
    }
    out.retain(|c| c.segments >= MIN_SEGMENTS && side(c.rect) >= MIN_SIDE);
    out
}

fn alike(a: f64, b: f64) -> bool {
    (a - b).abs() <= (a.max(b) * 0.01).max(0.3)
}

/// Symbols that repeat on the pages, most frequent first: at most `limit` of them, each counted
/// with the matcher. Pages are given in the order their hits are reported.
pub fn discover(pages: &[&Page], options: &MatchOptions, limit: usize) -> Vec<Discovered> {
    // Pieces of the same make-up, wherever they are and however they are turned.
    struct Group {
        like: Cluster,
        members: Vec<(usize, Rect)>,
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut by_size: HashMap<usize, Vec<usize>> = HashMap::new();
    for (slot, page) in pages.iter().enumerate() {
        for c in clusters(page) {
            let same = by_size.entry(c.segments).or_default();
            let found = same.iter().copied().find(|g| {
                alike(groups[*g].like.length, c.length)
                    && alike(groups[*g].like.diameter, c.diameter)
            });
            match found {
                Some(g) => groups[g].members.push((slot, c.rect)),
                None => {
                    same.push(groups.len());
                    groups.push(Group {
                        members: vec![(slot, c.rect)],
                        like: c,
                    });
                }
            }
        }
    }
    groups.retain(|g| g.members.len() >= 2);
    groups.sort_by(|a, b| {
        b.members
            .len()
            .cmp(&a.members.len())
            .then(b.like.length.total_cmp(&a.like.length))
    });
    groups.truncate(limit);

    let indexes: Vec<PageIndex> = pages.iter().map(|p| PageIndex::new(p)).collect();
    let mut out: Vec<Discovered> = Vec::new();
    for g in groups {
        let (slot, rect) = g.members[0];
        let center = [(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0];
        let reach = (rect[2] - rect[0]).min(rect[3] - rect[1]) / 2.0;
        // Already counted as a copy of a symbol found before (two groups of one symbol)?
        let known = out.iter().any(|d| {
            d.hits[slot].iter().any(|h| {
                dist(h.center, center) <= reach && alike(side(h.rect) + 1.0, side(rect) + 1.0)
            })
        });
        if known {
            continue;
        }
        let grown = [rect[0] - 0.6, rect[1] - 0.6, rect[2] + 0.6, rect[3] + 0.6];
        let Ok(template) = template_from_region(pages[slot], grown, "", false) else {
            continue;
        };
        let hits: Vec<Vec<Hit>> = indexes
            .iter()
            .map(|index| find(index, &template, options))
            .collect();
        let found = Discovered {
            page: slot,
            rect: grown,
            template,
            hits,
        };
        if found.count() >= 2 {
            out.push(found);
        }
    }
    out.sort_by_key(|d| std::cmp::Reverse(d.count()));
    out
}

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
    /// Two like pieces facing each other across a gap, taken as one: a transformer's windings.
    pub paired: bool,
}

/// A symbol found on a set of pages.
#[derive(Clone, Debug, PartialEq)]
pub struct Discovered {
    /// The page (index into the pages given) and box of the copy the template was taken from.
    pub page: usize,
    pub rect: Rect,
    pub template: Template,
    /// A number that tells this symbol from the others found with it.
    pub id: usize,
    /// The matcher's hits for `template`, per page given.
    pub hits: Vec<Vec<Hit>>,
    /// Copies drawn slightly differently, which `template` itself does not match (a variant of
    /// the symbol on another sheet), per page. Counting `template` again will not find these.
    pub extra: Vec<Vec<Hit>>,
    /// Copies that `template` matches but that are part of a bigger found symbol (one winding
    /// of a transformer), per page, with that symbol's `id`. Not in [`Discovered::count`].
    pub inside: Vec<Vec<(Hit, usize)>>,
}

impl Discovered {
    /// The copies that are this symbol's own: matched or variant, and not part of a bigger one.
    pub fn count(&self) -> usize {
        self.hits.iter().chain(&self.extra).map(Vec::len).sum()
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
            paired: false,
        });
    }
    out.retain(|c| c.segments >= MIN_SEGMENTS && side(c.rect) >= MIN_SIDE);
    pair(out)
}

/// Whether two pieces are the two halves of one symbol: the same size, long and thin, lying
/// side by side along their length with a gap no wider than they are.
fn facing(a: Rect, b: Rect) -> bool {
    let (aw, ah, bw, bh) = (a[2] - a[0], a[3] - a[1], b[2] - b[0], b[3] - b[1]);
    let close = |x: f64, y: f64| (x - y).abs() <= (x.max(y) * 0.05).max(0.5);
    if !close(aw, bw) || !close(ah, bh) {
        return false;
    }
    // `l` runs along the pieces, `s` across them.
    let (l, s) = if aw >= ah { (0, 1) } else { (1, 0) };
    let (long, short) = (a[l + 2] - a[l], a[s + 2] - a[s]);
    if long < 2.0 * short {
        return false;
    }
    let gap = (b[s] - a[s + 2]).max(a[s] - b[s + 2]);
    (a[l] - b[l]).abs() <= long * 0.1 && gap > 0.0 && gap <= short
}

/// Joins pieces that face exactly one other like piece. Three in a row are left alone: there is
/// no telling which two belong together.
fn pair(mut all: Vec<Cluster>) -> Vec<Cluster> {
    // Every piece is compared with every other: on a sheet with a great many pieces that is
    // too slow to be worth it, and halves are then offered separately.
    if all.len() > 5000 {
        return all;
    }
    let partners: Vec<Vec<usize>> = (0..all.len())
        .map(|i| {
            (0..all.len())
                .filter(|j| *j != i && facing(all[i].rect, all[*j].rect))
                .collect()
        })
        .collect();
    let mut gone = vec![false; all.len()];
    for i in 0..all.len() {
        if let [j] = partners[i][..]
            && j > i
            && partners[j].len() == 1
        {
            let (a, b) = (all[i].rect, all[j].rect);
            let rect = [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ];
            all[i] = Cluster {
                rect,
                segments: all[i].segments + all[j].segments,
                length: all[i].length + all[j].length,
                diameter: dist([rect[0], rect[1]], [rect[2], rect[3]]),
                paired: true,
            };
            gone[j] = true;
        }
    }
    let mut keep = gone.iter().map(|g| !g);
    all.retain(|_| keep.next().unwrap_or(true));
    all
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
    // A joined pair is a repeat in itself; the matcher still has to find it twice.
    groups.retain(|g| g.members.len() >= 2 || g.like.paired);
    groups.sort_by(|a, b| {
        b.members
            .len()
            .cmp(&a.members.len())
            .then(b.like.length.total_cmp(&a.like.length))
    });
    groups.truncate(limit);

    let indexes: Vec<PageIndex> = pages.iter().map(|p| PageIndex::new(p)).collect();
    let mut out: Vec<Discovered> = Vec::new();
    let mut next_id = 0;
    for g in groups {
        let (slot, rect) = g.members[0];
        let center = [(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0];
        let reach = (rect[2] - rect[0]).min(rect[3] - rect[1]) / 2.0;
        // Already counted as a copy of a symbol found before (two groups of one symbol)?
        let known = out.iter().any(|d| {
            d.hits[slot].iter().chain(&d.extra[slot]).any(|h| {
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
            id: next_id,
            extra: vec![Vec::new(); hits.len()],
            inside: vec![Vec::new(); hits.len()],
            hits,
        };
        next_id += 1;
        if found.count() < 2 {
            continue;
        }
        // Two symbols that both match the same copy are one symbol drawn slightly differently
        // from sheet to sheet: the later one's other copies go to the earlier.
        let same = |a: &Hit, b: &Hit| {
            (side(a.rect) - side(b.rect)).abs() <= side(a.rect) * 0.1
                && dist(a.center, b.center) <= side(a.rect) * 0.1
        };
        let twin = out.iter().position(|d| {
            d.hits
                .iter()
                .zip(&d.extra)
                .zip(&found.hits)
                .any(|((own, extra), new)| {
                    own.iter()
                        .chain(extra)
                        .any(|a| new.iter().any(|b| same(a, b)))
                })
        });
        match twin {
            Some(t) => {
                let d = &mut out[t];
                for ((own, extra), new) in d.hits.iter().zip(&mut d.extra).zip(found.hits) {
                    for h in new {
                        if !own.iter().chain(extra.iter()).any(|a| same(a, &h)) {
                            extra.push(h);
                        }
                    }
                }
            }
            None => out.push(found),
        }
    }
    // A copy lying inside a copy of a bigger symbol is part of that symbol: one winding of a
    // transformer is not counted again as a coil. It is set aside, not forgotten: if the
    // bigger symbol is not wanted, the copy is the smaller one's after all.
    let area = |r: Rect| (r[2] - r[0]) * (r[3] - r[1]);
    let bigger: Vec<Vec<Vec<(Rect, usize)>>> = out
        .iter()
        .map(|d| {
            (0..pages.len())
                .map(|slot| {
                    out.iter()
                        .filter(|o| area(o.rect) >= 1.5 * area(d.rect))
                        .flat_map(|o| {
                            o.hits[slot]
                                .iter()
                                .chain(&o.extra[slot])
                                .map(|h| (h.rect, o.id))
                        })
                        .collect()
                })
                .collect()
        })
        .collect();
    for (d, bigger) in out.iter_mut().zip(&bigger) {
        for (slot, bigger) in bigger.iter().enumerate() {
            let owner = |h: &Hit| bigger.iter().find(|b| contains(b.0, h.rect)).map(|b| b.1);
            let (own, part): (Vec<Hit>, Vec<Hit>) =
                d.hits[slot].iter().partition(|h| owner(h).is_none());
            d.inside[slot] = part
                .into_iter()
                .filter_map(|h| Some((h, owner(&h)?)))
                .collect();
            d.hits[slot] = own;
            d.extra[slot].retain(|h| owner(h).is_none());
        }
    }
    out.retain(|d| d.count() >= 2);
    out.sort_by_key(|d| std::cmp::Reverse(d.count()));
    out
}

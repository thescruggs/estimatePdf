//! Page content → styled line segments in display space.
//!
//! This is a graphics-state interpreter for the painting subset of ISO 32000-2 §8: path
//! construction and painting, `cm`, `q`/`Q`, colour, line width and dash, ExtGState `LW`/`D`,
//! nested Form XObjects and optional-content (layer) marked content. Curves are flattened into a
//! fixed number of chords per Bézier, so a rotated or moved copy of a curve flattens to the same
//! chords, which symbol matching relies on. Text and images are counted, not interpreted.

use std::collections::{HashMap, HashSet};

use pdfcraft_content::{Matrix, Op, parse};
use pdfcraft_cos::{Dict, Document, ObjRef, Object};
use serde::Serialize;

use crate::{Point, Rect, Result, TakeoffError};

/// Extraction stops (and sets [`Page::truncated`]) past these limits.
pub const MAX_SEGMENTS: usize = 4_000_000;
const MAX_BYTES: usize = 512 * 1024 * 1024;
const MAX_STREAMS: usize = 100_000;
const MAX_DEPTH: usize = 32;
const MAX_Q: usize = 256;
/// Chords per Bézier curve.
pub const CURVE_STEPS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Paint {
    Stroke,
    Fill,
    Both,
}

/// How a path was painted. Two segments share a style when a reader would see the same kind of
/// line: same colour, weight, dash pattern and layer.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Style {
    pub paint: Paint,
    /// Stroke colour (fill colour for fill-only paths) as sRGB; `None` for patterns and colour
    /// spaces that aren't interpreted.
    pub color: Option<[u8; 3]>,
    /// Line width on the page in hundredths of a point; 0 for fills and hairlines.
    pub width_c: u32,
    /// Dash pattern on the page in hundredths of a point; empty for solid lines.
    pub dash: Vec<u32>,
    /// Optional-content group (CAD layer) name, when the PDF kept layers.
    pub layer: Option<String>,
}

impl Style {
    pub fn stroked(&self) -> bool {
        self.paint != Paint::Fill
    }

    pub fn width(&self) -> f64 {
        f64::from(self.width_c) / 100.0
    }

    pub fn color_hex(&self) -> String {
        match self.color {
            Some([r, g, b]) => format!("#{r:02x}{g:02x}{b:02x}"),
            None => "pattern".to_string(),
        }
    }

    /// A short human-readable description, e.g. `#000000 w0.72 dash 3,2 [E-POWER]`.
    pub fn label(&self) -> String {
        let mut s = self.color_hex();
        match self.paint {
            Paint::Fill => s.push_str(" fill"),
            Paint::Stroke | Paint::Both => {
                s.push_str(&format!(" w{:.2}", self.width()));
                if self.dash.is_empty() {
                    s.push_str(" solid");
                } else {
                    let d: Vec<String> = self
                        .dash
                        .iter()
                        .map(|v| format!("{}", f64::from(*v) / 100.0))
                        .collect();
                    s.push_str(&format!(" dash {}", d.join(",")));
                }
            }
        }
        if let Some(l) = &self.layer {
            s.push_str(&format!(" [{l}]"));
        }
        s
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Segment {
    pub a: Point,
    pub b: Point,
    /// Index into [`Page::styles`].
    pub style: u32,
    /// The painted path this segment belongs to (paths are numbered in paint order).
    pub path: u32,
    /// A chord of a flattened curve.
    pub curve: bool,
}

impl Segment {
    pub fn length(&self) -> f64 {
        crate::dist(self.a, self.b)
    }

    pub fn mid(&self) -> Point {
        [(self.a[0] + self.b[0]) / 2.0, (self.a[1] + self.b[1]) / 2.0]
    }
}

/// One invocation of a Form XObject. CAD exporters sometimes keep blocks as forms, in which case
/// the same object is invoked once per symbol.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FormUse {
    /// Object number of the form, when it is an indirect object.
    pub object: Option<u32>,
    pub name: String,
    /// The form's bounding box on the page.
    pub rect: Option<Rect>,
    pub depth: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ImageUse {
    pub rect: Rect,
    pub pixels: [i64; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PageKind {
    /// Linework is vector geometry: counts and lengths can be exact.
    Vector,
    /// A scan or picture with no usable linework.
    Raster,
    /// Vector linework over a large image; check which one carries the drawing.
    Mixed,
    /// No linework and no images (blank, or text only).
    Empty,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Page {
    /// Zero-based page index.
    pub index: usize,
    /// Displayed size in points.
    pub width: f64,
    pub height: f64,
    pub rotation: i64,
    pub segments: Vec<Segment>,
    pub styles: Vec<Style>,
    /// Number of painted paths.
    pub paths: u32,
    pub forms: Vec<FormUse>,
    pub images: Vec<ImageUse>,
    pub inline_images: usize,
    /// Text-showing operators (`Tj`, `TJ`, `'`, `"`).
    pub text_ops: usize,
    /// Layer names seen on the page.
    pub layers: Vec<String>,
    /// A limit stopped extraction early.
    pub truncated: bool,
    /// Content streams that couldn't be decoded and were skipped.
    pub unreadable: usize,
}

impl Page {
    /// The fraction of the page covered by images (overlaps counted twice, capped at 1).
    pub fn image_coverage(&self) -> f64 {
        let area = self.width * self.height;
        if area <= 0.0 {
            return 0.0;
        }
        let page = [0.0, 0.0, self.width, self.height];
        let covered: f64 = self
            .images
            .iter()
            .map(|i| {
                let w = (i.rect[2].min(page[2]) - i.rect[0].max(page[0])).max(0.0);
                let h = (i.rect[3].min(page[3]) - i.rect[1].max(page[1])).max(0.0);
                w * h
            })
            .sum();
        (covered / area).min(1.0)
    }

    pub fn stroked_segments(&self) -> usize {
        self.segments
            .iter()
            .filter(|s| self.style(s).is_some_and(Style::stroked))
            .count()
    }

    pub fn kind(&self) -> PageKind {
        let images = !self.images.is_empty() || self.inline_images > 0;
        match (self.segments.len(), self.image_coverage() > 0.5) {
            // No linework at all: whatever drawing there is, it is a picture.
            (0, _) if images => PageKind::Raster,
            (0, _) => PageKind::Empty,
            (n, true) if n < 200 => PageKind::Raster,
            (_, true) => PageKind::Mixed,
            (_, false) => PageKind::Vector,
        }
    }

    pub fn style(&self, s: &Segment) -> Option<&Style> {
        self.styles.get(s.style as usize)
    }

    /// How many times each Form XObject is invoked, most used first.
    pub fn form_counts(&self) -> Vec<(u32, usize)> {
        let mut counts: HashMap<u32, usize> = HashMap::new();
        for f in &self.forms {
            if let Some(o) = f.object {
                *counts.entry(o).or_default() += 1;
            }
        }
        let mut v: Vec<_> = counts.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v
    }
}

pub fn page_count(doc: &Document) -> usize {
    pdfcraft_model::pages(doc).len()
}

#[derive(Clone, Debug)]
struct Gs {
    ctm: Matrix,
    stroke: Option<[u8; 3]>,
    fill: Option<[u8; 3]>,
    width: f64,
    dash: Vec<f64>,
}

fn channel(v: f64) -> u8 {
    if v.is_finite() {
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    } else {
        0
    }
}

/// Colour operands by component count: 1 grey, 3 RGB, 4 CMYK. Anything else (patterns, tints of
/// spot colours with other counts) is not interpreted.
fn color(op: &Op) -> Option<[u8; 3]> {
    let v: Vec<f64> = op
        .operands
        .iter()
        .map(Object::as_f64)
        .collect::<Option<_>>()?;
    match v.as_slice() {
        [g] => Some([channel(*g); 3]),
        [r, g, b] => Some([channel(*r), channel(*g), channel(*b)]),
        [c, m, y, k] => Some([
            channel((1.0 - c) * (1.0 - k)),
            channel((1.0 - m) * (1.0 - k)),
            channel((1.0 - y) * (1.0 - k)),
        ]),
        _ => None,
    }
}

fn hundredths(v: f64) -> u32 {
    if v.is_finite() && v > 0.0 {
        (v * 100.0).round().min(f64::from(u32::MAX)) as u32
    } else {
        0
    }
}

fn scale_of(m: &Matrix) -> f64 {
    let [a, b, c, d, _, _] = m.0;
    let s = (a * d - b * c).abs().sqrt();
    if s.is_finite() { s } else { 1.0 }
}

fn finite(p: Point) -> bool {
    p[0].is_finite() && p[1].is_finite() && p[0].abs() < 1e7 && p[1].abs() < 1e7
}

struct Walker<'a> {
    doc: &'a Document,
    page: Page,
    style_ix: HashMap<Style, u32>,
    layer_ix: HashSet<String>,
    seen: HashSet<ObjRef>,
    bytes: usize,
    streams: usize,
    /// Marked-content stack; `Some` entries are optional-content groups.
    layers: Vec<Option<String>>,
}

impl Walker<'_> {
    fn layer_name(&self, o: &Object, depth: usize) -> Option<String> {
        if depth > 4 {
            return None;
        }
        let o = self.doc.resolve(o);
        let d = o.as_dict()?;
        if let Some(n) = d.get(b"Name").map(|n| self.doc.resolve(n))
            && let Some(s) = n.as_string()
        {
            return Some(s.to_text());
        }
        // An optional-content membership dictionary: name it after its first group.
        let groups = self.doc.resolve(d.get(b"OCGs")?);
        match groups.as_array() {
            Some(a) => self.layer_name(a.first()?, depth + 1),
            None => self.layer_name(&groups, depth + 1),
        }
    }

    fn push_layer(&mut self, name: Option<String>) {
        if let Some(n) = &name
            && self.layer_ix.insert(n.clone())
        {
            self.page.layers.push(n.clone());
        }
        if self.layers.len() < 4096 {
            self.layers.push(name);
        }
    }

    fn style(&mut self, paint: Paint, gs: &Gs) -> u32 {
        let stroked = paint != Paint::Fill;
        let k = scale_of(&gs.ctm);
        let style = Style {
            paint,
            color: if stroked { gs.stroke } else { gs.fill },
            width_c: if stroked { hundredths(gs.width * k) } else { 0 },
            dash: if stroked {
                gs.dash.iter().map(|d| hundredths(d * k)).collect()
            } else {
                Vec::new()
            },
            layer: self.layers.iter().rev().find_map(Clone::clone),
        };
        if let Some(i) = self.style_ix.get(&style) {
            return *i;
        }
        let i = self.page.styles.len() as u32;
        self.page.styles.push(style.clone());
        self.style_ix.insert(style, i);
        i
    }

    fn contents(&mut self, object: &Object, resources: &Dict, gs: Gs, depth: usize) {
        if depth >= MAX_DEPTH || self.streams >= MAX_STREAMS || self.page.truncated {
            self.page.truncated = true;
            return;
        }
        let o = self.doc.resolve(object);
        let mut data = Vec::new();
        let parts: Vec<&Object> = match o.as_array() {
            // A Contents array is one stream: q/Q and paths may span its parts.
            Some(a) => a.iter().collect(),
            None => vec![o.as_ref()],
        };
        for part in parts {
            let s = self.doc.resolve(part);
            let Object::Stream(s) = s.as_ref() else {
                continue;
            };
            let remaining = MAX_BYTES
                .saturating_sub(self.bytes)
                .saturating_sub(data.len());
            if remaining == 0 {
                self.page.truncated = true;
                break;
            }
            match s.decoded_within(remaining) {
                Ok(d) => {
                    data.extend(d);
                    data.push(b'\n');
                }
                Err(_) => self.page.unreadable = self.page.unreadable.saturating_add(1),
            }
        }
        self.ops(&data, resources, gs, depth);
    }

    fn ops(&mut self, data: &[u8], resources: &Dict, initial: Gs, depth: usize) {
        self.bytes = self.bytes.saturating_add(data.len());
        self.streams = self.streams.saturating_add(1);
        let layers_at_entry = self.layers.len();
        let mut gs = initial.clone();
        let mut stack: Vec<Gs> = Vec::new();
        let mut start: Option<Point> = None;
        let mut current: Option<Point> = None;
        // The path under construction: (a, b, is a curve chord).
        let mut path: Vec<(Point, Point, bool)> = Vec::new();
        let at = |m: &Matrix, x: f64, y: f64| -> Point {
            let (x, y) = m.apply(x, y);
            [x, y]
        };
        for op in parse(data).ops {
            if self.page.segments.len().saturating_add(path.len()) >= MAX_SEGMENTS {
                self.page.truncated = true;
                break;
            }
            match op.op.as_slice() {
                b"q" => {
                    if stack.len() < MAX_Q {
                        stack.push(gs.clone());
                    } else {
                        self.page.truncated = true;
                        break;
                    }
                }
                b"Q" => {
                    if let Some(g) = stack.pop() {
                        gs = g;
                    }
                }
                b"cm" => {
                    if let Some(m) = Matrix::from_operands(&op.operands) {
                        gs.ctm = m.then(&gs.ctm);
                    }
                }
                b"w" => {
                    if let Some(w) = op.num(0) {
                        gs.width = w;
                    }
                }
                b"d" => {
                    if let Some(a) = op.operands.first().and_then(Object::as_array) {
                        gs.dash = a.iter().filter_map(Object::as_f64).collect();
                    }
                }
                b"gs" => {
                    let states = resources.get(b"ExtGState").map(|o| self.doc.resolve(o));
                    if let Some(name) = op.name(0)
                        && let Some(o) = states
                            .as_ref()
                            .and_then(|o| o.as_dict())
                            .and_then(|d| d.get(name))
                    {
                        let state = self.doc.resolve(o);
                        if let Some(d) = state.as_dict() {
                            if let Some(w) = d.get(b"LW").and_then(|w| self.doc.resolve(w).as_f64())
                            {
                                gs.width = w;
                            }
                            if let Some(dash) = d.get(b"D").map(|v| self.doc.resolve(v))
                                && let Some(pattern) = dash
                                    .as_array()
                                    .and_then(|a| a.first())
                                    .map(|p| self.doc.resolve(p))
                                && let Some(a) = pattern.as_array()
                            {
                                gs.dash = a.iter().filter_map(Object::as_f64).collect();
                            }
                        }
                    }
                }
                b"G" | b"RG" | b"K" | b"SC" | b"SCN" => gs.stroke = color(&op),
                b"g" | b"rg" | b"k" | b"sc" | b"scn" => gs.fill = color(&op),
                b"m" => {
                    if let Some([x, y]) = op.nums::<2>() {
                        let p = at(&gs.ctm, x, y);
                        current = Some(p);
                        start = Some(p);
                    }
                }
                b"l" => {
                    if let (Some(a), Some([x, y])) = (current, op.nums::<2>()) {
                        let b = at(&gs.ctm, x, y);
                        path.push((a, b, false));
                        current = Some(b);
                    }
                }
                b"c" | b"v" | b"y" => {
                    let Some(a) = current else { continue };
                    let m = &gs.ctm;
                    let curve = match op.op.as_slice() {
                        b"c" => op.nums::<6>().map(|[x1, y1, x2, y2, x3, y3]| {
                            [a, at(m, x1, y1), at(m, x2, y2), at(m, x3, y3)]
                        }),
                        b"v" => op
                            .nums::<4>()
                            .map(|[x2, y2, x3, y3]| [a, a, at(m, x2, y2), at(m, x3, y3)]),
                        _ => op.nums::<4>().map(|[x1, y1, x3, y3]| {
                            let d = at(m, x3, y3);
                            [a, at(m, x1, y1), d, d]
                        }),
                    };
                    if let Some([p0, p1, p2, p3]) = curve {
                        let mut prev = p0;
                        for i in 1..=CURVE_STEPS {
                            let t = i as f64 / CURVE_STEPS as f64;
                            let u = 1.0 - t;
                            let k = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                            let p = [
                                k[0] * p0[0] + k[1] * p1[0] + k[2] * p2[0] + k[3] * p3[0],
                                k[0] * p0[1] + k[1] * p1[1] + k[2] * p2[1] + k[3] * p3[1],
                            ];
                            path.push((prev, p, true));
                            prev = p;
                        }
                        current = Some(p3);
                    }
                }
                b"h" => {
                    if let (Some(a), Some(b)) = (current, start) {
                        path.push((a, b, false));
                        current = Some(b);
                    }
                }
                b"re" => {
                    if let Some([x, y, w, h]) = op.nums::<4>() {
                        let m = &gs.ctm;
                        let c = [
                            at(m, x, y),
                            at(m, x + w, y),
                            at(m, x + w, y + h),
                            at(m, x, y + h),
                        ];
                        for i in 0..4 {
                            path.push((c[i], c[(i + 1) % 4], false));
                        }
                        current = Some(c[0]);
                        start = Some(c[0]);
                    }
                }
                b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" => {
                    let name = op.op.as_slice();
                    if matches!(name, b"s" | b"b" | b"b*")
                        && let (Some(a), Some(b)) = (current, start)
                    {
                        path.push((a, b, false));
                    }
                    let paint = match name {
                        b"S" | b"s" => Paint::Stroke,
                        b"f" | b"F" | b"f*" => Paint::Fill,
                        _ => Paint::Both,
                    };
                    let style = self.style(paint, &gs);
                    let id = self.page.paths;
                    let before = self.page.segments.len();
                    for (a, b, curve) in path.drain(..) {
                        // Zero-length pieces (dots, closing a closed path) carry no geometry.
                        if finite(a) && finite(b) && crate::dist(a, b) > 1e-6 {
                            self.page.segments.push(Segment {
                                a,
                                b,
                                style,
                                path: id,
                                curve,
                            });
                        }
                    }
                    if self.page.segments.len() > before {
                        self.page.paths = self.page.paths.saturating_add(1);
                    }
                    current = None;
                    start = None;
                }
                b"n" => {
                    // Ends a path without painting it (clipping paths).
                    path.clear();
                    current = None;
                    start = None;
                }
                b"BDC" => {
                    let mut layer = None;
                    if op.name(0) == Some(b"OC".as_slice()) {
                        let props = resources.get(b"Properties").map(|o| self.doc.resolve(o));
                        layer = match op.operands.get(1) {
                            Some(Object::Name(n)) => props
                                .as_ref()
                                .and_then(|o| o.as_dict())
                                .and_then(|d| d.get(n))
                                .and_then(|o| self.layer_name(o, 0)),
                            Some(o) => self.layer_name(o, 0),
                            None => None,
                        };
                    }
                    self.push_layer(layer);
                }
                b"BMC" => self.push_layer(None),
                b"EMC" => {
                    if self.layers.len() > layers_at_entry {
                        self.layers.pop();
                    }
                }
                b"Tj" | b"TJ" | b"'" | b"\"" => {
                    self.page.text_ops = self.page.text_ops.saturating_add(1)
                }
                b"BI" => self.page.inline_images = self.page.inline_images.saturating_add(1),
                b"Do" => self.xobject(&op, resources, &gs, depth),
                _ => {}
            }
        }
        // Unbalanced marked content must not leak a layer into the caller's stream.
        self.layers.truncate(layers_at_entry);
    }

    fn xobject(&mut self, op: &Op, resources: &Dict, gs: &Gs, depth: usize) {
        let Some(name) = op.name(0) else { return };
        let xobjects = resources.get(b"XObject").map(|o| self.doc.resolve(o));
        let Some(o) = xobjects
            .as_ref()
            .and_then(|o| o.as_dict())
            .and_then(|d| d.get(name))
        else {
            return;
        };
        let r = o.as_ref();
        let target = self.doc.resolve(o);
        let Object::Stream(s) = target.as_ref() else {
            return;
        };
        match s.dict.name(b"Subtype") {
            Some(b"Image") => {
                if self.page.images.len() < 100_000 {
                    let b = gs.ctm.bbox([0.0, 0.0, 1.0, 1.0]);
                    if b.iter().all(|v| v.is_finite()) {
                        self.page.images.push(ImageUse {
                            rect: b,
                            pixels: [
                                s.dict.int(b"Width").unwrap_or(0),
                                s.dict.int(b"Height").unwrap_or(0),
                            ],
                        });
                    }
                }
            }
            Some(b"Form") => {
                // A form that (indirectly) draws itself is cut off, not followed.
                if r.is_some_and(|r| self.seen.contains(&r)) {
                    return;
                }
                let matrix = s
                    .dict
                    .get(b"Matrix")
                    .map(|m| self.doc.resolve(m))
                    .and_then(|o| o.as_array().and_then(|a| Matrix::from_operands(a)))
                    .unwrap_or_default();
                let mut inner = gs.clone();
                inner.ctm = matrix.then(&gs.ctm);
                let rect = s
                    .dict
                    .get(b"BBox")
                    .map(|b| self.doc.resolve(b))
                    .and_then(|o| {
                        o.as_array()
                            .map(|a| a.iter().filter_map(Object::as_f64).collect::<Vec<_>>())
                    })
                    .filter(|v| v.len() == 4)
                    .map(|v| {
                        inner.ctm.bbox([
                            v[0].min(v[2]),
                            v[1].min(v[3]),
                            v[0].max(v[2]),
                            v[1].max(v[3]),
                        ])
                    })
                    .filter(|b| b.iter().all(|v| v.is_finite()));
                if self.page.forms.len() < 1_000_000 {
                    self.page.forms.push(FormUse {
                        object: r.map(|r| r.num),
                        name: String::from_utf8_lossy(name).into_owned(),
                        rect,
                        depth,
                    });
                }
                let own = s.dict.get(b"Resources").map(|o| self.doc.resolve(o));
                let res = own.as_ref().and_then(|o| o.as_dict()).unwrap_or(resources);
                let layer = s.dict.get(b"OC").and_then(|oc| self.layer_name(oc, 0));
                let had_layer = layer.is_some();
                if had_layer {
                    self.push_layer(layer);
                }
                if let Some(r) = r {
                    self.seen.insert(r);
                }
                self.contents(o, res, inner, depth + 1);
                if let Some(r) = r {
                    self.seen.remove(&r);
                }
                if had_layer {
                    self.layers.pop();
                }
            }
            _ => {}
        }
    }
}

/// Extract the linework of one page (zero-based index).
pub fn extract_page(doc: &Document, index: usize) -> Result<Page> {
    let pages = pdfcraft_model::pages(doc);
    let p = pages
        .get(index)
        .ok_or(TakeoffError::NoSuchPage(index + 1))?;
    let (w, h) = p.display_size(doc);
    let unit = p
        .dict
        .get(b"UserUnit")
        .and_then(|o| doc.resolve(o).as_f64())
        .filter(|u| u.is_finite() && *u > 0.0)
        .unwrap_or(1.0);
    // User space → the page as displayed (y up) → y down, in points.
    let to_view = Matrix(p.view_matrix(doc)).invert().unwrap_or_default();
    let base = to_view.then(&Matrix([unit, 0.0, 0.0, -unit, 0.0, h * unit]));
    let resources = p.dict.get(b"Resources").map(|o| doc.resolve(o));
    let empty = Dict::new();
    let resources = resources
        .as_ref()
        .and_then(|o| o.as_dict())
        .unwrap_or(&empty);
    let mut walker = Walker {
        doc,
        page: Page {
            index,
            width: w * unit,
            height: h * unit,
            rotation: p.rotation(doc),
            ..Page::default()
        },
        style_ix: HashMap::new(),
        layer_ix: HashSet::new(),
        seen: HashSet::new(),
        bytes: 0,
        streams: 0,
        layers: Vec::new(),
    };
    if let Some(contents) = p.dict.get(b"Contents") {
        let gs = Gs {
            ctm: base,
            stroke: Some([0, 0, 0]),
            fill: Some([0, 0, 0]),
            width: 1.0,
            dash: Vec::new(),
        };
        walker.contents(contents, resources, gs, 0);
    }
    Ok(walker.page)
}

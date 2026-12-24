//! The sheet on screen: the rendered page, the takeoff drawn over it, and the tools' clicks.

use egui::{
    Align2, Color32, CursorIcon, FontId, PointerButton, Pos2, Sense, Shape, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Vec2, pos2, vec2,
};
use std::collections::{HashMap, HashSet};

use pdfcraft_render::{RenderConfig, RenderPool, RenderRequest, RequestKind, Tile};
use takeoff::{
    Point,
    job::{ItemKind, Outline, RegionKind, path_length},
    snap::{Snap, SnapKind},
};

use crate::{
    App, Lane, Mode, Tool, fmt_length, fmt_quantity,
    keys::{self, Action},
    outline,
};

/// The whole page at a modest resolution; shown at once and under the sharp detail.
const BASE_TAG: u64 = 1;
/// The base raster's longer side, in pixels.
const BASE_SIDE: f32 = 2600.0;
/// How long the zoom must rest before the sheet is rendered sharply at it.
const SETTLE: f64 = 0.12;
/// The side of a sharp tile, in pixels. A render costs much the same whatever its size (reading
/// the page is most of it), so tiles are large: few renders cover the view.
const TILE: u32 = 1536;
/// Tiles taken in per frame, so a burst of finished ones doesn't make a frame late.
const TILES_PER_FRAME: usize = 3;

/// The side of the magnifier, in screen points.
const LENS_SIDE: f32 = 280.0;
/// How far the magnifier enlarges to begin with, and the least and most it can be set to.
const LENS_POWER: f32 = 3.0;
const LENS_RANGE: (f32, f32) = (1.5, 12.0);
/// How long the key is held before the magnifier shows, so a shortcut or a capital letter
/// doesn't flash it.
const LENS_WAIT: f64 = 0.12;
/// The tag of the magnifier's render requests.
const LENS_TAG: u64 = u64::MAX;

/// The sheet rendered sharply at one zoom, as a grid of tiles kept while the view moves.
struct Level {
    /// The tag of this level's render requests.
    tag: u64,
    /// Pixels per PDF point.
    scale: f32,
    /// By (column, row): the tile and the part of the page it covers (page points).
    tiles: HashMap<(u32, u32), (TextureHandle, egui::Rect)>,
    /// Tiles that could not be rendered, and are not asked for again.
    failed: HashSet<(u32, u32)>,
}

#[derive(Default)]
struct Raster {
    base: Option<TextureHandle>,
    base_asked: bool,
    /// The sharp tiles at the zoom the view last rested at.
    level: Option<Level>,
    /// The level before, shown under the current one until that covers the view.
    stale: Option<Level>,
    /// Every tile in view is drawn at the current zoom.
    sharp: bool,
    /// Tiles are being rendered or taken in.
    waiting: bool,
    zoom_seen: Option<f32>,
    zoomed_at: f64,
    error: Option<String>,
    /// What is under the magnifier, rendered for it: the part of the page (page points) and its
    /// pixels per point.
    lens: Option<(TextureHandle, egui::Rect, f32)>,
    /// What the magnifier's renderer was last asked for, and whether it is still at it.
    lens_asked: Option<(egui::Rect, f32)>,
    lens_pending: bool,
}

/// How the current sheet is placed on screen.
pub struct View {
    /// Screen points per PDF point.
    pub zoom: f32,
    /// Where the page's top-left corner is, relative to the canvas's.
    pub offset: Vec2,
    /// The canvas on screen (last frame).
    pub rect: egui::Rect,
    fit: bool,
    raster: Raster,
    /// The tag of the newest level of sharp tiles; never reused, so late renders are told apart.
    level_tag: u64,
    drag_from: Option<Point>,
    /// Where the pointer is on the page, after snapping.
    pub hover: Option<Snap>,
    /// A mouse button is held down on the sheet (panning, drawing).
    pub pressed: bool,
    /// Where the magnifier is held up, on screen.
    lens: Option<Pos2>,
    /// How many times the magnifier enlarges what is on screen.
    pub lens_power: f32,
    /// Since when the magnifier's key has been held over the sheet.
    lens_since: Option<f64>,
    /// The key is held for a shortcut (another key came with it), not for the magnifier.
    lens_quiet: bool,
    /// The magnifier is shown clear of the finger or pencil that holds it up, not under it.
    lens_lifted: bool,
}

impl Default for View {
    fn default() -> Self {
        View {
            zoom: 1.0,
            offset: Vec2::ZERO,
            rect: egui::Rect::ZERO,
            fit: true,
            raster: Raster::default(),
            level_tag: BASE_TAG,
            drag_from: None,
            hover: None,
            pressed: false,
            lens: None,
            lens_power: LENS_POWER,
            lens_since: None,
            lens_quiet: false,
            lens_lifted: false,
        }
    }
}

impl View {
    /// Start over for a newly shown sheet: fit it to the window and drop its rasters.
    pub fn reset(&mut self) {
        self.fit = true;
        self.raster = Raster::default();
        self.drag_from = None;
        self.hover = None;
    }

    /// Draw the page again (its look changed), keeping the zoom and position.
    pub fn redraw(&mut self) {
        self.raster = Raster::default();
    }

    /// Fit the page to the window on the next frame.
    pub fn fit(&mut self) {
        self.fit = true;
    }

    pub fn to_screen(&self, p: Point) -> Pos2 {
        self.rect.min + self.offset + vec2(p[0] as f32, p[1] as f32) * self.zoom
    }

    pub fn to_page(&self, p: Pos2) -> Point {
        let v = (p - self.rect.min - self.offset) / self.zoom;
        [f64::from(v.x), f64::from(v.y)]
    }

    pub fn zoom_about(&mut self, pos: Pos2, factor: f32) {
        let zoom = (self.zoom * factor).clamp(0.02, 300.0);
        if !zoom.is_finite() {
            return;
        }
        let anchor = (pos - self.rect.min - self.offset) / self.zoom;
        self.offset = pos - self.rect.min - anchor * zoom;
        self.zoom = zoom;
    }

    /// Whether the page image is on screen yet.
    pub fn rendered(&self) -> bool {
        self.raster.base.is_some()
    }

    /// Whether the visible part has been rendered at the current zoom.
    pub fn sharp(&self) -> bool {
        self.raster.sharp
    }

    /// Whether the magnifier is held up.
    pub fn magnifying(&self) -> bool {
        self.lens.is_some()
    }

    /// How many times finer than the view the pointer is aimed: what the magnifier enlarges
    /// by while it is up, and 1 otherwise.
    pub fn aim(&self) -> f32 {
        match self.lens {
            Some(_) => (self.zoom * self.lens_power).clamp(0.02, 300.0) / self.zoom,
            None => 1.0,
        }
    }

    /// Whether the magnifier shows a render made for it.
    pub fn lens_sharp(&self) -> bool {
        self.lens.is_some() && self.raster.lens.is_some() && !self.raster.lens_pending
    }

    /// How many sharp tiles are held, and whether more are being rendered.
    pub fn tiles(&self) -> (usize, bool) {
        let held = self.raster.level.as_ref().map_or(0, |l| l.tiles.len());
        (held, self.raster.waiting)
    }
}

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn rgba(c: [u8; 3], a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], a)
}

/// The darkest a dark sheet gets: its background.
const DARK_PAPER: u8 = 18;

/// Turn a white sheet with dark linework into a dark sheet with light linework. Lightness is
/// flipped and hue kept, so a red line stays red. Pixels are premultiplied RGBA.
fn darken(rgba: &mut [u8]) {
    let lift = u32::from(255 - DARK_PAPER);
    for px in rgba.chunks_exact_mut(4) {
        // What is seen where the page is not fully opaque is white paper.
        let bare = 255 - u32::from(px[3]);
        let c = [px[0], px[1], px[2]].map(|v| (u32::from(v) + bare).min(255));
        let both = c[0].max(c[1]).max(c[2]) + c[0].min(c[1]).min(c[2]);
        for (out, v) in px.iter_mut().zip(c) {
            let flipped = 255 + v - both;
            *out = (u32::from(DARK_PAPER) + flipped * lift / 255) as u8;
        }
        px[3] = 255;
    }
}

/// The colour of tool guides: readable on white paper and on a dark sheet.
fn accent(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(90, 160, 255)
    } else {
        Color32::from_rgb(0, 90, 255)
    }
}

fn draw_outline(
    painter: &egui::Painter,
    view: &View,
    outline: &Outline,
    fill: Color32,
    stroke: Stroke,
) {
    match outline {
        Outline::Circle { center, radius } => {
            painter.circle(
                view.to_screen(*center),
                *radius as f32 * view.zoom,
                fill,
                stroke,
            );
        }
        Outline::Rect { rect } => {
            let r = egui::Rect::from_min_max(
                view.to_screen([rect[0], rect[1]]),
                view.to_screen([rect[2], rect[3]]),
            );
            painter.rect_filled(r, 0.0, fill);
            painter.rect_stroke(r, 0.0, stroke, StrokeKind::Middle);
        }
        Outline::Polygon { points } => {
            let corners: Vec<Pos2> = points.iter().map(|p| view.to_screen(*p)).collect();
            // Shading is worked out every frame; a polygon with a great many corners is only
            // outlined.
            if corners.len() <= 300 {
                let mut mesh = egui::Mesh::default();
                for p in &corners {
                    mesh.colored_vertex(*p, fill);
                }
                for [a, b, c] in triangles(&corners) {
                    mesh.add_triangle(a, b, c);
                }
                painter.add(Shape::mesh(mesh));
            }
            painter.add(Shape::closed_line(corners, stroke));
        }
    }
}

/// A polygon cut into triangles (corner numbers), by clipping ears. Corners may run either way
/// round and the polygon may be concave; one that crosses itself is filled only roughly.
fn triangles(p: &[Pos2]) -> Vec<[u32; 3]> {
    let cross = |a: Pos2, b: Pos2, c: Pos2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let area: f32 = (0..p.len())
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            a.x * b.y - b.x * a.y
        })
        .sum();
    let turn = if area >= 0.0 { 1.0 } else { -1.0 };
    let mut left: Vec<u32> = (0..p.len() as u32).collect();
    let mut out = Vec::new();
    let mut tries = 0;
    while left.len() > 3 && tries < 4 * p.len() * p.len() + 16 {
        tries += 1;
        let n = left.len();
        let ear = (0..n).find(|i| {
            let (a, b, c) = (left[(i + n - 1) % n], left[*i], left[(i + 1) % n]);
            let (pa, pb, pc) = (p[a as usize], p[b as usize], p[c as usize]);
            if cross(pa, pb, pc) * turn <= 0.0 {
                return false;
            }
            // No other corner may lie inside the ear.
            !left.iter().any(|q| {
                let q = *q;
                q != a && q != b && q != c && {
                    let x = p[q as usize];
                    cross(pa, pb, x) * turn >= 0.0
                        && cross(pb, pc, x) * turn >= 0.0
                        && cross(pc, pa, x) * turn >= 0.0
                }
            })
        });
        // A polygon that crosses itself may have no ear left: clip any corner to finish.
        let i = ear.unwrap_or(0);
        out.push([left[(i + n - 1) % n], left[i], left[(i + 1) % n]]);
        left.remove(i);
    }
    if let [a, b, c] = left[..] {
        out.push([a, b, c]);
    }
    out
}

fn message(painter: &egui::Painter, rect: egui::Rect, text: &str) {
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(16.0),
        Color32::from_gray(220),
    );
}

/// Text on a filled tag, centred on `pos`.
fn tag(painter: &egui::Painter, pos: Pos2, text: &str, fill: Color32) {
    let galley =
        painter.layout_no_wrap(text.to_string(), FontId::proportional(12.0), Color32::WHITE);
    let rect = Align2::CENTER_CENTER.anchor_size(pos, galley.size());
    painter.rect_filled(rect.expand2(vec2(4.0, 2.0)), 3.0, fill);
    painter.galley(rect.min, galley, Color32::WHITE);
}

/// The point halfway along a polyline.
fn halfway(path: &[Point]) -> Option<Point> {
    let total: f64 = path.windows(2).map(|w| dist(w[0], w[1])).sum();
    let mut left = total / 2.0;
    for w in path.windows(2) {
        let d = dist(w[0], w[1]);
        if d >= left && d > 0.0 {
            let t = left / d;
            return Some([
                w[0][0] + (w[1][0] - w[0][0]) * t,
                w[0][1] + (w[1][1] - w[0][1]) * t,
            ]);
        }
        left -= d;
    }
    path.first().copied()
}

fn dist(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Keep `p` on a horizontal, vertical or 45° line from `from`.
fn square(from: Point, p: Point) -> Point {
    let (dx, dy) = (p[0] - from[0], p[1] - from[1]);
    let step = std::f64::consts::FRAC_PI_4;
    let angle = (dy.atan2(dx) / step).round() * step;
    let len = dx * angle.cos() + dy * angle.sin();
    [from[0] + len * angle.cos(), from[1] + len * angle.sin()]
}

impl App {
    /// A length on a sheet for display: real if the sheet has a scale, else as drawn.
    pub fn fmt_points(&self, sheet: u64, points: f64) -> String {
        match self.job.real(sheet, points) {
            Some(v) => fmt_length(v, self.job.unit),
            None => format!("{:.2} in on sheet", points / 72.0),
        }
    }

    /// A shape's area, or its volume if it has a height or depth, for display.
    pub fn fmt_shape(&self, shape: &takeoff::job::Shape) -> String {
        match (self.job.quantity(shape), &shape.depth) {
            (Some(v), depth) => fmt_quantity(v, self.job.unit, depth.is_some()),
            (None, None) => format!("{:.2} sq in on sheet", shape.area() / 5184.0),
            (None, Some(_)) => "no scale".to_string(),
        }
    }

    /// An outline's size for display: a circle's radius, a rectangle's sides.
    fn fmt_size(&self, sheet: u64, outline: &Outline) -> String {
        match outline {
            Outline::Circle { radius, .. } => format!("r {}", self.fmt_points(sheet, *radius)),
            Outline::Rect { rect } => format!(
                "{} x {}",
                self.fmt_points(sheet, rect[2] - rect[0]),
                self.fmt_points(sheet, rect[3] - rect[1])
            ),
            Outline::Polygon { points } => format!(
                "{} corners, {} around",
                points.len(),
                self.fmt_points(sheet, outline.perimeter())
            ),
        }
    }
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let rect = resp.rect;
    app.view.rect = rect;
    app.view.pressed = resp.is_pointer_button_down_on();
    let Some(sheet) = app.current else {
        if app.platform.touch {
            // Nothing to look at yet: the one thing to do is offered where the sheet will be.
            let button = egui::Rect::from_center_size(rect.center(), vec2(240.0, 56.0));
            let label = egui::RichText::new("Add PDF drawings").size(20.0);
            if ui.put(button, egui::Button::new(label)).clicked() {
                crate::files::ask(app, crate::files::Ask::AddDrawings);
            }
            // Under it, where drawings come from: on as many lines as the screen needs.
            let from = if app.system.is_some() {
                "From iCloud Drive, this device or another app. Takeoffs has the ones you \
                 have started."
            } else {
                "From the app's folder. Takeoffs has the ones you have started."
            };
            let mut job = egui::text::LayoutJob::simple(
                from.to_string(),
                FontId::proportional(14.0),
                Color32::from_gray(200),
                (rect.width() - 32.0).max(120.0),
            );
            job.halign = egui::Align::Center;
            let galley = painter.layout_job(job);
            painter.galley(
                button.center_bottom() + vec2(0.0, 14.0),
                galley,
                Color32::from_gray(200),
            );
        } else {
            message(
                &painter,
                rect,
                "Add drawings to start (Add drawings…, or drop PDFs here).",
            );
        }
        return;
    };
    if let Some(e) = app.page_errors.get(&sheet) {
        message(&painter, rect, &format!("Couldn't read this sheet: {e}"));
        return;
    }
    let Some(loaded) = app.pages.get(&sheet).cloned() else {
        message(&painter, rect, "Reading the sheet…");
        app.load_page(sheet);
        return;
    };
    if app.revised() && app.show_changes {
        app.load_changes();
    }
    let page = &loaded.page;
    let size = vec2(page.width.max(1.0) as f32, page.height.max(1.0) as f32);
    if app.view.fit && rect.width() > 10.0 && rect.height() > 10.0 {
        app.view.zoom = (rect.width() / size.x).min(rect.height() / size.y) * 0.96;
        app.view.offset = (rect.size() - size * app.view.zoom) / 2.0;
        app.view.fit = false;
    }

    // ---- pan and zoom ----
    let hovered = ui.rect_contains_pointer(rect);
    // Its key held on its own holds a magnifier up under the pointer. A key pressed with it
    // makes it a shortcut instead, until it is let go.
    let shortcut = ui.input(|i| {
        i.events.iter().any(|e| match e {
            // The modifier keys arrive as keys too, and so does the magnifier's own: they are
            // not what makes a shortcut.
            egui::Event::Key {
                key, pressed: true, ..
            } => !keys::is_modifier(*key) && !app.keys.holds(Action::Magnify, *key),
            egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_) => true,
            _ => false,
        })
    });
    let key = app.keys.held(Action::Magnify, ui);
    if !key {
        app.view.lens_quiet = false;
    } else if shortcut {
        app.view.lens_quiet = true;
    }
    let now = ui.input(|i| i.time);
    let held = key && !app.view.lens_quiet && hovered && app.dialog.is_none();
    app.view.lens = None;
    if !held {
        app.view.lens_since = None;
    } else if now - *app.view.lens_since.get_or_insert(now) >= LENS_WAIT {
        app.view.lens = ui.input(|i| i.pointer.latest_pos());
    } else {
        ui.ctx().request_repaint_after_secs(LENS_WAIT as f32);
    }
    // Fingers and a pencil: who draws, what two fingers do, and the magnifier under a touch
    // that rests.
    // On a touch screen the sheet takes its taps and drags from there too, not from the
    // window (see [`crate::touch::Frame`]).
    let driven = app.platform.touch;
    let touch = if driven && app.dialog.is_none() {
        let at = ui.input(|i| i.pointer.latest_pos());
        // A box is dragged out with these, so a touch that rests is the start of one.
        let rests = !matches!(app.tool, Tool::Symbol | Tool::Region);
        app.touch.frame(ui, app.view.pressed, at, rests, rect)
    } else {
        crate::touch::Frame::default()
    };
    app.view.pressed |= touch.held;
    // The magnifier stays for the frame its touch is lifted, so the point is placed as it
    // was aimed: as near to things as it looked.
    let aimed = touch.loupe.or(touch.lifted);
    app.view.lens_lifted = aimed.is_some();
    if aimed.is_some() {
        app.view.lens = aimed;
    }
    if let Some((centre, moved, spread)) = touch.two {
        app.view.offset += moved;
        app.view.zoom_about(centre, spread);
    }
    // A finger that is not the tool, tapped twice: the whole sheet, or from the whole sheet
    // a closer look at where it tapped. As in the system's own viewers.
    if let Some(at) = touch.double_tap
        && (touch.finger_pan || app.tool == Tool::Select)
    {
        let whole = (rect.width() / size.x).min(rect.height() / size.y) * 0.96;
        if (app.view.zoom / whole - 1.0).abs() < 0.02 {
            app.view.zoom_about(at, 2.5);
        } else {
            app.view.fit();
        }
    }
    let lens = app.view.lens;
    // Fingers together are a gesture of their own, not a wheel turned: two have moved the
    // sheet already, and three are a swipe.
    if hovered && touch.two.is_none() && !touch.gesture {
        // Shift turns the wheel sideways, so with the magnifier up either way counts.
        let (scroll, pinch, pos) = ui.input(|i| {
            let d = i.smooth_scroll_delta;
            (
                if lens.is_some() { d.y + d.x } else { d.y },
                i.zoom_delta(),
                i.pointer.hover_pos(),
            )
        });
        let factor = pinch * (scroll * 0.004).exp();
        if (factor - 1.0).abs() <= 1e-4 || !factor.is_finite() {
        } else if lens.is_some() {
            // With the magnifier up, scrolling sets how far it enlarges.
            app.view.lens_power = (app.view.lens_power * factor).clamp(LENS_RANGE.0, LENS_RANGE.1);
        } else if let Some(pos) = pos {
            app.view.zoom_about(pos, factor);
        }
    }
    let space = app.keys.held(Action::Pan, ui);
    let other_button =
        resp.dragged_by(PointerButton::Middle) || resp.dragged_by(PointerButton::Secondary);
    let (held, went) = if driven {
        (touch.held, touch.moved)
    } else {
        (resp.dragged_by(PointerButton::Primary), resp.drag_delta())
    };
    let primary = held && (app.tool == Tool::Select || space || touch.finger_pan);
    // Two fingers have moved the sheet already, and a touch holding the magnifier up aims.
    let panning = (other_button || primary) && touch.two.is_none() && aimed.is_none();
    if panning {
        app.view.offset += if other_button {
            resp.drag_delta()
        } else {
            went
        };
    }

    // ---- the page ----
    raster(app, ui, sheet, size, lens);
    let ppp = ui.ctx().pixels_per_point();
    paint_page(app, &painter, rect, size, ppp, false);
    if app.view.raster.base.is_none()
        && let Some(e) = &app.view.raster.error
    {
        message(&painter, rect, &format!("Couldn't draw this sheet: {e}"));
    }

    // ---- pointer ----
    // A finger is nowhere once it is lifted: where it was let go stands in for that frame,
    // so that what it was dragging ends there.
    let pointer = if touch.tools_off {
        None
    } else if hovered {
        ui.input(|i| i.pointer.latest_pos())
    } else {
        touch.released()
    };
    let snapping = matches!(app.tool, Tool::Measure | Tool::Calibrate)
        && !app.keys.held(Action::NoSnap, ui)
        && !app.sticky_no_snap;
    let square_held = app.keys.held(Action::Square, ui) || app.sticky_square;
    // With the magnifier up the pointer is aimed in what it shows, so how near counts as
    // "on" a point or a line is measured there: points can be set as close as they look.
    let fine = app.view.aim();
    let radius = 9.0 / f64::from(app.view.zoom * fine);
    let place = |app: &App, pos: Pos2| -> Snap {
        let raw = app.view.to_page(pos);
        let free = Snap {
            point: raw,
            kind: SnapKind::Free,
        };
        match (app.tool, app.measure.last()) {
            (Tool::Measure, Some(last)) if square_held => Snap {
                point: square(*last, raw),
                ..free
            },
            _ if snapping => loaded.snapper.snap(page, raw, radius),
            _ => free,
        }
    };
    app.view.hover = pointer.map(|p| place(app, p));
    if hovered && app.tool != Tool::Select && !panning {
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
    }

    overlays(app, &painter, sheet);
    if let Some(at) = lens {
        magnify(app, ui, &painter, sheet, size, at);
    }

    // ---- tools ----
    if touch.tools_off {
        // Fingers are moving the sheet: what a first finger began is not carried through.
        if app.view.drag_from.take().is_some() && app.tool == Tool::Measure {
            app.measure.clear();
        }
        app.moving = None;
        return;
    }
    // A click: or a touch lifted with the magnifier up, which was aiming however far it went.
    // And a drag of the tool: where it began, and whether it has just ended.
    let (click, drag_start, drag_stop) = if driven {
        (
            // A press let go within one frame is over before the touches are looked at:
            // the window's own click stands for it.
            touch.lifted.or(touch.tap).or_else(|| {
                resp.clicked()
                    .then(|| resp.interact_pointer_pos())
                    .flatten()
            }),
            touch.drag_started,
            touch.drag_stopped.is_some(),
        )
    } else {
        (
            resp.clicked()
                .then(|| resp.interact_pointer_pos())
                .flatten(),
            resp.drag_started_by(PointerButton::Primary)
                .then(|| ui.input(|i| i.pointer.press_origin()))
                .flatten(),
            resp.drag_stopped_by(PointerButton::Primary),
        )
    };
    // What is offered over the sheet is put away by a tap beside it, which does nothing else.
    let click = if click.is_some() && (app.offer.is_some() || app.palette.is_some()) {
        app.offer = None;
        app.palette = None;
        None
    } else {
        click
    };
    match app.tool {
        Tool::Select => {
            if let Some(pos) = click {
                let at = app.view.to_page(pos);
                let reach = 6.0 / f64::from(app.view.zoom * fine);
                app.selected = app
                    .job
                    .run_at(sheet, at, reach)
                    .or_else(|| app.job.shape_at(sheet, at, reach / 2.0));
                app.selected_region = None;
                if let Some((item, _)) = app.selected {
                    app.active = Some(item);
                    app.status =
                        "Measurement selected. Name it in the list on the right; Delete removes it."
                            .into();
                } else if let Some((item, name)) = app.job.items.iter().find_map(|i| {
                    // A counted symbol: its item becomes the one being worked on.
                    let reach = app.job.mark_radius(i.id).max(reach);
                    let mark = app.job.mark_at(i.id, sheet, at, reach)?;
                    (!i.hidden && !mark.excluded).then(|| (i.id, i.name.clone()))
                }) {
                    app.active = Some(item);
                    app.status = format!(
                        "{name}. Choose Add / remove{} to correct its count.",
                        app.keys.hint(Action::Count)
                    );
                } else if let Some(region) = app.job.region_at(sheet, at) {
                    app.selected_region = Some(region.id);
                    app.status = "Region selected. Delete removes it.".into();
                }
            }
        }
        Tool::Region if !space => {
            if let Some(origin) = drag_start {
                app.view.drag_from = Some(app.view.to_page(origin));
            }
            if drag_stop && let (Some(a), Some(b)) = (app.view.drag_from.take(), app.view.hover) {
                let b = b.point;
                let r = [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[0].max(b[0]),
                    a[1].max(b[1]),
                ];
                if r[2] - r[0] > 2.0 && r[3] - r[1] > 2.0 {
                    app.draw_region(r);
                } else {
                    app.status = "Drag a box around the part of the sheet.".into();
                }
            }
            // A click on a region selects it, so Delete removes it without changing tools.
            if let Some(pos) = click {
                let at = app.view.to_page(pos);
                app.selected_region = app.job.region_at(sheet, at).map(|r| r.id);
                app.status = if app.selected_region.is_some() {
                    "Region selected. Delete removes it.".into()
                } else {
                    app.region.hint().into()
                };
            }
        }
        Tool::Symbol if !space => {
            if let Some(origin) = drag_start {
                app.view.drag_from = Some(app.view.to_page(origin));
            }
            if drag_stop && let (Some(a), Some(b)) = (app.view.drag_from.take(), app.view.hover) {
                let b = b.point;
                let r = [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[0].max(b[0]),
                    a[1].max(b[1]),
                ];
                if r[2] - r[0] > 2.0 && r[3] - r[1] > 2.0 {
                    app.pick_symbol(r);
                } else {
                    app.status = "Drag a box around the symbol.".into();
                }
            }
        }
        Tool::Count => {
            if let Some(pos) = click {
                app.tap_count(app.view.to_page(pos), pos);
            }
            // Dragging a highlight moves it.
            if !space
                && let Some(item) = app.active
                && let Some(from) = drag_start
            {
                let at = app.view.to_page(from);
                let reach = app.job.mark_radius(item);
                app.moving = app
                    .job
                    .mark_at(item, sheet, at, reach)
                    .filter(|m| !m.excluded)
                    .map(|m| (m.id, [m.at[0] - at[0], m.at[1] - at[1]]));
            }
            if drag_stop
                && let Some((mark, grab)) = app.moving.take()
                && let Some(h) = app.view.hover
            {
                app.move_mark(mark, [h.point[0] + grab[0], h.point[1] + grab[1]]);
            }
        }
        Tool::Measure if app.mode.polygon() => {
            if let Some(pos) = click
                && app.dialog.is_none()
            {
                let p = place(app, pos).point;
                let near = |q: &Point| app.view.to_screen(*q).distance(pos) * fine < 7.0;
                // A click on the first corner closes the polygon; so does one on the last
                // corner again (the second click of a double-click).
                let closes = app.measure.len() >= 3
                    && (app.measure.first().is_some_and(near)
                        || app.measure.last().is_some_and(near));
                if closes {
                    app.finish_polygon();
                } else if !app.measure.last().is_some_and(near) {
                    app.measure.push(p);
                }
            }
            if resp.double_clicked() && app.measure.len() >= 3 {
                app.finish_polygon();
            }
        }
        Tool::Measure if app.mode != Mode::Line => {
            // Two points make the shape: click and click, or press, drag and release.
            let mut end = None;
            if let Some(pos) = click
                && app.dialog.is_none()
            {
                let p = place(app, pos).point;
                match app.measure.first().copied() {
                    Some(a) => end = Some((a, p)),
                    None => app.measure.push(p),
                }
            }
            if !space
                && app.measure.is_empty()
                && let Some(from) = drag_start
            {
                let p = place(app, from).point;
                app.measure.push(p);
                app.view.drag_from = Some(p);
            }
            if drag_stop
                && let Some(a) = app.view.drag_from.take()
                && let Some(h) = app.view.hover
            {
                end = Some((a, h.point));
            }
            if let Some((a, b)) = end {
                app.measure.clear();
                app.finish_shape(a, b);
            }
        }
        Tool::Measure => {
            if let Some(pos) = click {
                let p = place(app, pos).point;
                // A click on the last point again (the second click of a double-click, too)
                // finishes the run instead of adding a point.
                let again = app
                    .measure
                    .last()
                    .is_some_and(|last| app.view.to_screen(*last).distance(pos) * fine < 6.0);
                if !again {
                    app.measure.push(p);
                } else if app.measure.len() >= 2 {
                    app.finish_measure();
                }
            }
            if resp.double_clicked() {
                app.finish_measure();
            }
        }
        Tool::Trace => {
            if let Some(pos) = click {
                app.trace_at(app.view.to_page(pos), 6.0 / f64::from(app.view.zoom * fine));
            }
        }
        Tool::Calibrate => {
            if let Some(pos) = click
                && app.dialog.is_none()
            {
                let p = place(app, pos).point;
                app.click_calibrate(p);
            }
        }
        Tool::Symbol | Tool::Region => {}
    }
}

/// The sheet as rendered so far, placed by the view: the paper, the whole-page render, and
/// the sharp tiles over it (and, in the magnifier, the render made for it). Only what
/// touches `seen` is drawn.
fn paint_page(
    app: &App,
    painter: &egui::Painter,
    seen: egui::Rect,
    size: Vec2,
    ppp: f32,
    lens: bool,
) {
    let view = &app.view;
    let page_rect = egui::Rect::from_min_size(view.rect.min + view.offset, size * view.zoom);
    let paper = if app.dark {
        Color32::from_gray(DARK_PAPER)
    } else {
        Color32::WHITE
    };
    painter.rect_filled(page_rect, 0.0, paper);
    let uv = egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if let Some(tex) = &view.raster.base {
        painter.image(tex.id(), page_rect, uv, Color32::WHITE);
    }
    // At their own zoom the sharp parts are set on whole pixels, so they show exactly as
    // rendered and meet without a seam.
    let whole = ((page_rect.min.to_vec2() * ppp).round() / ppp).to_pos2();
    let scale = view.zoom * ppp;
    let tiles = [&view.raster.stale, &view.raster.level]
        .into_iter()
        .flatten()
        .flat_map(|l| l.tiles.values().map(|(tex, part)| (tex, part, l.scale)));
    let patch = view
        .raster
        .lens
        .as_ref()
        .filter(|_| lens)
        .map(|(tex, part, s)| (tex, part, *s));
    for (tex, part, s) in tiles.chain(patch) {
        let exact = (s - scale).abs() <= s * 1e-5;
        let origin = if exact { whole } else { page_rect.min };
        let on_screen = egui::Rect::from_min_max(
            origin + part.min.to_vec2() * view.zoom,
            origin + part.max.to_vec2() * view.zoom,
        );
        if on_screen.intersects(seen) {
            painter.image(tex.id(), on_screen, uv, Color32::WHITE);
        }
    }
}

/// Where the magnifier goes when a finger or pencil holds it up: clear of the hand, above the
/// touch where there is room, else beside it or below, and within the sheet's part of the
/// window.
fn lifted(at: Pos2, canvas: egui::Rect) -> Pos2 {
    let half = LENS_SIDE / 2.0 + 4.0;
    let away = LENS_SIDE / 2.0 + 44.0;
    let room = canvas.shrink(half);
    let within = |p: Pos2| {
        pos2(
            p.x.clamp(room.left(), room.right().max(room.left())),
            p.y.clamp(room.top(), room.bottom().max(room.top())),
        )
    };
    [
        vec2(0.0, -away),
        vec2(-away, 0.0),
        vec2(away, 0.0),
        vec2(0.0, away),
    ]
    .into_iter()
    .map(|by| at + by)
    .find(|p| room.contains(*p))
    // Nowhere clear of it (a small window): as far above as it will go.
    .unwrap_or_else(|| within(at + vec2(0.0, -away)))
}

/// The magnifier: what is around the pointer, sheet and takeoff alike, drawn larger in a
/// frame centred on it. The point under the pointer stays under it.
fn magnify(
    app: &mut App,
    ui: &egui::Ui,
    painter: &egui::Painter,
    sheet: u64,
    size: Vec2,
    at: Pos2,
) {
    let ppp = ui.ctx().pixels_per_point();
    // Under the pointer, or clear of the finger that holds it up: above it where there is
    // room, below it where there is not, and within the sheet's part of the window.
    let centre = if app.view.lens_lifted {
        lifted(at, app.view.rect)
    } else {
        at
    };
    let frame = egui::Rect::from_center_size(centre, Vec2::splat(LENS_SIDE));
    let frame = egui::Rect::from_min_max(
        ((frame.min.to_vec2() * ppp).round() / ppp).to_pos2(),
        ((frame.max.to_vec2() * ppp).round() / ppp).to_pos2(),
    );
    let inside = painter.with_clip_rect(frame.intersect(app.view.rect));
    inside.rect_filled(frame, 0.0, ui.visuals().panel_fill);
    // Everything is placed by the view, so the view is the magnifier's while it is drawn.
    let (zoom, offset) = (app.view.zoom, app.view.offset);
    app.view.zoom_about(at, app.view.lens_power);
    app.view.offset += centre - at;
    paint_page(app, &inside, frame, size, ppp, true);
    overlays(app, &inside, sheet);
    let power = app.view.zoom / zoom;
    app.view.zoom = zoom;
    app.view.offset = offset;
    let dark = ui.visuals().dark_mode;
    if app.view.lens_lifted {
        // The point that is aimed at, since the fingertip is not there to show it.
        let stroke = Stroke::new(1.0, accent(dark));
        for (a, b) in [
            (vec2(-14.0, 0.0), vec2(-4.0, 0.0)),
            (vec2(4.0, 0.0), vec2(14.0, 0.0)),
            (vec2(0.0, -14.0), vec2(0.0, -4.0)),
            (vec2(0.0, 4.0), vec2(0.0, 14.0)),
        ] {
            inside.line_segment([frame.center() + a, frame.center() + b], stroke);
        }
    }
    painter.rect_stroke(
        frame.expand(1.5),
        2.0,
        Stroke::new(1.0, Color32::from_black_alpha(if dark { 160 } else { 70 })),
        StrokeKind::Outside,
    );
    painter.rect_stroke(
        frame,
        2.0,
        Stroke::new(1.5, accent(dark)),
        StrokeKind::Outside,
    );
    tag(
        painter,
        frame.left_bottom() + vec2(22.0, -14.0),
        &format!("{power:.1}×"),
        accent(dark),
    );
}

/// Ask the renderer for what the view needs and take in what it has finished. `lens` is where
/// the magnifier is held up, when it is.
fn raster(app: &mut App, ui: &egui::Ui, sheet: u64, size: Vec2, lens: Option<Pos2>) {
    let Some((file, index)) = app.job.sheet(sheet).map(|s| (s.file.clone(), s.page)) else {
        return;
    };
    // Only the drawing on screen keeps tile renderers.
    for (other, doc) in &mut app.docs {
        if *other != file {
            doc.lanes.clear();
            doc.lens = None;
        }
    }
    // The drawing may have been let go while its page was still being read (a sheet removed
    // and put back, or another takeoff opened): open it again, or the sheet stays blank.
    if let Err(e) = app.doc(&file) {
        app.page_errors.insert(sheet, e);
        return;
    }
    let Some(doc) = app.docs.get_mut(&file) else {
        return;
    };
    let dark = app.dark;
    let (tile_limit, lanes) = (app.platform.tile_limit, app.platform.lanes);
    let view = &mut app.view;
    let ctx = ui.ctx();
    let limit = ctx.input(|i| i.max_texture_side);
    let texture = |r: &pdfcraft_render::RenderedPage, name: &str| -> Option<TextureHandle> {
        let (w, h) = (r.width as usize, r.height as usize);
        if w == 0 || h == 0 || w > limit || h > limit || r.rgba.len() != w * h * 4 {
            return None;
        }
        let image = if dark {
            let mut pixels = r.rgba.clone();
            darken(&mut pixels);
            egui::ColorImage::from_rgba_premultiplied([w, h], &pixels)
        } else {
            egui::ColorImage::from_rgba_premultiplied([w, h], &r.rgba)
        };
        Some(ctx.load_texture(name, image, TextureOptions::LINEAR))
    };

    // ---- the whole page, modestly ----
    while let Some(r) = doc.pool.try_recv() {
        if r.request.page != index || r.request.tag != BASE_TAG {
            continue;
        }
        if let Some(e) = r.error {
            view.raster.error = Some(e);
        } else if let Some(t) = texture(&r, "sheet") {
            view.raster.base = Some(t);
        }
    }
    // A texture larger than the graphics card allows can't be shown at all.
    let max_side = limit.clamp(256, 4096) as u32;
    let base_scale = ((BASE_SIDE.min(max_side as f32) - 1.0) / size.x.max(size.y)).min(4.0);
    if !view.raster.base_asked {
        view.raster.base_asked = true;
        doc.pool.set_queue(vec![RenderRequest {
            page: index,
            kind: RequestKind::Pixels,
            tile: None,
            scale: base_scale,
            tag: BASE_TAG,
        }]);
    }

    // ---- sharp tiles ----
    let tile = TILE.min(max_side);
    // Finished tiles first: a renderer is free again whatever became of its tile.
    let mut taken = 0;
    for lane in &mut doc.lanes {
        if taken >= TILES_PER_FRAME {
            break;
        }
        let Some(r) = lane.pool.try_recv() else {
            continue;
        };
        lane.job = None;
        taken += 1;
        let (Some(level), Some(t)) = (&mut view.raster.level, r.request.tile) else {
            continue;
        };
        if r.request.tag != level.tag || r.request.page != index {
            continue;
        }
        let key = (t.x / tile, t.y / tile);
        match texture(&r, "sheet-tile") {
            Some(tex) if r.error.is_none() => {
                let s = level.scale;
                let part = egui::Rect::from_min_size(
                    pos2(t.x as f32 / s, t.y as f32 / s),
                    vec2(r.width as f32, r.height as f32) / s,
                );
                level.tiles.insert(key, (tex, part));
            }
            _ => {
                level.failed.insert(key);
            }
        }
    }

    let wanted = (view.zoom * ctx.pixels_per_point()).min(400.0);
    let now = ctx.input(|i| i.time);
    if view.raster.zoom_seen != Some(view.zoom) {
        view.raster.zoom_seen = Some(view.zoom);
        view.raster.zoomed_at = now;
    }
    view.raster.sharp = false;
    if wanted <= base_scale * 1.15 {
        // The whole-page render is sharp enough here.
        view.raster.level = None;
        view.raster.stale = None;
    } else if view.raster.level.as_ref().is_none_or(|l| l.scale != wanted) {
        // A new zoom: start its level once the zooming stops, and show the old one meanwhile.
        if now - view.raster.zoomed_at >= SETTLE {
            if let Some(old) = view.raster.level.take()
                && !old.tiles.is_empty()
            {
                view.raster.stale = Some(old);
            }
            view.level_tag += 1;
            view.raster.level = Some(Level {
                tag: view.level_tag,
                scale: wanted,
                tiles: HashMap::new(),
                failed: HashSet::new(),
            });
        } else {
            ctx.request_repaint_after_secs(SETTLE as f32);
        }
    }

    let mut waiting = taken >= TILES_PER_FRAME;
    if let Some(level) = &mut view.raster.level
        && level.scale == wanted
    {
        let s = level.scale;
        // The page and the part of it in view, in this level's pixels.
        let page = [(size.x * s).ceil().max(1.0), (size.y * s).ceil().max(1.0)];
        let lo = [
            -view.offset.x / view.zoom * s,
            -view.offset.y / view.zoom * s,
        ];
        let hi = [
            (view.rect.width() - view.offset.x) / view.zoom * s,
            (view.rect.height() - view.offset.y) / view.zoom * s,
        ];
        let in_view = (0..2).all(|i| hi[i] > 0.0 && lo[i] < page[i]);
        if in_view {
            let last = [0, 1].map(|i| (page[i] as u32 - 1) / tile);
            let first = [0, 1].map(|i| (lo[i].max(0.0) as u32 / tile).min(last[i]));
            let end = [0, 1].map(|i| ((hi[i].max(1.0) as u32 - 1) / tile).min(last[i]));
            let seen = |x: u32, y: u32| {
                (first[0]..=end[0]).contains(&x) && (first[1]..=end[1]).contains(&y)
            };
            let centre = [0, 1].map(|i| (lo[i] + hi[i]) / 2.0 / tile as f32 - 0.5);
            let far = |x: u32, y: u32| {
                let (dx, dy) = (x as f32 - centre[0], y as f32 - centre[1]);
                dx * dx + dy * dy
            };
            // What is in view, and one tile further each way so that panning finds it drawn.
            let mut missing: Vec<(bool, f32, u32, u32)> = Vec::new();
            let mut sharp = true;
            for y in first[1].saturating_sub(1)..=(end[1] + 1).min(last[1]) {
                for x in first[0].saturating_sub(1)..=(end[0] + 1).min(last[0]) {
                    if level.tiles.contains_key(&(x, y)) || level.failed.contains(&(x, y)) {
                        continue;
                    }
                    sharp &= !seen(x, y);
                    if !doc.lanes.iter().any(|l| l.job == Some((level.tag, x, y))) {
                        missing.push((!seen(x, y), far(x, y), x, y));
                    }
                }
            }
            view.raster.sharp = sharp;
            if sharp {
                view.raster.stale = None;
            }
            if !missing.is_empty() && doc.lanes.is_empty() {
                let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
                for _ in 0..threads.saturating_sub(2).clamp(2, lanes.max(2)) {
                    doc.lanes.push(Lane {
                        pool: RenderPool::new(doc.bytes.clone(), 1, RenderConfig::default()),
                        job: None,
                    });
                }
            }
            missing.sort_by(|a, b| {
                (a.0, a.1)
                    .partial_cmp(&(b.0, b.1))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let mut missing = missing.into_iter();
            for lane in doc.lanes.iter_mut().filter(|l| l.job.is_none()) {
                let Some((_, _, x, y)) = missing.next() else {
                    break;
                };
                let (px, py) = (x * tile, y * tile);
                lane.job = Some((level.tag, x, y));
                lane.pool.set_queue(vec![RenderRequest {
                    page: index,
                    kind: RequestKind::Pixels,
                    tile: Some(Tile {
                        x: px,
                        y: py,
                        w: tile.min(page[0] as u32 - px),
                        h: tile.min(page[1] as u32 - py),
                    }),
                    scale: s,
                    tag: level.tag,
                }]);
            }
            waiting |= doc
                .lanes
                .iter()
                .any(|l| l.job.is_some_and(|j| j.0 == level.tag));
            // Keep the nearest tiles when there are too many.
            if level.tiles.len() > tile_limit {
                let mut keys: Vec<(u32, u32)> = level.tiles.keys().copied().collect();
                keys.sort_by(|a, b| far(b.0, b.1).total_cmp(&far(a.0, a.1)));
                for key in keys.into_iter().take(level.tiles.len() - tile_limit) {
                    if !seen(key.0, key.1) {
                        level.tiles.remove(&key);
                    }
                }
            }
        }
    }

    // ---- the magnifier ----
    // What it shows is finer than the view's own tiles, so the part of the page around the
    // pointer is rendered for it: three times its width, so it can move a way before the
    // next render. Until that arrives it enlarges what the view has.
    if let Some(pool) = &doc.lens {
        while let Some(r) = pool.try_recv() {
            let Some(t) = r.request.tile else { continue };
            let s = r.request.scale;
            let part = egui::Rect::from_min_size(
                pos2(t.x as f32 / s, t.y as f32 / s),
                vec2(t.w as f32, t.h as f32) / s,
            );
            if view.raster.lens_asked == Some((part, s)) {
                view.raster.lens_pending = false;
            }
            if r.request.page == index
                && r.error.is_none()
                && let Some(tex) = texture(&r, "sheet-lens")
            {
                view.raster.lens = Some((tex, part, s));
            }
        }
    }
    match lens {
        None => {
            view.raster.lens = None;
            view.raster.lens_asked = None;
            view.raster.lens_pending = false;
        }
        Some(at) => {
            let z = (view.zoom * view.lens_power).clamp(0.02, 300.0);
            let s = (z * ctx.pixels_per_point()).min(400.0);
            let centre = ((at - view.rect.min - view.offset) / view.zoom).to_pos2();
            let page = egui::Rect::from_min_size(Pos2::ZERO, size);
            let need =
                egui::Rect::from_center_size(centre, Vec2::splat(LENS_SIDE / z)).intersect(page);
            let side = ((LENS_SIDE / z * 3.0 * s).ceil() as u32).min(max_side);
            // Nothing to render when the view's own renders are as fine, the pointer is off
            // the page, or the graphics card can't take a texture the size of the magnifier.
            let fine = s <= base_scale * 1.15 || s <= wanted;
            let able = side as f32 >= LENS_SIDE / z * s;
            let covers = |part: &egui::Rect, scale: f32| scale == s && part.contains_rect(need);
            let have = |held: Option<(&egui::Rect, f32)>| held.is_some_and(|(p, ps)| covers(p, ps));
            if need.is_positive()
                && !fine
                && able
                && !have(view.raster.lens.as_ref().map(|(_, p, ps)| (p, *ps)))
                && !have(view.raster.lens_asked.as_ref().map(|(p, ps)| (p, *ps)))
            {
                let px = [
                    (size.x * s).ceil().max(1.0) as u32,
                    (size.y * s).ceil().max(1.0) as u32,
                ];
                let c = [centre.x * s, centre.y * s];
                let lo = [0, 1].map(|i| {
                    let most = px[i].saturating_sub(side);
                    ((c[i] - side as f32 / 2.0).floor().max(0.0) as u32).min(most)
                });
                let (w, h) = (side.min(px[0] - lo[0]), side.min(px[1] - lo[1]));
                let bytes = &doc.bytes;
                let pool = doc.lens.get_or_insert_with(|| {
                    RenderPool::new(bytes.clone(), 1, RenderConfig::default())
                });
                pool.set_queue(vec![RenderRequest {
                    page: index,
                    kind: RequestKind::Pixels,
                    tile: Some(Tile {
                        x: lo[0],
                        y: lo[1],
                        w,
                        h,
                    }),
                    scale: s,
                    tag: LENS_TAG,
                }]);
                view.raster.lens_asked = Some((
                    egui::Rect::from_min_size(
                        pos2(lo[0] as f32 / s, lo[1] as f32 / s),
                        vec2(w as f32, h as f32) / s,
                    ),
                    s,
                ));
                view.raster.lens_pending = true;
            }
            waiting |= view.raster.lens_pending;
        }
    }
    view.raster.waiting = waiting;
    if view.raster.base.is_none() && view.raster.error.is_none() || waiting {
        ctx.request_repaint_after_secs(0.016);
    }
}

/// The name of the measurement or counted symbol at a point on the sheet, and its colour.
fn name_at(app: &App, sheet: u64, at: Point) -> Option<(String, [u8; 3])> {
    let reach = 6.0 / f64::from(app.view.zoom);
    if let Some((item, run)) = app.job.run_at(sheet, at, reach) {
        let item = app.job.item(item)?;
        let run = item.length()?.runs.iter().find(|r| r.id == run)?;
        let text = if run.name.is_empty() {
            item.name.clone()
        } else {
            format!("{}: {}", item.name, run.name)
        };
        return Some((text, item.color));
    }
    if let Some((item, shape)) = app.job.shape_at(sheet, at, reach / 2.0) {
        let item = app.job.item(item)?;
        let shape = item.shapes()?.iter().find(|s| s.id == shape)?;
        let text = if shape.name.is_empty() {
            item.name.clone()
        } else {
            format!("{}: {}", item.name, shape.name)
        };
        return Some((text, item.color));
    }
    app.job.items.iter().filter(|i| !i.hidden).find_map(|item| {
        let radius = app.job.mark_radius(item.id).max(reach);
        app.job
            .mark_at(item.id, sheet, at, radius)
            .filter(|m| !m.excluded)?;
        Some((item.name.clone(), item.color))
    })
}

/// A revision cloud around a box on screen: a run of arcs bulging outward along each edge.
/// Only the arcs near `seen` are drawn, so a box far larger than the window costs nothing.
fn cloud(painter: &egui::Painter, r: egui::Rect, seen: egui::Rect, stroke: Stroke) {
    const STEP: f32 = 16.0;
    let seen = seen.expand(STEP);
    if !seen.intersects(r.expand(STEP)) {
        return;
    }
    // Clockwise on screen, so (dy, -dx) of each edge's direction points out of the box.
    let corners = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
    ];
    for k in 0..4 {
        let (a, b) = (corners[k], corners[(k + 1) % 4]);
        let length = a.distance(b);
        if length < 0.5 {
            continue;
        }
        let d = (b - a) / length;
        let out = vec2(d.y, -d.x);
        let count = (length / STEP).round().max(1.0);
        let width = length / count;
        // The stretch of this edge that is in view.
        let along = |p: Pos2| (p - a).dot(d);
        let (s0, s1) = (along(seen.min), along(seen.max));
        let across = |p: Pos2| (p - a).dot(out);
        let (c0, c1) = (across(seen.min), across(seen.max));
        if c0.min(c1) > width || c0.max(c1) < 0.0 {
            continue;
        }
        let first = (s0.min(s1) / width).floor().clamp(0.0, count) as usize;
        let last = (s0.max(s1) / width).ceil().clamp(0.0, count) as usize;
        let mut points: Vec<Pos2> = Vec::with_capacity((last.saturating_sub(first)) * 8 + 1);
        for i in first..last {
            let from = a + d * (width * i as f32);
            for j in 0..8 {
                let t = std::f32::consts::PI * j as f32 / 8.0;
                points.push(
                    from + d * (width / 2.0 * (1.0 - t.cos())) + out * (width * 0.42 * t.sin()),
                );
            }
        }
        if last > first {
            points.push(a + d * (width * last as f32));
            painter.add(Shape::line(points, stroke));
        }
    }
}

/// Everything taken off the current sheet, and whatever a tool is in the middle of.
fn overlays(app: &App, painter: &egui::Painter, sheet: u64) {
    let view = &app.view;
    let to = |p: Point| view.to_screen(p);
    // What is on screen, with a margin for strokes and highlights that stand out from what
    // they mark: what is wholly outside it is not drawn. A big sheet can carry thousands of
    // marks and runs, and only a part of it is on screen when zoomed in.
    let seen = view.rect.expand(40.0);
    let shown = {
        let (a, b) = (view.to_page(seen.min), view.to_page(seen.max));
        [a[0], a[1], b[0], b[1]]
    };
    let in_sight = |path: &[Point]| {
        let mut r = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for p in path {
            r = [
                r[0].min(p[0]),
                r[1].min(p[1]),
                r[2].max(p[0]),
                r[3].max(p[1]),
            ];
        }
        r[0] <= shown[2] && r[2] >= shown[0] && r[1] <= shown[3] && r[3] >= shown[1]
    };

    // What a revision changed, under the takeoff.
    if app.show_changes
        && let Some(diff) = app.changes()
    {
        let mut drawn = 0;
        for (lines, color) in [
            (&diff.removed, Color32::from_rgb(225, 45, 45)),
            (&diff.added, Color32::from_rgb(0, 165, 80)),
        ] {
            for l in lines {
                let (a, b) = (to(l[0]), to(l[1]));
                if drawn < 40_000 && seen.intersects(egui::Rect::from_two_pos(a, b)) {
                    painter.line_segment([a, b], Stroke::new(2.2, color));
                    drawn += 1;
                }
            }
        }
        for (rects, color) in [
            (&diff.removed_text, Color32::from_rgb(225, 45, 45)),
            (&diff.added_text, Color32::from_rgb(0, 165, 80)),
        ] {
            for r in rects {
                let r = egui::Rect::from_min_max(to([r[0], r[1]]), to([r[2], r[3]]));
                painter.rect_filled(r, 0.0, color.gamma_multiply(0.3));
            }
        }
        let cloud = Color32::from_rgb(240, 140, 0);
        for b in &diff.boxes {
            let r = egui::Rect::from_min_max(to([b[0], b[1]]), to([b[2], b[3]])).expand(3.0);
            if seen.intersects(r) {
                painter.rect_stroke(r, 6.0, Stroke::new(1.6, cloud), StrokeKind::Outside);
            }
        }
    }

    // Parts also drawn on another sheet, while they are being offered.
    if let Some(crate::Dialog::Overlaps { list }) = &app.dialog {
        for o in list.iter().filter(|o| o.found.sheet == sheet) {
            let r = egui::Rect::from_min_max(
                to([o.found.rect[0], o.found.rect[1]]),
                to([o.found.rect[2], o.found.rect[3]]),
            );
            // Ticked: clouded, as it will be once left out. Unticked: a plain thin box.
            let color = Color32::from_rgb(215, 60, 60);
            if o.apply {
                cloud(painter, r, view.rect, Stroke::new(2.0, color));
            } else {
                painter.rect_stroke(r, 0.0, Stroke::new(1.0, color), StrokeKind::Outside);
            }
            let other = app.job.sheet(o.found.other).map_or("", |s| s.name.as_str());
            let text = format!("also on {other}: grids {}", o.grids());
            let galley = painter.layout_no_wrap(text, FontId::proportional(12.0), Color32::WHITE);
            let at = r.left_top() + vec2(3.0, 3.0);
            let back = egui::Rect::from_min_size(at, galley.size()).expand2(vec2(4.0, 2.0));
            painter.rect_filled(back, 3.0, color);
            painter.galley(at, galley, Color32::WHITE);
        }
    }

    // Zones and count regions.
    for region in app.job.regions.iter().filter(|r| r.sheet == sheet) {
        let r = egui::Rect::from_min_max(
            to([region.rect[0], region.rect[1]]),
            to([region.rect[2], region.rect[3]]),
        );
        let (color, label) = match &region.kind {
            RegionKind::Zone { name } => (accent(app.dark), name.clone()),
            RegionKind::Exclude => (Color32::from_rgb(215, 60, 60), "not counted".to_string()),
            RegionKind::Only => (
                Color32::from_rgb(40, 150, 80),
                "count only here".to_string(),
            ),
        };
        let selected = app.selected_region == Some(region.id);
        if selected {
            painter.rect_filled(r, 0.0, color.gamma_multiply(0.22));
        }
        if matches!(region.kind, RegionKind::Exclude) {
            // What is left out of the count is clouded, with nothing highlighted inside it.
            cloud(
                painter,
                r,
                view.rect,
                Stroke::new(if selected { 3.0 } else { 2.0 }, color),
            );
        } else {
            let edge = [
                r.left_top(),
                r.right_top(),
                r.right_bottom(),
                r.left_bottom(),
                r.left_top(),
            ];
            painter.extend(Shape::dashed_line(
                &edge,
                Stroke::new(if selected { 2.6 } else { 1.4 }, color),
                7.0,
                4.0,
            ));
        }
        let galley = painter.layout_no_wrap(label, FontId::proportional(12.0), Color32::WHITE);
        let at = r.left_top() + vec2(3.0, 3.0);
        let back = egui::Rect::from_min_size(at, galley.size()).expand2(vec2(4.0, 2.0));
        painter.rect_filled(back, 3.0, color);
        painter.galley(at, galley, Color32::WHITE);
    }

    for item in app.job.items.iter().filter(|i| !i.hidden) {
        let color = item.color;
        let active = app.active == Some(item.id);
        let weight = if active { 2.2 } else { 1.4 };
        match &item.kind {
            ItemKind::Count(c) => {
                if let Some(s) = c.symbol.as_ref().filter(|s| s.sheet == sheet && active) {
                    let r = egui::Rect::from_min_max(
                        to([s.rect[0], s.rect[1]]),
                        to([s.rect[2], s.rect[3]]),
                    );
                    let edge = [
                        r.left_top(),
                        r.right_top(),
                        r.right_bottom(),
                        r.left_bottom(),
                        r.left_top(),
                    ];
                    painter.extend(Shape::dashed_line(
                        &edge,
                        Stroke::new(1.0, accent(app.dark)),
                        4.0,
                        3.0,
                    ));
                }
                // Removed marks are kept (so counting again doesn't bring them back) but not
                // shown. Found and hand-added marks look the same.
                for m in c
                    .marks
                    .iter()
                    .filter(|m| m.sheet == sheet && app.job.counts(m))
                {
                    let r = app.job.mark_box(item.id, m);
                    // Counted text is marked like a highlighter over the lettering: close
                    // to it, so tags on neighbouring lines keep their own boxes.
                    let (pad, least) = if c.text.is_some() {
                        (1.5, 7.0)
                    } else {
                        (2.5, 12.0)
                    };
                    let mut shape =
                        egui::Rect::from_min_max(to([r[0], r[1]]), to([r[2], r[3]])).expand(pad);
                    if shape.width().min(shape.height()) < least {
                        shape = egui::Rect::from_center_size(
                            shape.center(),
                            shape.size().max(Vec2::splat(least)),
                        );
                    }
                    let mut lifted = false;
                    if let (Some((id, grab)), Some(h)) = (app.moving, view.hover)
                        && active
                        && id == m.id
                    {
                        let at = [h.point[0] + grab[0], h.point[1] + grab[1]];
                        shape = shape.translate(to(at) - to(m.at));
                        lifted = true;
                    }
                    if !seen.intersects(shape) {
                        continue;
                    }
                    painter.rect_filled(shape, 2.0, rgba(color, if lifted { 120 } else { 80 }));
                    painter.rect_stroke(
                        shape,
                        2.0,
                        Stroke::new(weight, rgba(color, 210)),
                        StrokeKind::Outside,
                    );
                }
            }
            ItemKind::Area(a) | ItemKind::Volume(a) => {
                for shape in a.shapes.iter().filter(|s| s.sheet == sheet) {
                    let selected = app.selected == Some((item.id, shape.id));
                    let pen = if selected { weight + 2.5 } else { weight };
                    draw_outline(
                        painter,
                        view,
                        &shape.outline,
                        rgba(color, if selected { 95 } else { 55 }),
                        Stroke::new(pen, rgb(color)),
                    );
                    // Cut-outs show the paper through.
                    let paper = if app.dark {
                        Color32::from_rgba_unmultiplied(18, 18, 18, 200)
                    } else {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 200)
                    };
                    for hole in &shape.holes {
                        draw_outline(painter, view, hole, paper, Stroke::new(1.2, rgb(color)));
                    }
                    let mut text = app.fmt_shape(shape);
                    if let Some(d) = &shape.depth {
                        text = format!("{text} ({})", d.text);
                    }
                    if !shape.name.is_empty() {
                        text = format!("{}  {text}", shape.name);
                    }
                    tag(painter, to(shape.outline.center()), &text, rgb(color));
                }
            }
            ItemKind::Length(l) => {
                for run in l.runs.iter().filter(|r| r.sheet == sheet) {
                    let selected = app.selected == Some((item.id, run.id));
                    let width = if selected {
                        7.0
                    } else if active {
                        5.0
                    } else {
                        4.0
                    };
                    for path in run.paths.iter().filter(|p| in_sight(p)) {
                        let points: Vec<Pos2> = path.iter().map(|p| to(*p)).collect();
                        if selected {
                            painter.add(Shape::line(
                                points.clone(),
                                Stroke::new(
                                    width + 3.0,
                                    if app.dark {
                                        Color32::from_white_alpha(170)
                                    } else {
                                        Color32::from_black_alpha(160)
                                    },
                                ),
                            ));
                        }
                        painter.add(Shape::line(points, Stroke::new(width, rgba(color, 150))));
                        if !run.traced {
                            for p in path {
                                painter.circle_filled(to(*p), 2.5, rgb(color));
                            }
                        }
                    }
                    let longest = run.paths.iter().max_by(|a, b| {
                        path_length(std::slice::from_ref(a))
                            .total_cmp(&path_length(std::slice::from_ref(b)))
                    });
                    if let Some(mid) = longest.and_then(|p| halfway(p)) {
                        let length = app.fmt_points(sheet, run.length());
                        let text = if run.name.is_empty() {
                            length
                        } else {
                            format!("{}  {length}", run.name)
                        };
                        tag(painter, to(mid) + vec2(0.0, -12.0), &text, rgb(color));
                    }
                }
            }
        }
    }

    let blue = accent(app.dark);
    let hover = view.hover;
    match app.tool {
        Tool::Calibrate => {
            if let Some((a, b, length)) = app.calibration_line() {
                painter.extend(Shape::dashed_line(
                    &[to(a), to(b)],
                    Stroke::new(1.5, blue),
                    5.0,
                    3.0,
                ));
                tag(
                    painter,
                    to([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]) + vec2(0.0, -12.0),
                    &length,
                    blue,
                );
            }
            let mut points: Vec<Pos2> = app.calibrate.iter().map(|p| to(*p)).collect();
            if points.len() == 1
                && let Some(h) = hover
            {
                points.push(to(h.point));
            }
            for p in &points {
                painter.circle_filled(*p, 3.5, blue);
            }
            if points.len() >= 2 {
                painter.add(Shape::line(points, Stroke::new(2.0, blue)));
            }
        }
        Tool::Measure if app.mode != Mode::Line => {
            let color = app
                .active
                .and_then(|id| app.job.item(id))
                .filter(|i| i.what() == app.mode.kind())
                .map_or([0, 90, 255], |i| i.color);
            let color = if matches!(app.mode, Mode::Cutout(_)) {
                [230, 120, 0]
            } else {
                color
            };
            if app.mode.polygon() {
                // The corners clicked so far, and where the next one would go.
                let mut points = app.measure.clone();
                if let Some(h) = hover.filter(|_| !points.is_empty()) {
                    points.push(h.point);
                }
                if points.len() >= 3 {
                    let o = Outline::Polygon {
                        points: points.clone(),
                    };
                    draw_outline(
                        painter,
                        view,
                        &o,
                        rgba(color, 45),
                        Stroke::new(1.0, rgba(color, 120)),
                    );
                    let area = match app.job.real(sheet, 1.0) {
                        Some(k) => fmt_quantity(o.area() * k * k, app.job.unit, false),
                        None => format!("{:.2} sq in on sheet", o.area() / 5184.0),
                    };
                    if let Some(h) = hover {
                        tag(painter, to(h.point) + vec2(0.0, -20.0), &area, rgb(color));
                    }
                }
                let screen: Vec<Pos2> = points.iter().map(|p| to(*p)).collect();
                if screen.len() >= 2 {
                    painter.add(Shape::line(screen.clone(), Stroke::new(2.0, rgb(color))));
                }
                for (i, p) in screen.iter().take(app.measure.len()).enumerate() {
                    // The first corner is the one to click to close the shape.
                    let r = if i == 0 && app.measure.len() >= 3 {
                        5.5
                    } else {
                        3.0
                    };
                    painter.circle_filled(*p, r, rgb(color));
                }
            } else if let (Some(a), Some(h), Some(shape)) =
                (app.measure.first().copied(), hover, app.mode.shape())
            {
                let o = outline(shape, a, h.point);
                draw_outline(
                    painter,
                    view,
                    &o,
                    rgba(color, 55),
                    Stroke::new(2.0, rgb(color)),
                );
                painter.circle_filled(to(a), 3.0, rgb(color));
                let area = match app.job.real(sheet, 1.0) {
                    Some(k) => fmt_quantity(o.area() * k * k, app.job.unit, false),
                    None => format!("{:.2} sq in on sheet", o.area() / 5184.0),
                };
                tag(
                    painter,
                    to(h.point) + vec2(0.0, -20.0),
                    &format!("{}  {area}", app.fmt_size(sheet, &o)),
                    rgb(color),
                );
            }
        }
        Tool::Measure => {
            let color = app
                .active
                .and_then(|id| app.job.item(id))
                .filter(|i| i.length().is_some())
                .map_or([0, 90, 255], |i| i.color);
            let mut path = app.measure.clone();
            if let Some(h) = hover.filter(|_| !path.is_empty()) {
                path.push(h.point);
            }
            if path.len() >= 2 {
                let points: Vec<Pos2> = path.iter().map(|p| to(*p)).collect();
                let last = points.last().copied();
                painter.add(Shape::line(points, Stroke::new(5.0, rgba(color, 150))));
                for p in &path {
                    painter.circle_filled(to(*p), 2.5, rgb(color));
                }
                if let Some(last) = last {
                    let length = path_length(std::slice::from_ref(&path));
                    tag(
                        painter,
                        last + vec2(0.0, -18.0),
                        &app.fmt_points(sheet, length),
                        rgb(color),
                    );
                }
            }
        }
        Tool::Symbol | Tool::Region => {
            if let (Some(a), Some(h)) = (view.drag_from, hover) {
                let r = egui::Rect::from_two_pos(to(a), to(h.point));
                painter.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(0, 90, 255, 25));
                painter.rect_stroke(r, 0.0, Stroke::new(1.2, blue), StrokeKind::Middle);
            }
        }
        _ => {}
    }
    // The volume whose height or depth is being asked for.
    if let Some(crate::Dialog::Depth { outline, .. }) = &app.dialog {
        let pen = accent(app.dark);
        draw_outline(
            painter,
            view,
            outline,
            pen.gamma_multiply(0.25),
            Stroke::new(2.0, pen),
        );
    }
    // What is under the pointer, by name.
    if app.tool == Tool::Select
        && let Some(h) = hover
        && let Some((text, color)) = name_at(app, sheet, h.point)
    {
        tag(painter, to(h.point) + vec2(0.0, -26.0), &text, rgb(color));
    }
    // What the next click will land on.
    if let Some(h) = hover {
        let p = to(h.point);
        let pen = Stroke::new(1.6, Color32::from_rgb(255, 0, 200));
        match h.kind {
            SnapKind::End => {
                painter.rect_stroke(
                    egui::Rect::from_center_size(p, Vec2::splat(9.0)),
                    0.0,
                    pen,
                    StrokeKind::Middle,
                );
            }
            SnapKind::Cross => {
                painter.line_segment([p + vec2(-5.0, -5.0), p + vec2(5.0, 5.0)], pen);
                painter.line_segment([p + vec2(-5.0, 5.0), p + vec2(5.0, -5.0)], pen);
            }
            SnapKind::Line => {
                painter.circle_stroke(p, 5.0, pen);
            }
            SnapKind::Free => {}
        }
    }
}

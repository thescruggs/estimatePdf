//! The sheet on screen: the rendered page, the takeoff drawn over it, and the tools' clicks.

use egui::{
    Align2, Color32, CursorIcon, FontId, Key, PointerButton, Pos2, Sense, Shape, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Vec2, pos2, vec2,
};
use pdfcraft_render::{RenderRequest, RequestKind, Tile};
use takeoff::{
    Point,
    job::{ItemKind, path_length},
    snap::{Snap, SnapKind},
};

use crate::{App, Tool, fmt_length};

/// The whole page at a modest resolution; shown at once and under the sharp detail.
const BASE_TAG: u64 = 1;
/// The base raster's longer side, in pixels.
const BASE_SIDE: f32 = 2600.0;
/// How long the view must rest before the visible part is rendered sharply.
const SETTLE: f64 = 0.12;

#[derive(Default)]
struct Raster {
    base: Option<TextureHandle>,
    base_asked: bool,
    /// The sharp render of part of the page, and the part it covers (page points).
    detail: Option<(TextureHandle, egui::Rect)>,
    /// Counts the detail requests; the newest one's tag is `BASE_TAG + detail_tag`.
    detail_tag: u64,
    detail_pending: bool,
    /// The view the detail was last asked for.
    detail_for: Option<(f32, Vec2, Vec2)>,
    last_view: Option<(f32, Vec2, Vec2)>,
    moved_at: f64,
    error: Option<String>,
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
    drag_from: Option<Point>,
    /// Where the pointer is on the page, after snapping.
    pub hover: Option<Snap>,
}

impl Default for View {
    fn default() -> Self {
        View {
            zoom: 1.0,
            offset: Vec2::ZERO,
            rect: egui::Rect::ZERO,
            fit: true,
            raster: Raster::default(),
            drag_from: None,
            hover: None,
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
        self.raster.detail.is_some() && !self.raster.detail_pending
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
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let rect = resp.rect;
    app.view.rect = rect;
    let Some(sheet) = app.current else {
        message(
            &painter,
            rect,
            "Add drawings to start (Add drawings…, or drop PDFs here).",
        );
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
    let page = &loaded.page;
    let size = vec2(page.width.max(1.0) as f32, page.height.max(1.0) as f32);
    if app.view.fit && rect.width() > 10.0 && rect.height() > 10.0 {
        app.view.zoom = (rect.width() / size.x).min(rect.height() / size.y) * 0.96;
        app.view.offset = (rect.size() - size * app.view.zoom) / 2.0;
        app.view.fit = false;
    }

    // ---- pan and zoom ----
    let hovered = ui.rect_contains_pointer(rect);
    if hovered {
        let (scroll, pinch, pos) = ui.input(|i| {
            (
                i.smooth_scroll_delta.y,
                i.zoom_delta(),
                i.pointer.hover_pos(),
            )
        });
        let factor = pinch * (scroll * 0.004).exp();
        if (factor - 1.0).abs() > 1e-4
            && let Some(pos) = pos
        {
            app.view.zoom_about(pos, factor);
        }
    }
    let space = ui.input(|i| i.key_down(Key::Space)) && !ui.ctx().egui_wants_keyboard_input();
    let panning = resp.dragged_by(PointerButton::Middle)
        || resp.dragged_by(PointerButton::Secondary)
        || (resp.dragged_by(PointerButton::Primary) && (app.tool == Tool::Select || space));
    if panning {
        app.view.offset += resp.drag_delta();
    }

    // ---- the page ----
    raster(app, ui, sheet, size);
    let page_rect = egui::Rect::from_min_size(rect.min + app.view.offset, size * app.view.zoom);
    let paper = if app.dark {
        Color32::from_gray(DARK_PAPER)
    } else {
        Color32::WHITE
    };
    painter.rect_filled(page_rect, 0.0, paper);
    let uv = egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if let Some(tex) = &app.view.raster.base {
        painter.image(tex.id(), page_rect, uv, Color32::WHITE);
    } else if let Some(e) = &app.view.raster.error {
        message(&painter, rect, &format!("Couldn't draw this sheet: {e}"));
    }
    if let Some((tex, part)) = &app.view.raster.detail {
        let on_screen = egui::Rect::from_min_max(
            app.view
                .to_screen([f64::from(part.min.x), f64::from(part.min.y)]),
            app.view
                .to_screen([f64::from(part.max.x), f64::from(part.max.y)]),
        );
        painter.image(tex.id(), on_screen, uv, Color32::WHITE);
    }

    // ---- pointer ----
    let mods = ui.input(|i| i.modifiers);
    let pointer = if hovered {
        ui.input(|i| i.pointer.latest_pos())
    } else {
        None
    };
    let snapping = matches!(app.tool, Tool::Measure | Tool::Calibrate) && !mods.alt;
    let radius = 9.0 / f64::from(app.view.zoom);
    let place = |app: &App, pos: Pos2| -> Snap {
        let raw = app.view.to_page(pos);
        let free = Snap {
            point: raw,
            kind: SnapKind::Free,
        };
        match (app.tool, app.measure.last()) {
            (Tool::Measure, Some(last)) if mods.shift => Snap {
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

    // ---- tools ----
    let click = resp
        .clicked()
        .then(|| resp.interact_pointer_pos())
        .flatten();
    match app.tool {
        Tool::Select => {
            if let Some(pos) = click {
                let at = app.view.to_page(pos);
                app.selected = app.job.run_at(sheet, at, 6.0 / f64::from(app.view.zoom));
                if let Some((item, _)) = app.selected {
                    app.active = Some(item);
                    app.status =
                        "Measurement selected. Name it in the list on the right; Delete removes it."
                            .into();
                }
            }
        }
        Tool::Symbol if !space => {
            if resp.drag_started_by(PointerButton::Primary) {
                let origin = ui.input(|i| i.pointer.press_origin());
                app.view.drag_from = origin.map(|p| app.view.to_page(p));
            }
            if resp.drag_stopped_by(PointerButton::Primary)
                && let (Some(a), Some(b)) = (app.view.drag_from.take(), app.view.hover)
            {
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
                app.click_count(app.view.to_page(pos));
            }
        }
        Tool::Measure => {
            if let Some(pos) = click {
                let p = place(app, pos).point;
                app.measure.push(p);
            }
            if resp.double_clicked() {
                app.finish_measure();
            }
        }
        Tool::Trace => {
            if let Some(pos) = click {
                app.trace_at(app.view.to_page(pos), 6.0 / f64::from(app.view.zoom));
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
        Tool::Symbol => {}
    }
}

/// Ask the renderer for what the view needs and take in what it has finished.
fn raster(app: &mut App, ui: &egui::Ui, sheet: u64, size: Vec2) {
    let Some((file, index)) = app.job.sheet(sheet).map(|s| (s.file.clone(), s.page)) else {
        return;
    };
    let Some(doc) = app.docs.get(&file) else {
        return;
    };
    let dark = app.dark;
    let view = &mut app.view;
    let ctx = ui.ctx();
    while let Some(r) = doc.pool.try_recv() {
        if r.request.page != index {
            continue;
        }
        let is_base = r.request.tag == BASE_TAG;
        if !is_base && r.request.tag != BASE_TAG + view.raster.detail_tag {
            continue;
        }
        if !is_base {
            view.raster.detail_pending = false;
        }
        if let Some(e) = r.error {
            if is_base {
                view.raster.error = Some(e);
            }
            continue;
        }
        let (w, h) = (r.width as usize, r.height as usize);
        let limit = ctx.input(|i| i.max_texture_side);
        if w == 0 || h == 0 || w > limit || h > limit || r.rgba.len() != w * h * 4 {
            continue;
        }
        let image = if dark {
            let mut pixels = r.rgba.to_vec();
            darken(&mut pixels);
            egui::ColorImage::from_rgba_premultiplied([w, h], &pixels)
        } else {
            egui::ColorImage::from_rgba_premultiplied([w, h], &r.rgba)
        };
        if is_base {
            view.raster.base = Some(ctx.load_texture("sheet", image, TextureOptions::LINEAR));
        } else if let Some(t) = r.request.tile {
            let s = r.request.scale;
            let min = pos2(t.x as f32 / s, t.y as f32 / s);
            let part = egui::Rect::from_min_size(min, vec2(w as f32, h as f32) / s);
            view.raster.detail = Some((
                ctx.load_texture("sheet-detail", image, TextureOptions::LINEAR),
                part,
            ));
        }
    }

    // A texture larger than the graphics card allows can't be shown at all.
    let max_side = ctx.input(|i| i.max_texture_side).clamp(256, 4096) as u32;
    let base_scale = ((BASE_SIDE.min(max_side as f32) - 1.0) / size.x.max(size.y)).min(4.0);
    let base_request = RenderRequest {
        page: index,
        kind: RequestKind::Pixels,
        tile: None,
        scale: base_scale,
        tag: BASE_TAG,
    };
    let mut queue: Vec<RenderRequest> = Vec::new();
    if !view.raster.base_asked {
        view.raster.base_asked = true;
        queue.push(base_request);
    }

    // The visible part, sharply, once the view has come to rest.
    let wanted = view.zoom * ctx.pixels_per_point();
    let now = ctx.input(|i| i.time);
    let key = (view.zoom, view.offset, view.rect.size());
    if view.raster.last_view != Some(key) {
        view.raster.last_view = Some(key);
        view.raster.moved_at = now;
    }
    let resting = now - view.raster.moved_at >= SETTLE;
    if wanted > base_scale * 1.15 && view.raster.detail_for != Some(key) {
        if resting {
            let s = wanted.min(400.0);
            let x0 = (-view.offset.x / view.zoom).clamp(0.0, size.x);
            let y0 = (-view.offset.y / view.zoom).clamp(0.0, size.y);
            let x1 = ((view.rect.width() - view.offset.x) / view.zoom).clamp(0.0, size.x);
            let y1 = ((view.rect.height() - view.offset.y) / view.zoom).clamp(0.0, size.y);
            view.raster.detail_for = Some(key);
            if x1 - x0 > 0.5 && y1 - y0 > 0.5 {
                let tile = Tile {
                    x: (x0 * s).floor() as u32,
                    y: (y0 * s).floor() as u32,
                    w: (((x1 - x0) * s).ceil() as u32 + 1).min(max_side),
                    h: (((y1 - y0) * s).ceil() as u32 + 1).min(max_side),
                };
                view.raster.detail_tag += 1;
                view.raster.detail_pending = true;
                queue.insert(
                    0,
                    RenderRequest {
                        page: index,
                        kind: RequestKind::Pixels,
                        tile: Some(tile),
                        scale: s,
                        tag: BASE_TAG + view.raster.detail_tag,
                    },
                );
                if view.raster.base.is_none() && !queue.contains(&base_request) {
                    queue.push(base_request);
                }
            }
        } else {
            ctx.request_repaint_after_secs(SETTLE as f32);
        }
    }
    if !queue.is_empty() {
        doc.pool.set_queue(queue);
    }
    if view.raster.base.is_none() && view.raster.error.is_none() || view.raster.detail_pending {
        ctx.request_repaint_after_secs(0.04);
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
    app.job.items.iter().find_map(|item| {
        let radius = app.job.mark_radius(item.id).max(reach);
        let mark = app.job.mark_at(item.id, sheet, at, radius)?;
        let text = if mark.excluded {
            format!("{} (not counted)", item.name)
        } else {
            item.name.clone()
        };
        Some((text, item.color))
    })
}

/// Everything taken off the current sheet, and whatever a tool is in the middle of.
fn overlays(app: &App, painter: &egui::Painter, sheet: u64) {
    let view = &app.view;
    let to = |p: Point| view.to_screen(p);
    let grey = Color32::from_gray(if app.dark { 175 } else { 110 });

    for item in &app.job.items {
        let color = item.color;
        let active = app.active == Some(item.id);
        let weight = if active { 2.2 } else { 1.4 };
        match &item.kind {
            ItemKind::Count(c) => {
                let radius = (app.job.mark_radius(item.id) as f32 * view.zoom).max(6.0);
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
                for m in c.marks.iter().filter(|m| m.sheet == sheet) {
                    let center = to(m.at);
                    let shape = match m.rect {
                        Some(r) => {
                            egui::Rect::from_min_max(to([r[0], r[1]]), to([r[2], r[3]])).expand(2.5)
                        }
                        None => egui::Rect::from_center_size(center, Vec2::splat(radius * 2.0)),
                    };
                    if m.excluded {
                        // Not counted: struck out, so it is clear the matcher saw it and was overruled.
                        painter.rect_stroke(
                            shape,
                            2.0,
                            Stroke::new(1.2, grey),
                            StrokeKind::Outside,
                        );
                        painter.line_segment(
                            [shape.left_top(), shape.right_bottom()],
                            Stroke::new(1.2, grey),
                        );
                        painter.line_segment(
                            [shape.right_top(), shape.left_bottom()],
                            Stroke::new(1.2, grey),
                        );
                    } else if m.auto {
                        painter.rect_filled(shape, 2.0, rgba(color, 45));
                        painter.rect_stroke(
                            shape,
                            2.0,
                            Stroke::new(weight, rgb(color)),
                            StrokeKind::Outside,
                        );
                    } else {
                        // Added by hand: a ring, so it reads differently from a found hit.
                        painter.circle_filled(center, radius, rgba(color, 45));
                        painter.circle_stroke(
                            center,
                            radius,
                            Stroke::new(weight + 0.6, rgb(color)),
                        );
                        painter.circle_filled(center, 2.0, rgb(color));
                    }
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
                    for path in &run.paths {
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
                        painter.add(Shape::line(
                            points.clone(),
                            Stroke::new(width, rgba(color, 150)),
                        ));
                        if !run.traced {
                            for p in &points {
                                painter.circle_filled(*p, 2.5, rgb(color));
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
        Tool::Measure => {
            let color = app
                .active
                .and_then(|id| app.job.item(id))
                .filter(|i| !i.is_count())
                .map_or([0, 90, 255], |i| i.color);
            let mut path = app.measure.clone();
            if let Some(h) = hover.filter(|_| !path.is_empty()) {
                path.push(h.point);
            }
            if path.len() >= 2 {
                let points: Vec<Pos2> = path.iter().map(|p| to(*p)).collect();
                painter.add(Shape::line(
                    points.clone(),
                    Stroke::new(5.0, rgba(color, 150)),
                ));
                for p in &points {
                    painter.circle_filled(*p, 2.5, rgb(color));
                }
                if let Some(last) = points.last() {
                    let length = path_length(std::slice::from_ref(&path));
                    tag(
                        painter,
                        *last + vec2(0.0, -18.0),
                        &app.fmt_points(sheet, length),
                        rgb(color),
                    );
                }
            }
        }
        Tool::Symbol => {
            if let (Some(a), Some(h)) = (view.drag_from, hover) {
                let r = egui::Rect::from_two_pos(to(a), to(h.point));
                painter.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(0, 90, 255, 25));
                painter.rect_stroke(r, 0.0, Stroke::new(1.2, blue), StrokeKind::Middle);
            }
        }
        _ => {}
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

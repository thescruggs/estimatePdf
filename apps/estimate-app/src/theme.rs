//! The Signal theme and resolution-independent outline action icons.
//! With a pointer a button is its icon, named when the pointer rests on it. Where the screen
//! is touched there is no resting, so a toolbar's button is its icon over its name.
use egui::{Color32, InnerResponse, Response, Stroke, Ui, Widget};

pub const ACCENT: Color32 = Color32::from_rgb(0, 159, 255);
pub const BACKGROUND: Color32 = Color32::from_rgb(9, 11, 15);
const TEXT: Color32 = Color32::from_rgb(245, 247, 250);
const MUTED: Color32 = Color32::from_rgb(166, 175, 189);
const LINE: Color32 = Color32::from_rgb(36, 43, 54);
const INPUT: Color32 = Color32::from_rgb(23, 28, 36);
const SELECTED: Color32 = Color32::from_rgb(14, 42, 69);

pub fn desktop(ctx: &egui::Context) -> bool {
    ctx.data(|d| {
        d.get_temp::<bool>(egui::Id::new("stubup-desktop-theme"))
            .unwrap_or(false)
    })
}

pub fn install(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("stubup-desktop-theme"), true));
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals(visuals());
    ctx.all_styles_mut(|s| {
        s.spacing.interact_size = egui::vec2(30.0, 30.0);
        s.spacing.button_padding = egui::vec2(7.0, 6.0);
        s.spacing.item_spacing = egui::vec2(7.0, 6.0);
        s.interaction.tooltip_delay = 0.25;
    });
}

/// The same colours where the screen is touched. Sizes are left alone: they are a
/// fingertip's. A button that is only words is filled, so it is seen to be one.
pub fn install_touch(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut v = visuals();
    v.widgets.inactive.weak_bg_fill = INPUT;
    v.widgets.hovered.weak_bg_fill = INPUT;
    ctx.set_visuals(v);
}

fn visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    v.panel_fill = Color32::from_rgb(14, 17, 23);
    v.window_fill = Color32::from_rgb(15, 18, 24);
    v.extreme_bg_color = BACKGROUND;
    v.faint_bg_color = INPUT;
    v.text_edit_bg_color = Some(INPUT);
    v.override_text_color = Some(TEXT);
    v.weak_text_color = Some(MUTED);
    v.selection.bg_fill = SELECTED;
    v.selection.stroke = Stroke::new(1.0, Color32::from_rgb(61, 180, 255));
    v.hyperlink_color = Color32::from_rgb(61, 180, 255);
    v.warn_fg_color = Color32::from_rgb(255, 163, 89);
    v.error_fg_color = Color32::from_rgb(255, 77, 94);
    v.window_stroke = Stroke::new(1.0, LINE);
    v.window_corner_radius = egui::CornerRadius::same(10);
    v.menu_corner_radius = egui::CornerRadius::same(8);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = egui::CornerRadius::same(6);
        w.bg_stroke = Stroke::new(1.0, LINE);
        w.fg_stroke = Stroke::new(1.5, MUTED);
        w.bg_fill = INPUT;
        w.weak_bg_fill = Color32::TRANSPARENT;
        w.expansion = 0.0;
    }
    v.widgets.hovered.weak_bg_fill = INPUT;
    v.widgets.hovered.fg_stroke.color = TEXT;
    v.widgets.hovered.bg_stroke.color = ACCENT;
    v.widgets.active.bg_fill = SELECTED;
    v.widgets.active.weak_bg_fill = SELECTED;
    v.widgets.active.fg_stroke.color = ACCENT;
    v.widgets.open = v.widgets.active;
    v
}

#[derive(Clone, Copy)]
pub enum Icon {
    AddDrawing,
    Folder,
    Save,
    SaveAs,
    Export,
    Table,
    Pdf,
    Undo,
    Redo,
    Fit,
    Settings,
    Assistant,
    Select,
    Symbol,
    Count,
    Measure,
    Trace,
    Calibrate,
    Region,
    Area,
    Volume,
    Cutout,
    Rectangle,
    Circle,
    Check,
    CheckAll,
    Close,
    Trash,
    Search,
    Tag,
    Text,
    Rename,
    Replace,
    Group,
    Clear,
    Popout,
    Dock,
    Eye,
    EyeOff,
    Copy,
    Connect,
    Play,
    Skip,
    Moon,
    Reset,
    Share,
    Sheets,
    List,
    Straight,
    NoSnap,
    Exclude,
    Only,
}

fn icon(label: &str) -> Icon {
    let l = label.trim_end_matches([' ', '⏵', '⏷']).to_lowercase();
    let l = l.trim_start_matches("+ ");
    match l {
        "add drawings…" => Icon::AddDrawing,
        "file" | "open takeoff…" | "open without saving" => Icon::Folder,
        "save" | "save here" | "save, then open" => Icon::Save,
        "save as…" => Icon::SaveAs,
        "export csv" | "export here" => Icon::Export,
        "quantities…" | "for accubid…" => Icon::Table,
        "export marked pdf…" => Icon::Pdf,
        "undo" | "undo point" => Icon::Undo,
        "redo" => Icon::Redo,
        "fit" => Icon::Fit,
        "settings" => Icon::Settings,
        "claude" | "open claude" => Icon::Assistant,
        "connect claude code" => Icon::Connect,
        "select" => Icon::Select,
        "pick symbol" => Icon::Symbol,
        "add / remove" | "count" | "add" => Icon::Count,
        "line" | "length" => Icon::Measure,
        "trace run" | "measure conduit" => Icon::Trace,
        "calibrate" | "set the scales" => Icon::Calibrate,
        "area" | "polygon" => Icon::Area,
        "volume" | "add volume" => Icon::Volume,
        "cut-out" | "mark outside the cut lines" => Icon::Cutout,
        "rectangle" | "square" => Icon::Rectangle,
        "circle" => Icon::Circle,
        "finish" | "set" | "set scale" | "replace" => Icon::Check,
        "set all sheets" | "tick all" => Icon::CheckAll,
        "cancel" | "×" => Icon::Close,
        "delete" | "delete item" | "remove sheet" => Icon::Trash,
        "find symbols…" | "find symbols" => Icon::Search,
        "find tags…" => Icon::Tag,
        "count text…" | "name from title blocks" => Icon::Text,
        "rename" => Icon::Rename,
        "replace with revision…" => Icon::Replace,
        "put in group" | "choose" | "no group" => Icon::Group,
        "clear" | "untick all" => Icon::Clear,
        "pop out" => Icon::Popout,
        "dock" => Icon::Dock,
        "show" | "show all" => Icon::Eye,
        "hide all" => Icon::EyeOff,
        "copy command" => Icon::Copy,
        "count again" => Icon::Reset,
        "don't save" => Icon::Skip,
        "dark sheet" => Icon::Moon,
        "usual keys" => Icon::Reset,
        "zone…" | "set zone" | "set zone…" | "don't count here" | "count only here" => {
            Icon::Region
        }
        _ if l.starts_with("measure:") => {
            if l.contains("volume") {
                Icon::Volume
            } else if l.contains("cut-out") {
                Icon::Cutout
            } else if l.contains("area") {
                Icon::Area
            } else {
                Icon::Measure
            }
        }
        _ if l.starts_with("regions") => Icon::Region,
        _ if l.starts_with("use ") => Icon::Calibrate,
        _ if l.starts_with("rename ") => Icon::Rename,
        _ if l.starts_with("leave out") => Icon::Cutout,
        _ if l.starts_with("add ") => Icon::Count,
        _ if l.contains("drawn twice") => Icon::Copy,
        _ if l.contains("claude") => Icon::Play,
        _ => Icon::Tag,
    }
}

/// The colour of a button's icon, with a pointer.
fn tint(response: &Response, selected: bool) -> Color32 {
    let color = if selected {
        ACCENT
    } else if response.hovered() || response.has_focus() {
        TEXT
    } else {
        MUTED
    };
    if response.enabled() {
        color
    } else {
        color.gamma_multiply(0.38)
    }
}

/// All shapes use the same 24-unit grid and 1.7-unit stroke, without font glyphs.
fn paint(ui: &Ui, rect: egui::Rect, icon: Icon, color: Color32) {
    let p = |x: f32, y: f32| rect.min + egui::vec2(x, y) * (rect.width() / 24.0);
    let stroke = Stroke::new(1.45 * (rect.width() / 20.0).max(1.0), color);
    let path = |points: &[(f32, f32)]| {
        ui.painter().add(egui::Shape::line(
            points.iter().map(|&(x, y)| p(x, y)).collect(),
            stroke,
        ));
    };
    let circle = |x: f32, y: f32, r: f32| {
        ui.painter()
            .circle_stroke(p(x, y), r * rect.width() / 24.0, stroke);
    };
    let box_at = |x: f32, y: f32, w: f32, h: f32| {
        path(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)]);
    };
    match icon {
        Icon::AddDrawing => {
            box_at(4., 3., 12., 17.);
            path(&[(13., 15.), (21., 15.)]);
            path(&[(17., 11.), (17., 19.)]);
        }
        Icon::Folder => path(&[
            (3., 19.),
            (3., 6.),
            (10., 6.),
            (12., 9.),
            (21., 9.),
            (19., 19.),
            (3., 19.),
            (6., 11.),
            (20., 11.),
        ]),
        Icon::Save | Icon::SaveAs => {
            path(&[
                (4., 3.),
                (17., 3.),
                (21., 7.),
                (21., 21.),
                (3., 21.),
                (3., 3.),
                (4., 3.),
            ]);
            box_at(7., 3., 9., 6.);
            box_at(7., 14., 10., 7.);
            if matches!(icon, Icon::SaveAs) {
                path(&[(16., 12.), (22., 12.)]);
                path(&[(19., 9.), (19., 15.)]);
            }
        }
        Icon::Export => {
            path(&[(4., 13.), (4., 21.), (20., 21.), (20., 13.)]);
            path(&[(12., 16.), (12., 3.)]);
            path(&[(7., 8.), (12., 3.), (17., 8.)]);
        }
        Icon::Table => {
            box_at(3., 4., 18., 16.);
            path(&[(3., 9.), (21., 9.)]);
            path(&[(3., 14.), (21., 14.)]);
            path(&[(9., 4.), (9., 20.)]);
        }
        Icon::Pdf => {
            path(&[
                (14., 3.),
                (4., 3.),
                (4., 21.),
                (20., 21.),
                (20., 9.),
                (14., 3.),
                (14., 9.),
                (20., 9.),
            ]);
            path(&[(7., 17.), (10., 12.), (13., 17.), (17., 14.)]);
        }
        Icon::Undo => {
            path(&[(8., 4.), (3., 9.), (8., 14.)]);
            path(&[(3., 9.), (14., 9.), (19., 12.), (20., 17.)]);
        }
        Icon::Redo => {
            path(&[(16., 4.), (21., 9.), (16., 14.)]);
            path(&[(21., 9.), (10., 9.), (5., 12.), (4., 17.)]);
        }
        Icon::Fit => {
            for (x, y, sx, sy) in [
                (3., 3., 1., 1.),
                (21., 3., -1., 1.),
                (3., 21., 1., -1.),
                (21., 21., -1., -1.),
            ] {
                path(&[(x, y + 5. * sy), (x, y), (x + 5. * sx, y)]);
            }
            box_at(8., 8., 8., 8.);
        }
        Icon::Settings => {
            circle(12., 12., 4.);
            circle(12., 12., 8.);
            for (x, y) in [(12., 2.), (22., 12.), (12., 22.), (2., 12.)] {
                path(&[(x, y), (12. + (x - 12.) * 0.65, 12. + (y - 12.) * 0.65)]);
            }
        }
        Icon::Assistant => {
            path(&[
                (12., 2.),
                (14.5, 9.5),
                (22., 12.),
                (14.5, 14.5),
                (12., 22.),
                (9.5, 14.5),
                (2., 12.),
                (9.5, 9.5),
                (12., 2.),
            ]);
        }
        Icon::Select => path(&[
            (5., 3.),
            (5., 20.),
            (10., 15.),
            (14., 22.),
            (17., 20.),
            (13., 13.),
            (20., 12.),
            (5., 3.),
        ]),
        Icon::Symbol => {
            box_at(3., 3., 18., 18.);
            circle(12., 12., 5.);
            path(&[(12., 5.), (12., 19.)]);
        }
        Icon::Count => {
            path(&[(7., 3.), (5., 21.)]);
            path(&[(16., 3.), (14., 21.)]);
            path(&[(3., 9.), (21., 9.)]);
            path(&[(2., 16.), (20., 16.)]);
        }
        Icon::Measure => {
            path(&[(3., 17.), (17., 3.), (22., 8.), (8., 22.), (3., 17.)]);
            path(&[(8., 12.), (11., 15.)]);
            path(&[(12., 8.), (15., 11.)]);
            path(&[(16., 4.), (19., 7.)]);
        }
        Icon::Trace => {
            path(&[(4., 19.), (4., 6.), (14., 6.), (14., 16.), (21., 16.)]);
            circle(4., 19., 2.);
            circle(21., 16., 2.);
        }
        Icon::Calibrate => {
            path(&[(3., 12.), (21., 12.)]);
            path(&[(3., 7.), (3., 17.)]);
            path(&[(21., 7.), (21., 17.)]);
            path(&[(8., 9.), (5., 12.), (8., 15.)]);
            path(&[(16., 9.), (19., 12.), (16., 15.)]);
        }
        Icon::Region => {
            box_at(3., 3., 18., 18.);
            path(&[(3., 9.), (21., 9.)]);
            path(&[(9., 3.), (9., 21.)]);
        }
        Icon::Area => path(&[(4., 18.), (7., 4.), (20., 7.), (17., 21.), (4., 18.)]),
        Icon::Volume => {
            path(&[
                (12., 2.),
                (22., 7.),
                (22., 17.),
                (12., 22.),
                (2., 17.),
                (2., 7.),
                (12., 2.),
            ]);
            path(&[(2., 7.), (12., 12.), (22., 7.)]);
            path(&[(12., 12.), (12., 22.)]);
        }
        Icon::Cutout => {
            box_at(3., 3., 18., 18.);
            box_at(9., 9., 7., 7.);
        }
        Icon::Rectangle => box_at(3., 5., 18., 14.),
        Icon::Circle => circle(12., 12., 9.),
        Icon::Check => path(&[(4., 12.), (9., 17.), (20., 6.)]),
        Icon::CheckAll => {
            path(&[(2., 12.), (7., 17.), (18., 6.)]);
            path(&[(12., 17.), (23., 6.)]);
        }
        Icon::Close => {
            path(&[(5., 5.), (19., 19.)]);
            path(&[(19., 5.), (5., 19.)]);
        }
        Icon::Trash => {
            path(&[(3., 6.), (21., 6.)]);
            path(&[(6., 6.), (7., 21.), (17., 21.), (18., 6.)]);
            path(&[(9., 6.), (9., 3.), (15., 3.), (15., 6.)]);
            path(&[(10., 10.), (10., 17.)]);
            path(&[(14., 10.), (14., 17.)]);
        }
        Icon::Search => {
            circle(10., 10., 7.);
            path(&[(15., 15.), (21., 21.)]);
        }
        Icon::Tag => {
            path(&[
                (3., 3.),
                (13., 3.),
                (22., 12.),
                (12., 22.),
                (3., 13.),
                (3., 3.),
            ]);
            circle(8., 8., 1.5);
        }
        Icon::Text => {
            path(&[(3., 5.), (21., 5.)]);
            path(&[(12., 5.), (12., 21.)]);
            path(&[(8., 21.), (16., 21.)]);
        }
        Icon::Rename => {
            path(&[
                (4., 16.),
                (16., 4.),
                (20., 8.),
                (8., 20.),
                (3., 21.),
                (4., 16.),
            ]);
            path(&[(13., 7.), (17., 11.)]);
        }
        Icon::Replace => {
            path(&[(4., 7.), (20., 7.), (16., 3.)]);
            path(&[(20., 17.), (4., 17.), (8., 21.)]);
        }
        Icon::Group => {
            box_at(2., 3., 8., 7.);
            box_at(14., 3., 8., 7.);
            box_at(8., 15., 8., 7.);
            path(&[(6., 10.), (6., 13.), (18., 13.), (18., 10.)]);
            path(&[(12., 13.), (12., 15.)]);
        }
        Icon::Clear => {
            path(&[(3., 6.), (21., 6.)]);
            path(&[(3., 12.), (14., 12.)]);
            path(&[(3., 18.), (10., 18.)]);
            path(&[(16., 15.), (22., 21.)]);
            path(&[(22., 15.), (16., 21.)]);
        }
        Icon::Popout => {
            path(&[(12., 4.), (4., 4.), (4., 21.), (20., 21.), (20., 13.)]);
            path(&[(13., 3.), (22., 3.), (22., 12.)]);
            path(&[(22., 3.), (11., 14.)]);
        }
        Icon::Dock => {
            box_at(3., 3., 18., 18.);
            path(&[(14., 3.), (14., 21.)]);
            path(&[(5., 12.), (11., 12.), (8., 9.)]);
            path(&[(11., 12.), (8., 15.)]);
        }
        Icon::Eye | Icon::EyeOff => {
            path(&[
                (2., 12.),
                (7., 6.),
                (17., 6.),
                (22., 12.),
                (17., 18.),
                (7., 18.),
                (2., 12.),
            ]);
            circle(12., 12., 3.);
            if matches!(icon, Icon::EyeOff) {
                path(&[(3., 3.), (21., 21.)]);
            }
        }
        Icon::Copy => {
            box_at(8., 8., 13., 13.);
            path(&[(16., 5.), (16., 3.), (3., 3.), (3., 16.), (5., 16.)]);
        }
        Icon::Connect => {
            path(&[(8., 3.), (8., 9.)]);
            path(&[(16., 3.), (16., 9.)]);
            path(&[
                (5., 9.),
                (19., 9.),
                (18., 15.),
                (15., 18.),
                (9., 18.),
                (6., 15.),
                (5., 9.),
            ]);
            path(&[(12., 18.), (12., 23.)]);
        }
        Icon::Play => path(&[(6., 3.), (21., 12.), (6., 21.), (6., 3.)]),
        Icon::Skip => {
            path(&[(4., 6.), (14., 12.), (4., 18.), (4., 6.)]);
            path(&[(19., 5.), (19., 19.)]);
        }
        Icon::Moon => path(&[
            (17., 3.),
            (9., 4.),
            (4., 10.),
            (5., 17.),
            (11., 21.),
            (18., 19.),
            (21., 13.),
            (15., 14.),
            (11., 10.),
            (12., 5.),
            (17., 3.),
        ]),
        Icon::Reset => {
            path(&[
                (4., 10.),
                (6., 5.),
                (12., 3.),
                (19., 6.),
                (21., 13.),
                (17., 20.),
                (9., 21.),
                (4., 17.),
            ]);
            path(&[(3., 3.), (3., 10.), (10., 10.)]);
        }
        Icon::Share => {
            path(&[(5., 11.), (5., 21.), (19., 21.), (19., 11.)]);
            path(&[(12., 15.), (12., 2.)]);
            path(&[(8., 6.), (12., 2.), (16., 6.)]);
        }
        Icon::Sheets => {
            box_at(3., 7., 13., 14.);
            path(&[(7., 7.), (7., 3.), (21., 3.), (21., 17.), (16., 17.)]);
        }
        Icon::List => {
            for y in [6., 12., 18.] {
                circle(4., y, 1.2);
                path(&[(9., y), (21., y)]);
            }
        }
        Icon::Straight => {
            path(&[(4., 3.), (4., 20.), (21., 20.)]);
            path(&[(4., 14.), (10., 14.), (10., 20.)]);
        }
        Icon::NoSnap => {
            circle(12., 12., 3.);
            for (x, y) in [(12., 2.), (22., 12.), (12., 22.), (2., 12.)] {
                path(&[(x, y), (12. + (x - 12.) * 0.6, 12. + (y - 12.) * 0.6)]);
            }
            path(&[(4., 4.), (20., 20.)]);
        }
        Icon::Exclude => {
            box_at(3., 3., 18., 18.);
            path(&[(8., 8.), (16., 16.)]);
            path(&[(16., 8.), (8., 16.)]);
        }
        Icon::Only => {
            box_at(3., 3., 18., 18.);
            path(&[(7., 12.), (11., 16.), (17., 8.)]);
        }
    }
}

/// The small corner that says a button opens a menu.
fn corner(ui: &Ui, response: &Response, color: Color32) {
    let a = response.rect.right_bottom() - egui::vec2(6.0, 5.0);
    ui.painter().add(egui::Shape::convex_polygon(
        vec![a - egui::vec2(3., 0.), a, a - egui::vec2(0., 3.)],
        color,
        Stroke::NONE,
    ));
}

/// A toolbar's button where the screen is touched: its icon over its name, since there is
/// no pointer to rest on it and be told. As high as a finger presses surely.
pub struct TouchButton {
    label: String,
    icon: Icon,
    selected: bool,
    warn: bool,
}
impl TouchButton {
    pub fn new(icon: Icon, label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon,
            selected: false,
            warn: false,
        }
    }
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    /// Drawn in amber: something is missing that this button puts right.
    pub fn warn(mut self, warn: bool) -> Self {
        self.warn = warn;
        self
    }
}
impl Widget for TouchButton {
    fn ui(self, ui: &mut Ui) -> Response {
        let font = egui::FontId::proportional(11.5);
        let galley = ui
            .painter()
            .layout_no_wrap(self.label.clone(), font, Color32::PLACEHOLDER);
        let size = egui::vec2((galley.size().x + 14.0).max(52.0), 48.0);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Button,
                response.enabled(),
                self.selected,
                &self.label,
            )
        });
        if ui.is_rect_visible(rect) {
            let mut color = if self.selected {
                ACCENT
            } else if self.warn {
                ui.visuals().warn_fg_color
            } else {
                TEXT
            };
            if !response.enabled() {
                color = color.gamma_multiply(0.38);
            }
            if self.selected || response.is_pointer_button_down_on() {
                ui.painter().rect_filled(rect, 8.0, SELECTED);
            }
            let at = egui::pos2(rect.center().x, rect.top() + 17.0);
            paint(
                ui,
                egui::Rect::from_center_size(at, egui::vec2(22.0, 22.0)),
                self.icon,
                color,
            );
            let at = egui::pos2(
                rect.center().x - galley.size().x / 2.0,
                rect.bottom() - 5.0 - galley.size().y,
            );
            ui.painter().galley(at, galley, color);
        }
        response
    }
}

pub struct ActionButton {
    label: String,
    selected: bool,
    small: bool,
}
impl ActionButton {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            selected: false,
            small: false,
        }
    }
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
}
impl Widget for ActionButton {
    fn ui(self, ui: &mut Ui) -> Response {
        if !desktop(ui.ctx()) {
            let button = egui::Button::new(self.label).selected(self.selected);
            return ui.add(if self.small { button.small() } else { button });
        }
        let size = if self.small { 28. } else { 32. };
        let response = ui.add(
            egui::Button::new("")
                .min_size(egui::vec2(size, size))
                .selected(self.selected),
        );
        decorate(ui, response, &self.label, self.selected, false)
    }
}
fn decorate(ui: &Ui, response: Response, label: &str, selected: bool, menu: bool) -> Response {
    let color = tint(&response, selected);
    let rect = egui::Rect::from_center_size(response.rect.center(), egui::vec2(20.0, 20.0));
    paint(ui, rect, icon(label), color);
    if menu {
        corner(ui, &response, color);
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            response.enabled(),
            selected,
            label,
        )
    });
    response.on_hover_text(label).on_disabled_hover_text(label)
}

pub trait ActionUi {
    fn action_button(&mut self, label: impl Into<String>) -> Response;
    fn action_small_button(&mut self, label: impl Into<String>) -> Response;
    fn action_selected(&mut self, selected: bool, label: impl Into<String>) -> Response;
    fn action_menu<R>(
        &mut self,
        label: impl Into<String>,
        contents: impl FnOnce(&mut Ui) -> R,
    ) -> InnerResponse<Option<R>>;
}
impl ActionUi for Ui {
    fn action_small_button(&mut self, label: impl Into<String>) -> Response {
        self.add(ActionButton::new(label).small())
    }
    fn action_button(&mut self, label: impl Into<String>) -> Response {
        self.add(ActionButton::new(label))
    }
    fn action_selected(&mut self, selected: bool, label: impl Into<String>) -> Response {
        let label = label.into();
        if !desktop(self.ctx()) {
            return self.selectable_label(selected, label);
        }
        self.add(ActionButton::new(label).selected(selected))
    }
    fn action_menu<R>(
        &mut self,
        label: impl Into<String>,
        contents: impl FnOnce(&mut Ui) -> R,
    ) -> InnerResponse<Option<R>> {
        menu(self, &label.into(), false, contents)
    }
}

pub fn menu<R>(
    ui: &mut Ui,
    label: &str,
    selected: bool,
    contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<Option<R>> {
    if !desktop(ui.ctx()) {
        if !selected {
            return ui.menu_button(label, contents);
        }
        let (response, inner) = egui::containers::menu::MenuButton::from_button(
            egui::Button::selectable(selected, label),
        )
        .ui(ui, contents);
        return InnerResponse::new(inner.map(|i| i.inner), response);
    }
    let sub = egui::containers::menu::is_in_menu(ui);
    let button = egui::Button::new("")
        .min_size(egui::vec2(32., 32.))
        .selected(selected);
    let (response, inner) = if sub {
        egui::containers::menu::SubMenuButton::from_button(button).ui(ui, contents)
    } else {
        egui::containers::menu::MenuButton::from_button(button).ui(ui, contents)
    };
    let accessible = if sub {
        format!("{label} ⏵")
    } else {
        label.to_owned()
    };
    let response = decorate(ui, response, &accessible, selected, true);
    InnerResponse::new(inner.map(|i| i.inner), response)
}

/// A single bent conduit, with an open top and a short floor datum.
pub fn brand(ui: &mut Ui) {
    if !desktop(ui.ctx()) {
        return;
    }
    let (r, _) = ui.allocate_exact_size(egui::vec2(30., 30.), egui::Sense::hover());
    let p = |x: f32, y: f32| r.min + egui::vec2(x, y) * (30. / 256.);
    let mut points = vec![p(48., 184.), p(104., 184.)];
    for i in 1..=16 {
        let t = i as f32 / 16.;
        let u = 1. - t;
        points.push(p(
            u * u * u * 104. + 3. * u * u * t * 144. + 3. * u * t * t * 176. + t * t * t * 176.,
            u * u * u * 184. + 3. * u * u * t * 184. + 3. * u * t * t * 152. + t * t * t * 112.,
        ));
    }
    points.push(p(176., 56.));
    ui.painter().add(egui::Shape::line(
        points,
        Stroke::new(32. * 30. / 256., ACCENT),
    ));
    ui.painter()
        .line_segment([p(160., 56.), p(192., 56.)], Stroke::new(1., TEXT));
    ui.painter()
        .line_segment([p(44., 218.), p(212., 218.)], Stroke::new(1., MUTED));
    ui.label(egui::RichText::new("StubUp").strong().size(17.));
    ui.separator();
}

/// Decode the shipped RGBA app icon for the native window and task switcher.
pub fn app_icon() -> egui::IconData {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(include_bytes!(
        "../assets/stubup-icon-256.png"
    )));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().expect("valid bundled StubUp icon");
    let mut rgba = vec![0; reader.output_buffer_size().expect("bounded icon")];
    let info = reader.next_frame(&mut rgba).expect("bundled icon frame");
    rgba.truncate(info.buffer_size());
    egui::IconData {
        rgba,
        width: info.width,
        height: info.height,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn native_icon_has_four_bytes_per_pixel() {
        let icon = super::app_icon();
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(
            icon.rgba.len(),
            icon.width as usize * icon.height as usize * 4
        );
        assert!(icon.rgba.chunks_exact(4).any(|p| p[3] == 0));
        assert!(icon.rgba.chunks_exact(4).any(|p| p == [0, 159, 255, 255]));
    }
}

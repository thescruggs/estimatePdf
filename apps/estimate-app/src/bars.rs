//! Where the toolbars are: the edge of the window each is on, their order there, and which
//! are put away. Drawing them is in `panels`.

/// One toolbar: a group of buttons that moves as one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bar {
    /// Adding, opening, saving and exporting.
    File,
    /// Undo and redo.
    Edit,
    /// Fit, the dark sheet, Settings, Claude and what is shown.
    View,
    /// The tools that work on the sheet.
    Tools,
    /// The sheet's scale and the unit to report in.
    Scale,
}

impl Bar {
    pub const ALL: [Bar; 5] = [Bar::File, Bar::Edit, Bar::View, Bar::Tools, Bar::Scale];

    pub fn label(self) -> &'static str {
        match self {
            Bar::File => "File",
            Bar::Edit => "Undo and redo",
            Bar::View => "View",
            Bar::Tools => "Tools",
            Bar::Scale => "Scale",
        }
    }

    /// As remembered between runs.
    fn name(self) -> &'static str {
        match self {
            Bar::File => "file",
            Bar::Edit => "edit",
            Bar::View => "view",
            Bar::Tools => "tools",
            Bar::Scale => "scale",
        }
    }

    /// Settings is on the View toolbar, and is where a toolbar is brought back: that one stays.
    pub fn can_hide(self) -> bool {
        self != Bar::View
    }
}

/// An edge of the window that toolbars sit along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    pub const ALL: [Edge; 4] = [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right];

    pub fn label(self) -> &'static str {
        match self {
            Edge::Top => "Top",
            Edge::Bottom => "Bottom",
            Edge::Left => "Left",
            Edge::Right => "Right",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Edge::Top => "top",
            Edge::Bottom => "bottom",
            Edge::Left => "left",
            Edge::Right => "right",
        }
    }

    /// Toolbars here run across the window (down it, at the sides).
    pub fn across(self) -> bool {
        matches!(self, Edge::Top | Edge::Bottom)
    }
}

/// Where a toolbar is put.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    /// In another's row, before or after it.
    Beside { other: Bar, after: bool },
    /// In a row of its own (a column, at the sides), innermost on that edge.
    NewRow(Edge),
}

/// Every toolbar's place.
#[derive(Clone, Debug, PartialEq)]
pub struct Bars {
    /// For each edge (in the order of [`Edge::ALL`]) its rows from the window's edge inward,
    /// and each row's toolbars in order. Toolbars put away keep their place.
    rows: [Vec<Vec<Bar>>; 4],
    hidden: Vec<Bar>,
    /// The toolbars stay where they are: nothing to drag them by is shown.
    pub locked: bool,
}

impl Default for Bars {
    fn default() -> Self {
        Bars {
            rows: [
                vec![
                    vec![Bar::File, Bar::Edit, Bar::View],
                    vec![Bar::Tools, Bar::Scale],
                ],
                Vec::new(),
                Vec::new(),
                Vec::new(),
            ],
            hidden: Vec::new(),
            locked: false,
        }
    }
}

impl Bars {
    /// The rows to show along an edge, without the toolbars that are put away.
    pub fn rows(&self, edge: Edge) -> Vec<Vec<Bar>> {
        self.rows[edge as usize]
            .iter()
            .map(|row| {
                row.iter()
                    .copied()
                    .filter(|b| self.shown(*b))
                    .collect::<Vec<_>>()
            })
            .filter(|row| !row.is_empty())
            .collect()
    }

    pub fn edge(&self, bar: Bar) -> Edge {
        Edge::ALL
            .into_iter()
            .find(|e| self.rows[*e as usize].iter().flatten().any(|b| *b == bar))
            .unwrap_or(Edge::Top)
    }

    pub fn shown(&self, bar: Bar) -> bool {
        !self.hidden.contains(&bar)
    }

    pub fn set_shown(&mut self, bar: Bar, shown: bool) {
        self.hidden.retain(|b| *b != bar);
        if !shown && bar.can_hide() {
            self.hidden.push(bar);
        }
    }

    /// Move a toolbar.
    pub fn put(&mut self, bar: Bar, drop: Drop) {
        match drop {
            Drop::Beside { other, .. } if other == bar => {}
            Drop::Beside { other, after } => {
                self.take(bar);
                for rows in &mut self.rows {
                    for row in rows {
                        if let Some(i) = row.iter().position(|b| *b == other) {
                            row.insert(i + usize::from(after), bar);
                            return;
                        }
                    }
                }
                // Every toolbar has a place, so this is not reached; nothing is lost if it is.
                self.rows[0].push(vec![bar]);
            }
            Drop::NewRow(edge) => {
                self.take(bar);
                self.rows[edge as usize].push(vec![bar]);
            }
        }
    }

    fn take(&mut self, bar: Bar) {
        for rows in &mut self.rows {
            for row in rows.iter_mut() {
                row.retain(|b| *b != bar);
            }
            rows.retain(|row| !row.is_empty());
        }
    }

    /// As remembered between runs: a line for each edge with its rows, `top=file edit/tools`,
    /// then what is put away and whether they are locked.
    pub fn to_text(&self) -> String {
        let names = |bars: &[Bar]| {
            let names: Vec<&str> = bars.iter().map(|b| b.name()).collect();
            names.join(" ")
        };
        let mut text = String::new();
        for edge in Edge::ALL {
            let rows: Vec<String> = self.rows[edge as usize].iter().map(|r| names(r)).collect();
            text += &format!("{}={}\n", edge.name(), rows.join("/"));
        }
        text += &format!("hidden={}\n", names(&self.hidden));
        text += &format!("locked={}\n", self.locked);
        text
    }

    /// The places as remembered. What can't be read is passed over; a toolbar not mentioned
    /// (new since it was written) is given a row of its own along the top.
    pub fn from_text(text: &str) -> Bars {
        let mut bars = Bars {
            rows: Default::default(),
            hidden: Vec::new(),
            locked: false,
        };
        let named = |name: &str| Bar::ALL.into_iter().find(|b| b.name() == name);
        let mut placed = Vec::new();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if let Some(edge) = Edge::ALL.into_iter().find(|e| e.name() == key) {
                for row in value.split('/') {
                    let mut found = Vec::new();
                    for bar in row.split_whitespace().filter_map(named) {
                        if !placed.contains(&bar) {
                            placed.push(bar);
                            found.push(bar);
                        }
                    }
                    if !found.is_empty() {
                        bars.rows[edge as usize].push(found);
                    }
                }
            } else if key == "hidden" {
                for bar in value.split_whitespace().filter_map(named) {
                    bars.set_shown(bar, false);
                }
            } else if key == "locked" {
                bars.locked = value.trim() == "true";
            }
        }
        if placed.is_empty() {
            return Bars {
                locked: bars.locked,
                ..Bars::default()
            };
        }
        for bar in Bar::ALL {
            if !placed.contains(&bar) {
                bars.rows[0].push(vec![bar]);
            }
        }
        bars
    }
}

/// Where a toolbar was drawn this frame.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub bar: Bar,
    pub edge: Edge,
    pub rect: egui::Rect,
}

/// A toolbar being dragged to a new place, and what it can be dropped on.
#[derive(Clone, Debug, Default)]
pub struct Moving {
    pub bar: Option<Bar>,
    /// The toolbars as drawn this frame, and the strip along each edge that holds them.
    pub spots: Vec<Spot>,
    pub docks: Vec<(Edge, egui::Rect)>,
    /// Where the sheet is shown: the toolbars are around it.
    pub sheet: Option<egui::Rect>,
}

impl Moving {
    /// Where a toolbar let go of at `pos` would go, and the line or strip that shows it.
    /// `None`: where it is already.
    pub fn drop_at(&self, bar: Bar, pos: egui::Pos2) -> Option<(Drop, egui::Rect)> {
        // Over toolbars: beside the nearest one, on the side of it the pointer is.
        if let Some((edge, _)) = self.docks.iter().find(|(_, r)| r.contains(pos))
            && let Some(spot) = self
                .spots
                .iter()
                .filter(|s| s.edge == *edge)
                .min_by(|a, b| {
                    a.rect
                        .distance_sq_to_pos(pos)
                        .total_cmp(&b.rect.distance_sq_to_pos(pos))
                })
        {
            if spot.bar == bar {
                return None;
            }
            let r = spot.rect;
            let (after, mark) = if edge.across() {
                let after = pos.x > r.center().x;
                let x = if after { r.right() } else { r.left() };
                (
                    after,
                    egui::Rect::from_x_y_ranges(x - 1.5..=x + 1.5, r.y_range()),
                )
            } else {
                let after = pos.y > r.center().y;
                let y = if after { r.bottom() } else { r.top() };
                (
                    after,
                    egui::Rect::from_x_y_ranges(r.x_range(), y - 1.5..=y + 1.5),
                )
            };
            let other = spot.bar;
            return Some((Drop::Beside { other, after }, mark));
        }
        // Elsewhere: a row of its own along the nearest edge of the sheet.
        let sheet = self.sheet?;
        let (edge, _) = [
            (Edge::Top, pos.y - sheet.top()),
            (Edge::Bottom, sheet.bottom() - pos.y),
            (Edge::Left, pos.x - sheet.left()),
            (Edge::Right, sheet.right() - pos.x),
        ]
        .into_iter()
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
        const THICK: f32 = 6.0;
        let mut mark = sheet;
        match edge {
            Edge::Top => mark.set_bottom(sheet.top() + THICK),
            Edge::Bottom => mark.set_top(sheet.bottom() - THICK),
            Edge::Left => mark.set_right(sheet.left() + THICK),
            Edge::Right => mark.set_left(sheet.right() - THICK),
        }
        Some((Drop::NewRow(edge), mark))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbars_are_moved_put_away_and_remembered() {
        let mut bars = Bars::default();
        assert_eq!(bars.rows(Edge::Top).len(), 2);
        assert_eq!(Bars::from_text(&bars.to_text()), bars);

        bars.put(Bar::Tools, Drop::NewRow(Edge::Left));
        assert_eq!(bars.edge(Bar::Tools), Edge::Left);
        assert_eq!(bars.rows(Edge::Left), vec![vec![Bar::Tools]]);
        assert_eq!(
            bars.rows(Edge::Top),
            vec![vec![Bar::File, Bar::Edit, Bar::View], vec![Bar::Scale]]
        );
        // Beside another, on either side of it; onto itself changes nothing.
        let (other, after) = (Bar::File, false);
        bars.put(Bar::Scale, Drop::Beside { other, after });
        let (other, after) = (Bar::Tools, true);
        bars.put(Bar::Edit, Drop::Beside { other, after });
        let before = bars.clone();
        bars.put(
            Bar::Edit,
            Drop::Beside {
                other: Bar::Edit,
                after,
            },
        );
        assert_eq!(bars, before);
        assert_eq!(
            bars.rows(Edge::Top),
            vec![vec![Bar::Scale, Bar::File, Bar::View]]
        );
        assert_eq!(bars.rows(Edge::Left), vec![vec![Bar::Tools, Bar::Edit]]);

        // Put away, a toolbar keeps its place; the one with Settings on it can't be.
        bars.set_shown(Bar::Edit, false);
        bars.set_shown(Bar::View, false);
        assert!(!bars.shown(Bar::Edit) && bars.shown(Bar::View));
        assert_eq!(bars.rows(Edge::Left), vec![vec![Bar::Tools]]);
        bars.locked = true;
        let again = Bars::from_text(&bars.to_text());
        assert_eq!(again, bars);
        bars.set_shown(Bar::Edit, true);
        assert_eq!(bars.rows(Edge::Left), vec![vec![Bar::Tools, Bar::Edit]]);

        // What can't be read is the usual; a toolbar not mentioned is still there.
        assert_eq!(Bars::from_text("nonsense"), Bars::default());
        let some = Bars::from_text("left=tools tools what\nhidden=view scale\n");
        assert_eq!(some.rows(Edge::Left), vec![vec![Bar::Tools]]);
        assert_eq!(
            some.rows(Edge::Top),
            vec![vec![Bar::File], vec![Bar::Edit], vec![Bar::View]]
        );
        assert!(!some.shown(Bar::Scale));
    }
}

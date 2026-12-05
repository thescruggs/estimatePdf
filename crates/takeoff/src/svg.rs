//! A debugging overlay: the extracted linework as SVG, with hits and selected runs marked.
//! Rendering this next to the PDF shows what the engine saw and what it counted.

use std::fmt::Write;

use crate::{Rect, extract::Page, symbol::Hit};

#[derive(Clone, Debug, Default)]
pub struct Overlay<'a> {
    /// Symbol hits, each drawn as a numbered box.
    pub hits: &'a [Hit],
    /// Segment ids to highlight (a selected run).
    pub highlight: &'a [usize],
    /// A region to outline (the template's source).
    pub region: Option<Rect>,
    pub title: &'a str,
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn render(page: &Page, overlay: &Overlay) -> String {
    let mut out = String::new();
    let (w, h) = (page.width.max(1.0), page.height.max(1.0));
    let _ = writeln!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w:.2} {h:.2}" width="{w:.0}" height="{h:.0}">"#
    );
    let _ = writeln!(
        out,
        r#"<title>{}</title><rect width="100%" height="100%" fill="white"/>"#,
        esc(overlay.title)
    );
    // One path element per style keeps large sheets manageable.
    let mut by_style: Vec<String> = vec![String::new(); page.styles.len()];
    for s in &page.segments {
        if let Some(d) = by_style.get_mut(s.style as usize) {
            let _ = write!(
                d,
                "M{:.2} {:.2}L{:.2} {:.2}",
                s.a[0], s.a[1], s.b[0], s.b[1]
            );
        }
    }
    for (style, d) in page.styles.iter().zip(&by_style) {
        if d.is_empty() {
            continue;
        }
        // Fills are drawn as thin outlines; near-white ink is darkened so it stays visible.
        let color = match style.color {
            Some([r, g, b]) if u32::from(r) + u32::from(g) + u32::from(b) > 690 => {
                "#bbbbbb".to_string()
            }
            Some(_) => style.color_hex(),
            None => "#888888".to_string(),
        };
        let width = if style.stroked() {
            style.width().clamp(0.25, 6.0)
        } else {
            0.2
        };
        let dash = if style.dash.is_empty() {
            String::new()
        } else {
            let d: Vec<String> = style
                .dash
                .iter()
                .map(|v| format!("{:.2}", f64::from(*v) / 100.0))
                .collect();
            format!(r#" stroke-dasharray="{}""#, d.join(" "))
        };
        let _ = writeln!(
            out,
            r#"<path d="{d}" fill="none" stroke="{color}" stroke-width="{width:.2}"{dash}><title>{}</title></path>"#,
            esc(&style.label())
        );
    }
    if !overlay.highlight.is_empty() {
        let mut d = String::new();
        for i in overlay.highlight {
            if let Some(s) = page.segments.get(*i) {
                let _ = write!(
                    d,
                    "M{:.2} {:.2}L{:.2} {:.2}",
                    s.a[0], s.a[1], s.b[0], s.b[1]
                );
            }
        }
        let _ = writeln!(
            out,
            r##"<path d="{d}" fill="none" stroke="#ff00cc" stroke-width="2.2" stroke-opacity="0.55" stroke-linecap="round"/>"##
        );
    }
    if let Some(r) = overlay.region {
        let _ = writeln!(
            out,
            r##"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" fill="none" stroke="#0066ff" stroke-width="1" stroke-dasharray="3 2"/>"##,
            r[0],
            r[1],
            r[2] - r[0],
            r[3] - r[1]
        );
    }
    let font = (w.min(h) / 90.0).clamp(5.0, 14.0);
    for (n, hit) in overlay.hits.iter().enumerate() {
        let r = hit.rect;
        let _ = writeln!(
            out,
            r##"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" fill="#ff2200" fill-opacity="0.12" stroke="#ff2200" stroke-width="0.8"><title>#{} score {:.2} clutter {:.2} angle {:.0}</title></rect>"##,
            r[0] - 1.5,
            r[1] - 1.5,
            r[2] - r[0] + 3.0,
            r[3] - r[1] + 3.0,
            n + 1,
            hit.score,
            hit.clutter,
            hit.angle
        );
        let _ = writeln!(
            out,
            r##"<text x="{:.2}" y="{:.2}" font-family="sans-serif" font-size="{font:.1}" fill="#cc1100">{}</text>"##,
            r[2] + 2.5,
            r[1] + font * 0.4,
            n + 1
        );
    }
    out.push_str("</svg>\n");
    out
}

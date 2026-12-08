//! Where the lettering's ink is: the outline of every letter drawn on a page, as the renderer
//! draws it.
//!
//! [`crate::text`] reads lines of text with boxes worked out from the font's stated widths and
//! heights, which is as good as what the font says about itself: a font with widths that are
//! wrong, or a height far from that of its capitals, gives boxes that are too long or too tall.
//! Here the page is run through the renderer's interpreter with a device that paints nothing
//! and notes each letter's outline, so a counted tag can be boxed on what is actually drawn.
//!
//! Letters without outlines (Type 3 fonts) are not seen; a line with any falls back to its
//! worked-out box.

use hayro::hayro_interpret::font::Glyph;
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, GlyphDrawMode, Image, InterpreterCache,
    InterpreterSettings, Paint, PathDrawMode, SoftMask, TransformExt, interpret_page,
};
use hayro::hayro_syntax::Pdf;
use kurbo::{Affine, BezPath, Rect, Shape};
use pdfcraft_cos::Document;

/// No more letters than this are kept from one page.
const MAX_LETTERS: usize = 400_000;

/// One letter and the box of its ink, in display space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Letter {
    pub ch: char,
    pub rect: [f32; 4],
}

struct Letters {
    out: Vec<Letter>,
}

impl<'a> Device<'a> for Letters {
    fn set_soft_mask(&mut self, _: Option<SoftMask<'a>>) {}
    fn set_blend_mode(&mut self, _: BlendMode) {}
    fn draw_path(&mut self, _: &BezPath, _: Affine, _: &Paint<'a>, _: &PathDrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_glyph(
        &mut self,
        glyph: &Glyph<'a>,
        transform: Affine,
        glyph_transform: Affine,
        _: &Paint<'a>,
        _: &GlyphDrawMode,
    ) {
        if self.out.len() >= MAX_LETTERS {
            return;
        }
        let Glyph::Outline(g) = glyph else {
            return;
        };
        let Some(text) = g.as_unicode() else {
            return;
        };
        let text = match text {
            BfString::Char(c) => c.to_string(),
            BfString::String(s) => s,
        };
        let outline = g.outline();
        // A space has no ink.
        if outline.elements().is_empty() {
            return;
        }
        let b = ((transform * glyph_transform) * outline).bounding_box();
        let fine = [b.x0, b.y0, b.x1, b.y1].iter().all(|v| v.is_finite())
            && b.width() < 10_000.0
            && b.height() < 10_000.0;
        if !fine {
            return;
        }
        // The letters of a ligature share its ink evenly, along its longer side.
        let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
        let n = chars.len().max(1) as f64;
        for (i, ch) in chars.into_iter().enumerate() {
            let (a, z) = (i as f64 / n, (i + 1) as f64 / n);
            let r = if b.width() >= b.height() {
                [b.x0 + b.width() * a, b.y0, b.x0 + b.width() * z, b.y1]
            } else {
                [b.x0, b.y0 + b.height() * a, b.x1, b.y0 + b.height() * z]
            };
            self.out.push(Letter {
                ch,
                rect: [r[0] as f32, r[1] as f32, r[2] as f32, r[3] as f32],
            });
        }
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: Affine) {}
    fn pop_clip_path(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// The letters drawn on a page, in the order they are drawn, in display space for a page
/// shown `width` by `height`. A page that can't be interpreted has none.
pub(crate) fn letters(doc: &Document, index: usize, width: f64, height: f64) -> Vec<Letter> {
    let bytes = doc.bytes().clone();
    // The interpreter is not ours: whatever it does with a broken file, the takeoff goes on
    // with the worked-out boxes.
    std::panic::catch_unwind(move || {
        let pdf = Pdf::new(bytes).ok()?;
        let page = pdf.pages().get(index)?;
        let (w, h) = page.render_dimensions();
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let cache = InterpreterCache::new();
        let mut ctx = Context::new(
            page.initial_transform(true).to_kurbo(),
            Rect::new(0.0, 0.0, f64::from(w), f64::from(h)),
            &cache,
            page.xref(),
            InterpreterSettings::default(),
        );
        let mut device = Letters { out: Vec::new() };
        interpret_page(page, &mut ctx, &mut device);
        // The renderer's page is the displayed page but for `/UserUnit`.
        let (sx, sy) = (
            (width / f64::from(w)) as f32,
            (height / f64::from(h)) as f32,
        );
        for l in &mut device.out {
            l.rect = [
                l.rect[0] * sx,
                l.rect[1] * sy,
                l.rect[2] * sx,
                l.rect[3] * sy,
            ];
        }
        Some(device.out)
    })
    .ok()
    .flatten()
    .unwrap_or_default()
}

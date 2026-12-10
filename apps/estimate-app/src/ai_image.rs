//! Pictures for the assistant: a rendered sheet with the takeoff and a numbered grid drawn on
//! it, written as a PNG. There is no lettering here beyond numbers, drawn from a tiny built-in
//! font, so nothing depends on a font file.

/// An opaque RGB picture.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    rgb: Vec<u8>,
}

/// The digits 0–9, a minus and a point, 3 wide and 5 high, one row per entry, top first.
const GLYPHS: [(char, [u8; 5]); 12] = [
    ('0', [0b111, 0b101, 0b101, 0b101, 0b111]),
    ('1', [0b010, 0b110, 0b010, 0b010, 0b111]),
    ('2', [0b111, 0b001, 0b111, 0b100, 0b111]),
    ('3', [0b111, 0b001, 0b111, 0b001, 0b111]),
    ('4', [0b101, 0b101, 0b111, 0b001, 0b001]),
    ('5', [0b111, 0b100, 0b111, 0b001, 0b111]),
    ('6', [0b111, 0b100, 0b111, 0b101, 0b111]),
    ('7', [0b111, 0b001, 0b010, 0b010, 0b010]),
    ('8', [0b111, 0b101, 0b111, 0b101, 0b111]),
    ('9', [0b111, 0b101, 0b111, 0b001, 0b111]),
    ('-', [0b000, 0b000, 0b111, 0b000, 0b000]),
    ('.', [0b000, 0b000, 0b000, 0b000, 0b010]),
];

impl Picture {
    /// A white picture.
    pub fn blank(width: usize, height: usize) -> Self {
        Picture {
            width,
            height,
            rgb: vec![255; width * height * 3],
        }
    }

    /// From the renderer's premultiplied RGBA, which is drawn on white and so is opaque.
    pub fn from_rgba(width: usize, height: usize, rgba: &[u8]) -> Option<Self> {
        if width == 0 || height == 0 || rgba.len() != width * height * 4 {
            return None;
        }
        let rgb = rgba
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        Some(Picture { width, height, rgb })
    }

    /// Paint one pixel, mixing `color` over what is there by `alpha` (0–255). Off the picture
    /// is nowhere.
    fn put(&mut self, x: i64, y: i64, color: [u8; 3], alpha: u8) {
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
            return;
        }
        let i = (y as usize * self.width + x as usize) * 3;
        for (c, new) in color.iter().enumerate() {
            let old = u32::from(self.rgb[i + c]);
            let a = u32::from(alpha);
            self.rgb[i + c] = ((old * (255 - a) + u32::from(*new) * a) / 255) as u8;
        }
    }

    /// A filled box, corners in pixels.
    pub fn fill(&mut self, x0: i64, y0: i64, x1: i64, y1: i64, color: [u8; 3], alpha: u8) {
        let (x0, x1) = (x0.max(0), x1.min(self.width as i64));
        let (y0, y1) = (y0.max(0), y1.min(self.height as i64));
        for y in y0..y1 {
            for x in x0..x1 {
                self.put(x, y, color, alpha);
            }
        }
    }

    /// A line `thick` pixels wide.
    pub fn line(&mut self, a: [f64; 2], b: [f64; 2], color: [u8; 3], thick: i64, alpha: u8) {
        if !a.iter().chain(&b).all(|v| v.is_finite()) {
            return;
        }
        // Only the part on the picture is walked: a line can run far off it.
        let (w, h) = (self.width as f64, self.height as f64);
        let Some((a, b)) = clip(a, b, [-4.0, -4.0, w + 4.0, h + 4.0]) else {
            return;
        };
        let steps = (b[0] - a[0]).abs().max((b[1] - a[1]).abs()).ceil().max(1.0);
        let (dx, dy) = ((b[0] - a[0]) / steps, (b[1] - a[1]) / steps);
        let half = thick / 2;
        for i in 0..=steps as i64 {
            let (x, y) = (
                (a[0] + dx * i as f64).round() as i64,
                (a[1] + dy * i as f64).round() as i64,
            );
            for oy in 0..thick {
                for ox in 0..thick {
                    self.put(x + ox - half, y + oy - half, color, alpha);
                }
            }
        }
    }

    /// The outline of a box.
    pub fn outline(&mut self, r: [f64; 4], color: [u8; 3], thick: i64) {
        let corners = [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]];
        for i in 0..4 {
            self.line(corners[i], corners[(i + 1) % 4], color, thick, 255);
        }
    }

    /// How wide `text` is drawn at `size` pixels per dot of the font.
    pub fn text_width(text: &str, size: i64) -> i64 {
        text.chars().count() as i64 * 4 * size - size
    }

    /// A number, with its top-left corner at `(x, y)`, on a white patch so it reads over
    /// linework. Characters the font does not have are left blank.
    pub fn number(&mut self, x: i64, y: i64, text: &str, size: i64, color: [u8; 3]) {
        let width = Self::text_width(text, size);
        self.fill(
            x - size,
            y - size,
            x + width + size,
            y + 6 * size,
            [255, 255, 255],
            230,
        );
        for (n, ch) in text.chars().enumerate() {
            let Some((_, rows)) = GLYPHS.iter().find(|g| g.0 == ch) else {
                continue;
            };
            let left = x + n as i64 * 4 * size;
            for (row, bits) in rows.iter().enumerate() {
                for col in 0..3 {
                    if bits & (0b100 >> col) != 0 {
                        let (px, py) = (left + col * size, y + row as i64 * size);
                        self.fill(px, py, px + size, py + size, color, 255);
                    }
                }
            }
        }
    }

    /// The picture as a PNG file.
    pub fn png(&self) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer
            .write_image_data(&self.rgb)
            .map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())?;
        Ok(out)
    }
}

/// The part of the line `a`–`b` inside the box `r`, if any (Liang–Barsky).
fn clip(a: [f64; 2], b: [f64; 2], r: [f64; 4]) -> Option<([f64; 2], [f64; 2])> {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (p, q) in [
        (-dx, a[0] - r[0]),
        (dx, r[2] - a[0]),
        (-dy, a[1] - r[1]),
        (dy, r[3] - a[1]),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
        }
    }
    (t0 <= t1).then(|| {
        (
            [a[0] + t0 * dx, a[1] + t0 * dy],
            [a[0] + t1 * dx, a[1] + t1 * dy],
        )
    })
}

/// A spacing for grid lines that puts about eight across `span`: 1, 2 or 5 times a power of
/// ten.
pub fn grid_step(span: f64) -> f64 {
    let rough = (span / 8.0).max(1e-6);
    let power = 10f64.powf(rough.log10().floor());
    let lead = rough / power;
    let nice = if lead < 1.5 {
        1.0
    } else if lead < 3.5 {
        2.0
    } else if lead < 7.5 {
        5.0
    } else {
        10.0
    };
    (nice * power).max(1.0)
}

/// Bytes as base64, the way a tool result carries a picture.
pub fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = u32::from(chunk[0]) << 16
            | u32::from(*chunk.get(1).unwrap_or(&0)) << 8
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_pads_as_the_standard_says() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn grid_steps_are_round_numbers() {
        assert_eq!(grid_step(400.0), 50.0);
        assert_eq!(grid_step(3024.0), 500.0);
        assert_eq!(grid_step(60.0), 10.0);
        assert_eq!(grid_step(2.0), 1.0);
    }

    #[test]
    fn a_line_far_off_the_picture_draws_only_what_is_on_it() {
        let mut p = Picture::blank(20, 20);
        p.line([-1e9, 10.0], [1e9, 10.0], [0, 0, 0], 1, 255);
        assert_eq!(&p.rgb[(10 * 20 + 5) * 3..][..3], &[0, 0, 0]);
        assert_eq!(&p.rgb[(5 * 20 + 5) * 3..][..3], &[255, 255, 255]);
        assert!(p.png().is_ok_and(|b| b.starts_with(b"\x89PNG")));
    }
}

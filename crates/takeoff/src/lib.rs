//! Quantity takeoff from vector PDF drawings.
//!
//! * [`extract`] turns a page into styled line segments in *display space*: points (1/72 in),
//!   origin at the top-left of the page as shown, y down, after `/Rotate`, the crop box and
//!   `/UserUnit`. Every coordinate in this crate's API is in that space, so it lines up with what
//!   a viewer shows and with a rendered image (pixel = point × dpi / 72).
//! * [`symbol`] counts copies of a symbol picked from a region of a page.
//! * [`runs`] totals the length of linework by style, or of the run under a picked point.
//! * [`scale`] parses drawing scales (`1/8in=1ft`, `1:100`).
//! * [`job`] is the saved takeoff: sheets, their scales, counted items with manual corrections,
//!   and measured runs. [`snap`] snaps a clicked point to the drawing's linework.
//! * [`columns`] reads the column grid from its bubbles, and finds the part of the building
//!   two sheets both show.
//! * [`text`] reads the page's text: tags to count, sheet numbers, scale notes.
//! * [`revise`] compares a sheet with its revision; [`markup`] writes the takeoff onto a copy
//!   of the drawings.
//! * [`svg`] writes a debugging overlay of the extracted geometry and the results.
//!
//! Everything read from a PDF is untrusted: extraction is lenient, bounded, and reports what it
//! skipped instead of failing.

pub mod columns;
pub mod discover;
pub mod extract;
pub mod grid;
mod ink;
pub mod job;
pub mod markup;
pub mod revise;
pub mod runs;
pub mod scale;
pub mod snap;
pub mod svg;
pub mod symbol;
pub mod text;

#[cfg(test)]
mod synth;
#[cfg(test)]
mod tests;

use std::sync::Arc;

pub use extract::{Page, Paint, Segment, Style, extract_page, page_count};
pub use pdfcraft_cos::Document;

pub type Point = [f64; 2];
/// `[x0, y0, x1, y1]` with `x0 <= x1` and `y0 <= y1`.
pub type Rect = [f64; 4];

#[derive(Debug, thiserror::Error)]
pub enum TakeoffError {
    #[error("{path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("could not open the PDF: {0}")]
    Pdf(#[from] pdfcraft_cos::CosError),
    #[error("page {0} does not exist")]
    NoSuchPage(usize),
    #[error("{0}")]
    Invalid(String),
    #[error("the job file is not readable: {0}")]
    Job(String),
}

pub type Result<T> = std::result::Result<T, TakeoffError>;

/// The largest file [`read`] takes in. Far beyond any drawing set or takeoff, but short of
/// running out of memory on a path that names something endless.
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Read a file, naming it in the error.
///
/// A path comes from a saved takeoff or from the assistant, so it may name a device, a pipe or
/// a folder: only an ordinary file is read, and no more of it than [`MAX_FILE_BYTES`], even if
/// it grows while being read.
pub fn read(path: &std::path::Path) -> Result<Vec<u8>> {
    use std::io::Read;
    let io = |source| TakeoffError::Io {
        path: path.display().to_string(),
        source,
    };
    let not_a_file = || {
        TakeoffError::Invalid(format!(
            "{} is not an ordinary file, so it was not read",
            path.display()
        ))
    };
    // Looked at before opening, since opening a pipe waits for something to write to it.
    if !std::fs::metadata(path).map_err(io)?.is_file() {
        return Err(not_a_file());
    }
    let file = std::fs::File::open(path).map_err(io)?;
    let meta = file.metadata().map_err(io)?;
    if !meta.is_file() {
        return Err(not_a_file());
    }
    let too_big = || {
        TakeoffError::Invalid(format!(
            "{} is larger than {} GB, too large to read",
            path.display(),
            MAX_FILE_BYTES >> 30
        ))
    };
    if meta.len() > MAX_FILE_BYTES {
        return Err(too_big());
    }
    let mut data = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(io)?;
    if data.len() as u64 > MAX_FILE_BYTES {
        return Err(too_big());
    }
    Ok(data)
}

/// Open a PDF file.
pub fn open(path: &std::path::Path) -> Result<Document> {
    Ok(Document::open(Arc::new(read(path)?))?)
}

pub(crate) fn dist(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Distance from `p` to the segment `a`–`b`.
pub(crate) fn point_segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    if len2 <= f64::EPSILON {
        return dist(p, a);
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0);
    dist(p, [a[0] + t * dx, a[1] + t * dy])
}

pub(crate) fn rect_of(points: impl IntoIterator<Item = Point>) -> Option<Rect> {
    let mut r: Option<Rect> = None;
    for p in points {
        r = Some(match r {
            None => [p[0], p[1], p[0], p[1]],
            Some(r) => [
                r[0].min(p[0]),
                r[1].min(p[1]),
                r[2].max(p[0]),
                r[3].max(p[1]),
            ],
        });
    }
    r
}

pub(crate) fn in_rect(p: Point, r: Rect, eps: f64) -> bool {
    p[0] >= r[0] - eps && p[0] <= r[2] + eps && p[1] >= r[1] - eps && p[1] <= r[3] + eps
}

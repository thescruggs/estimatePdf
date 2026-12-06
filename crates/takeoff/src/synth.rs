//! Synthetic PDFs for tests: one page whose content stream, resources and extra objects are given
//! as text. No drawing files are needed (or allowed) in the test suite.

use std::sync::Arc;

use pdfcraft_cos::Document;

/// A stream object body.
pub fn stream(dict: &str, data: &str) -> String {
    format!(
        "<< {dict} /Length {} >>\nstream\n{data}\nendstream",
        data.len()
    )
}

/// One page of `w`×`h` points. `extra` objects are numbered from 5.
pub fn pdf(
    w: f64,
    h: f64,
    page_attrs: &str,
    resources: &str,
    content: &str,
    extra: &[String],
) -> Document {
    pdf_with_catalog("", w, h, page_attrs, resources, content, extra)
}

/// The same, with more entries in the document catalog (layers).
pub fn pdf_with_catalog(
    catalog: &str,
    w: f64,
    h: f64,
    page_attrs: &str,
    resources: &str,
    content: &str,
    extra: &[String],
) -> Document {
    let mut objs = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] {page_attrs} /Resources << {resources} >> /Contents 4 0 R >>"
        ),
        stream("", content),
    ];
    objs.extend(extra.iter().cloned());
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    Document::open(Arc::new(out)).expect("synthetic PDF opens")
}

/// The test symbol in its own coordinates: a 10×10 box, one diagonal and an 8-point tail.
pub const SYMBOL: &str = "0 0 10 10 re S 0 0 m 10 10 l S 5 0 m 5 -8 l S";

/// `body` drawn at (`x`, `y`), turned by `degrees` (counter-clockwise in PDF space).
pub fn placed(body: &str, x: f64, y: f64, degrees: f64) -> String {
    let (s, c) = degrees.to_radians().sin_cos();
    format!("q {c:.6} {s:.6} {:.6} {c:.6} {x} {y} cm {body} Q\n", -s)
}

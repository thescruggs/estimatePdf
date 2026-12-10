//! `estimate`: quantity takeoff from PDF drawings on the command line.
//!
//! Coordinates are display points: 1/72 in, origin at the top-left of the page as shown, y down.
//! On an image rendered at D dpi that is `pixel × 72 / D`.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::{Args, Parser, Subcommand, ValueEnum};
use serde::Serialize;
use takeoff::{
    Page, Rect, Style, TakeoffError,
    extract::PageKind,
    runs::{RunIndex, TraceOptions, length, style_totals},
    scale::{Scale, Unit},
    svg::{Overlay, render},
    symbol::{Hit, MatchOptions, PageIndex, Rotation, find, template_from_region},
};

#[derive(Parser)]
#[command(
    name = "estimate",
    version,
    about = "Count symbols and total run lengths on PDF drawings"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Report what each page is made of: vector or scan, linework, styles, layers, blocks.
    Inspect(Inspect),
    /// Count copies of a symbol, picked from a region of one page, on every drawing.
    Count(Count),
    /// Total the length of linework by style, or of the run or style under a picked point.
    Length(Length),
    /// Write the extracted linework of a page as SVG.
    Svg(Svg),
    /// Print the quantities of a takeoff saved by the viewer (estimate-app).
    Report(Report),
    /// List the column lines read from each page, and the parts two pages both show.
    Grids(Grids),
    /// List the symbols Find symbols would offer: shapes that repeat, with their counts.
    Symbols(Symbols),
    /// List the tags Find tags would offer, or with --lines every line of text as read.
    Tags(Tags),
}

#[derive(Args)]
struct Symbols {
    /// PDF drawings.
    #[arg(required = true)]
    files: Vec<PathBuf>,
    /// How many to offer at most.
    #[arg(long, default_value_t = 60)]
    limit: usize,
    /// How far (points) page ink may be from where the symbol puts it.
    #[arg(long, default_value_t = 0.6)]
    tolerance: f64,
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct Tags {
    /// PDF drawings.
    #[arg(required = true)]
    files: Vec<PathBuf>,
    /// How many to offer at most.
    #[arg(long, default_value_t = 300)]
    limit: usize,
    /// Print every line of text with its box instead of the tags.
    #[arg(long)]
    lines: bool,
}

#[derive(Args)]
struct Grids {
    /// PDF drawings.
    #[arg(required = true)]
    files: Vec<PathBuf>,
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct Report {
    /// The takeoff file (.json).
    job: PathBuf,
    /// Write the quantities as CSV instead of printing them.
    #[arg(long)]
    csv: Option<PathBuf>,
    /// Write a flat list for Accubid to import: Item, Qty, Unit, Part, Location, Group, Note.
    #[arg(long)]
    accubid: Option<PathBuf>,
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct Inspect {
    /// PDF drawings.
    #[arg(required = true)]
    files: Vec<PathBuf>,
    /// List every line style on each page.
    #[arg(long)]
    styles: bool,
    #[arg(long)]
    json: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum RotationArg {
    Any,
    Right,
    None,
}

#[derive(Args)]
struct Count {
    /// PDF drawings to count on.
    #[arg(required = true)]
    files: Vec<PathBuf>,
    /// The symbol's bounding region on the template page: x0,y0,x1,y1 in display points.
    #[arg(long, value_parser = parse_rect)]
    region: Rect,
    /// The drawing the region is on (default: the first file).
    #[arg(long)]
    from: Option<PathBuf>,
    /// The page the region is on (from 1).
    #[arg(long, default_value_t = 1)]
    page: usize,
    /// A name for the symbol in reports.
    #[arg(long, default_value = "symbol")]
    name: String,
    /// How far (points) linework may be from where the symbol puts it.
    #[arg(long, default_value_t = 0.4)]
    tolerance: f64,
    /// Fraction of the symbol's linework that must be present (0–1).
    #[arg(long, default_value_t = 0.9)]
    min_score: f64,
    /// Rotations a copy may have.
    #[arg(long, value_enum, default_value = "any")]
    rotation: RotationArg,
    /// Also count mirror images.
    #[arg(long)]
    mirror: bool,
    /// Ignore filled shapes (text outlines, solid fills) in the symbol and on the drawings.
    #[arg(long)]
    strokes_only: bool,
    /// Drop hits with more foreign linework inside them than this fraction of the symbol's.
    #[arg(long)]
    max_clutter: Option<f64>,
    /// Write one row per hit to this CSV file.
    #[arg(long)]
    csv: Option<PathBuf>,
    /// Write an SVG overlay of each page with hits into this directory.
    #[arg(long)]
    svg_dir: Option<PathBuf>,
    #[arg(long)]
    json: bool,
}

#[derive(Clone, Copy, ValueEnum, PartialEq)]
enum PickMode {
    /// Everything drawn in the picked line's style, on every drawing.
    Style,
    /// The connected run containing the picked line, on its page.
    Run,
}

#[derive(Args)]
struct Length {
    /// PDF drawings.
    #[arg(required = true)]
    files: Vec<PathBuf>,
    /// Drawing scale, e.g. 1/8in=1ft, 1"=20', 1:100. Without it lengths are sheet inches.
    #[arg(long)]
    scale: Option<String>,
    /// Unit for 1:N scales and unscaled output: in, ft, mm, cm, m.
    #[arg(long, default_value = "ft")]
    unit: String,
    /// A point on a line, x,y in display points. Without it every style is totalled.
    #[arg(long, value_parser = parse_point)]
    pick: Option<[f64; 2]>,
    /// The drawing the picked point is on (default: the first file).
    #[arg(long)]
    from: Option<PathBuf>,
    /// The page the picked point is on (from 1).
    #[arg(long, default_value_t = 1)]
    page: usize,
    /// What the picked point selects.
    #[arg(long, value_enum, default_value = "style")]
    mode: PickMode,
    /// How far (points) the pick may be from a line.
    #[arg(long, default_value_t = 4.0)]
    pick_radius: f64,
    /// With --mode run: follow joined lines of any style.
    #[arg(long)]
    any_style: bool,
    /// How close (points) two lines must come to count as joined.
    #[arg(long, default_value_t = 0.5)]
    join_tolerance: f64,
    /// Skip styles whose total sheet length is under this many points.
    #[arg(long, default_value_t = 0.0)]
    min_points: f64,
    #[arg(long)]
    csv: Option<PathBuf>,
    /// Write an SVG overlay of each page with the selected linework into this directory.
    #[arg(long)]
    svg_dir: Option<PathBuf>,
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct Svg {
    file: PathBuf,
    /// Page (from 1).
    #[arg(long, default_value_t = 1)]
    page: usize,
    #[arg(long, short)]
    out: PathBuf,
}

fn numbers<const N: usize>(s: &str) -> Result<[f64; N], String> {
    let v: Vec<f64> = s
        .split(',')
        .map(|p| {
            p.trim()
                .parse::<f64>()
                .map_err(|_| format!("'{p}' is not a number"))
        })
        .collect::<Result<_, _>>()?;
    if v.iter().any(|x| !x.is_finite()) {
        return Err("coordinates must be finite".into());
    }
    v.try_into()
        .map_err(|_| format!("expected {N} comma-separated numbers"))
}

fn parse_rect(s: &str) -> Result<Rect, String> {
    let [a, b, c, d] = numbers::<4>(s)?;
    Ok([a.min(c), b.min(d), a.max(c), b.max(d)])
}

fn parse_point(s: &str) -> Result<[f64; 2], String> {
    numbers::<2>(s)
}

type Res<T> = Result<T, TakeoffError>;

fn invalid(s: impl Into<String>) -> TakeoffError {
    TakeoffError::Invalid(s.into())
}

fn drawing_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

fn write(path: &Path, text: &str) -> Res<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|source| TakeoffError::Io {
            path: dir.display().to_string(),
            source,
        })?;
    }
    std::fs::write(path, text).map_err(|source| TakeoffError::Io {
        path: path.display().to_string(),
        source,
    })
}

/// A CSV field: quoted when needed, and never starting a spreadsheet formula.
fn field(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@']) {
        format!("'{s}")
    } else {
        s.to_string()
    };
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

fn svg_path(dir: &Path, file: &Path, page: usize) -> PathBuf {
    let stem = file
        .file_stem()
        .map_or_else(|| "drawing".into(), |s| s.to_string_lossy().into_owned());
    dir.join(format!("{stem}-p{page}.svg"))
}

fn print_json<T: Serialize>(value: &T) -> Res<()> {
    let text = serde_json::to_string_pretty(value).map_err(|e| invalid(e.to_string()))?;
    println!("{text}");
    Ok(())
}

/// Whether two paths name the same file, however each was written.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
}

/// Every page of every file, in order. A file that can't be opened stops the command: totals
/// that silently leave a drawing out are worse than none.
fn each_page(files: &[PathBuf], mut f: impl FnMut(&Path, &Page) -> Res<()>) -> Res<()> {
    for file in files {
        let doc = takeoff::open(file)?;
        for i in 0..takeoff::page_count(&doc) {
            let page = takeoff::extract_page(&doc, i)?;
            if page.truncated {
                eprintln!(
                    "warning: {} page {}: the page is too large to read completely; results are partial",
                    file.display(),
                    i + 1
                );
            }
            if page.unreadable > 0 {
                eprintln!(
                    "warning: {} page {}: {} content stream(s) could not be decoded",
                    file.display(),
                    i + 1,
                    page.unreadable
                );
            }
            f(file, &page)?;
        }
    }
    Ok(())
}

/// The column lines of every page, and where a later page shows what an earlier one does.
fn grids(args: &Grids) -> Res<()> {
    use takeoff::columns::{GridLine, Gridded, columns, duplicates};
    let mut pages: Vec<(String, Vec<GridLine>)> = Vec::new();
    each_page(&args.files, |file, page| {
        let name = format!("{} p{}", file.display(), page.index + 1);
        pages.push((name, columns(page)));
        Ok(())
    })?;
    let gridded: Vec<Gridded> = pages
        .iter()
        .enumerate()
        .map(|(i, (_, lines))| Gridded {
            sheet: i as u64,
            zone: "",
            lines,
        })
        .collect();
    let found = duplicates(&gridded);
    if args.json {
        #[derive(Serialize)]
        struct Out<'a> {
            pages: Vec<(&'a str, &'a [GridLine])>,
            overlaps: &'a [takeoff::columns::Duplicate],
        }
        let out = Out {
            pages: pages
                .iter()
                .map(|(n, l)| (n.as_str(), l.as_slice()))
                .collect(),
            overlaps: &found,
        };
        return print_json(&out);
    }
    for (name, lines) in &pages {
        if lines.is_empty() {
            println!("{name}: no column lines read");
            continue;
        }
        let list = |vertical: bool| -> String {
            let labels: Vec<String> = lines
                .iter()
                .filter(|l| l.vertical == vertical)
                .map(|l| format!("{} @{:.0}", l.label, l.at))
                .collect();
            if labels.is_empty() {
                "none".to_string()
            } else {
                labels.join(", ")
            }
        };
        println!(
            "{name}:\n  across (x): {}\n  down (y): {}",
            list(true),
            list(false)
        );
    }
    for d in &found {
        let o = &d.overlap;
        let r = d.rect;
        println!(
            "{} shows grids {}-{} x {}-{} again (also on {}){}: box {:.0},{:.0},{:.0},{:.0}",
            pages[d.sheet as usize].0,
            o.across[0],
            o.across[1],
            o.down[0],
            o.down[1],
            pages[d.other as usize].0,
            if o.whole {
                ", the same grid on both"
            } else {
                ""
            },
            r[0],
            r[1],
            r[2],
            r[3]
        );
    }
    if found.is_empty() {
        println!("No two pages share column lines.");
    }
    Ok(())
}

/// Every page of the files, kept, with a name for each.
fn all_pages(files: &[PathBuf]) -> Res<Vec<(String, Page)>> {
    let mut pages = Vec::new();
    each_page(files, |file, page| {
        pages.push((
            format!("{} p{}", drawing_name(file), page.index + 1),
            page.clone(),
        ));
        Ok(())
    })?;
    Ok(pages)
}

fn symbols(args: &Symbols) -> Res<()> {
    let pages = all_pages(&args.files)?;
    let refs: Vec<&Page> = pages.iter().map(|p| &p.1).collect();
    let options = MatchOptions {
        tolerance: args.tolerance,
        ..MatchOptions::default()
    };
    let started = std::time::Instant::now();
    let found = takeoff::discover::discover(&refs, &options, args.limit);
    #[derive(Serialize)]
    struct Row<'a> {
        id: usize,
        drawing: &'a str,
        rect: Rect,
        segments: usize,
        counts: Vec<usize>,
        variants: usize,
        inside_bigger: usize,
        /// The box of every copy, per page: the symbol's own, then the variants.
        hits: Vec<Vec<Rect>>,
        variant_hits: Vec<Vec<Rect>>,
    }
    let boxes = |per_page: &[Vec<Hit>]| -> Vec<Vec<Rect>> {
        per_page
            .iter()
            .map(|hits| hits.iter().map(|h| h.rect).collect())
            .collect()
    };
    let rows: Vec<Row> = found
        .iter()
        .map(|d| Row {
            id: d.id,
            drawing: &pages[d.page].0,
            rect: d.rect,
            segments: d.template.segments.len(),
            counts: d.hits.iter().map(Vec::len).collect(),
            variants: d.extra.iter().map(Vec::len).sum(),
            inside_bigger: d.inside.iter().map(Vec::len).sum(),
            hits: boxes(&d.hits),
            variant_hits: boxes(&d.extra),
        })
        .collect();
    if args.json {
        return print_json(&rows);
    }
    for (i, (name, page)) in pages.iter().enumerate() {
        println!(
            "page {i}: {name}: {} pieces the size of a symbol",
            takeoff::discover::clusters(page).len()
        );
    }
    println!("  id  count  segs  size (pt)   picked at (page: box)        by page");
    for r in &rows {
        println!(
            "{:>4} {:>6} {:>5}  {:>4.0}x{:<4.0}  {}: {:.0},{:.0},{:.0},{:.0}  {:?}{}{}",
            r.id,
            r.counts.iter().sum::<usize>() + r.variants,
            r.segments,
            r.rect[2] - r.rect[0],
            r.rect[3] - r.rect[1],
            r.drawing,
            r.rect[0],
            r.rect[1],
            r.rect[2],
            r.rect[3],
            r.counts,
            if r.variants > 0 {
                format!(" +{} variant", r.variants)
            } else {
                String::new()
            },
            if r.inside_bigger > 0 {
                format!(" ({} inside a bigger symbol)", r.inside_bigger)
            } else {
                String::new()
            },
        );
    }
    println!(
        "{} symbols offered in {:.1}s",
        rows.len(),
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

fn tags(args: &Tags) -> Res<()> {
    let pages = all_pages(&args.files)?;
    if args.lines {
        for (name, page) in &pages {
            println!("{name}: {} lines", page.texts.len());
            for t in &page.texts {
                println!(
                    "  {:7.1},{:7.1},{:7.1},{:7.1}  {}",
                    t.rect[0], t.rect[1], t.rect[2], t.rect[3], t.text
                );
            }
        }
        return Ok(());
    }
    let refs: Vec<&Page> = pages.iter().map(|p| &p.1).collect();
    let found = takeoff::text::tags(&refs, args.limit);
    for t in &found {
        println!("{:>6}  {:<24} {:?}", t.count(), t.text, t.counts);
    }
    println!("{} tags offered", found.len());
    Ok(())
}

fn load_page(file: &Path, page: usize) -> Res<Page> {
    let doc = takeoff::open(file)?;
    takeoff::extract_page(
        &doc,
        page.checked_sub(1)
            .ok_or_else(|| invalid("pages are numbered from 1"))?,
    )
}

#[derive(Serialize)]
struct PageReport {
    drawing: String,
    page: usize,
    width: f64,
    height: f64,
    kind: PageKind,
    segments: usize,
    stroked_segments: usize,
    paths: u32,
    styles: usize,
    layers: Vec<String>,
    text_ops: usize,
    images: usize,
    image_coverage: f64,
    /// Form XObjects invoked more than once: (object number, uses). Candidates for kept blocks.
    repeated_forms: Vec<(u32, usize)>,
    truncated: bool,
    style_totals: Vec<StyleRow>,
}

#[derive(Serialize)]
struct StyleRow {
    style: String,
    segments: usize,
    points: f64,
}

fn inspect(args: &Inspect) -> Res<()> {
    let mut reports = Vec::new();
    each_page(&args.files, |file, page| {
        let repeated: Vec<(u32, usize)> = page
            .form_counts()
            .into_iter()
            .filter(|(_, n)| *n > 1)
            .collect();
        reports.push(PageReport {
            drawing: drawing_name(file),
            page: page.index + 1,
            width: page.width,
            height: page.height,
            kind: page.kind(),
            segments: page.segments.len(),
            stroked_segments: page.stroked_segments(),
            paths: page.paths,
            styles: page.styles.len(),
            layers: page.layers.clone(),
            text_ops: page.text_ops,
            images: page.images.len() + page.inline_images,
            image_coverage: page.image_coverage(),
            repeated_forms: repeated,
            truncated: page.truncated,
            style_totals: style_totals(page)
                .iter()
                .map(|t| StyleRow {
                    style: page
                        .styles
                        .get(t.style)
                        .map(Style::label)
                        .unwrap_or_default(),
                    segments: t.segments,
                    points: t.length,
                })
                .collect(),
        });
        Ok(())
    })?;
    if args.json {
        return print_json(&reports);
    }
    println!(
        "{:<34} {:>4} {:>11} {:<6} {:>8} {:>7} {:>6} {:>6} {:>5} {:>6}",
        "drawing",
        "page",
        "size (in)",
        "kind",
        "segments",
        "stroked",
        "styles",
        "layers",
        "text",
        "images"
    );
    for r in &reports {
        let size = format!("{:.1}x{:.1}", r.width / 72.0, r.height / 72.0);
        let kind = format!("{:?}", r.kind).to_lowercase();
        let name: String = r.drawing.chars().take(34).collect();
        println!(
            "{name:<34} {:>4} {size:>11} {kind:<6} {:>8} {:>7} {:>6} {:>6} {:>5} {:>6}",
            r.page,
            r.segments,
            r.stroked_segments,
            r.styles,
            r.layers.len(),
            r.text_ops,
            r.images
        );
        if !r.repeated_forms.is_empty() {
            let blocks: Vec<String> = r
                .repeated_forms
                .iter()
                .take(8)
                .map(|(o, n)| format!("obj {o} ×{n}"))
                .collect();
            println!("    repeated blocks (Form XObjects): {}", blocks.join(", "));
        }
        if !r.layers.is_empty() {
            println!("    layers: {}", r.layers.join(", "));
        }
        if args.styles {
            for s in &r.style_totals {
                println!(
                    "    {:>9.1} pt {:>7} seg  {}",
                    s.points, s.segments, s.style
                );
            }
        }
    }
    let scans = reports
        .iter()
        .filter(|r| r.kind == PageKind::Raster)
        .count();
    if scans > 0 {
        println!(
            "\n{scans} page(s) are scans or images: there is no linework to count or measure on them."
        );
    }
    Ok(())
}

#[derive(Serialize)]
struct HitRow {
    drawing: String,
    page: usize,
    #[serde(flatten)]
    hit: Hit,
}

fn count(args: &Count) -> Res<()> {
    let source = args
        .from
        .clone()
        .or_else(|| args.files.first().cloned())
        .ok_or_else(|| invalid("no drawings given"))?;
    let template_page = load_page(&source, args.page)?;
    if template_page.kind() == PageKind::Raster {
        return Err(invalid(format!(
            "{} page {} is a scan: symbols can only be picked from vector drawings",
            source.display(),
            args.page
        )));
    }
    let template =
        template_from_region(&template_page, args.region, &args.name, args.strokes_only)?;
    let options = MatchOptions {
        tolerance: args.tolerance,
        min_score: args.min_score,
        rotation: match args.rotation {
            RotationArg::Any => Rotation::Any,
            RotationArg::Right => Rotation::RightAngles,
            RotationArg::None => Rotation::None,
        },
        mirror: args.mirror,
        max_clutter: args.max_clutter,
    };
    eprintln!(
        "symbol '{}': {} segments, {:.1}x{:.1} pt, {:.1} pt of linework, from {} page {}",
        template.name,
        template.segments.len(),
        template.width,
        template.height,
        template.length,
        drawing_name(&source),
        args.page
    );
    let mut rows: Vec<HitRow> = Vec::new();
    let mut per_page: Vec<(String, usize, usize, PageKind)> = Vec::new();
    each_page(&args.files, |file, page| {
        let index = PageIndex::with_filter(page, args.strokes_only);
        let hits = find(&index, &template, &options);
        if let Some(dir) = &args.svg_dir {
            let title = format!(
                "{} page {}: {} × {}",
                drawing_name(file),
                page.index + 1,
                hits.len(),
                template.name
            );
            let region =
                (same_file(file, &source) && page.index + 1 == args.page).then_some(args.region);
            write(
                &svg_path(dir, file, page.index + 1),
                &render(
                    page,
                    &Overlay {
                        hits: &hits,
                        region,
                        title: &title,
                        ..Overlay::default()
                    },
                ),
            )?;
        }
        per_page.push((drawing_name(file), page.index + 1, hits.len(), page.kind()));
        rows.extend(hits.into_iter().map(|hit| HitRow {
            drawing: drawing_name(file),
            page: page.index + 1,
            hit,
        }));
        Ok(())
    })?;
    if let Some(path) = &args.csv {
        let mut out = String::from("symbol,drawing,page,x,y,angle,mirrored,score,clutter\n");
        for r in &rows {
            let h = &r.hit;
            out.push_str(&format!(
                "{},{},{},{:.2},{:.2},{:.1},{},{:.3},{:.3}\n",
                field(&template.name),
                field(&r.drawing),
                r.page,
                h.center[0],
                h.center[1],
                h.angle,
                h.mirrored,
                h.score,
                h.clutter
            ));
        }
        write(path, &out)?;
    }
    if args.json {
        return print_json(&rows);
    }
    println!("{:<40} {:>4} {:>6}", "drawing", "page", "count");
    let mut by_drawing: BTreeMap<&str, usize> = BTreeMap::new();
    for (drawing, page, n, kind) in &per_page {
        let note = if *kind == PageKind::Raster {
            "  (scan: not counted)"
        } else {
            ""
        };
        let name: String = drawing.chars().take(40).collect();
        println!("{name:<40} {page:>4} {n:>6}{note}");
        *by_drawing.entry(drawing).or_default() += n;
    }
    if by_drawing.len() > 1 {
        println!();
        for (drawing, n) in &by_drawing {
            let name: String = drawing.chars().take(40).collect();
            println!("{name:<40} {:>4} {n:>6}", "all");
        }
    }
    println!("{:<40} {:>4} {:>6}", "total", "", rows.len());
    Ok(())
}

#[derive(Serialize)]
struct LengthRow {
    drawing: String,
    page: usize,
    style: String,
    segments: usize,
    points: f64,
    length: f64,
    unit: &'static str,
}

fn length_cmd(args: &Length) -> Res<()> {
    let unit = Unit::parse(&args.unit).ok_or_else(|| {
        invalid(format!(
            "unknown unit '{}': use in, ft, mm, cm or m",
            args.unit
        ))
    })?;
    let scale = match &args.scale {
        Some(s) => Scale::parse(s, unit)?,
        None => {
            eprintln!(
                "note: no --scale given; lengths are as measured on the sheet, in {}",
                unit.name()
            );
            Scale::sheet(unit)
        }
    };
    let source = args
        .from
        .clone()
        .or_else(|| args.files.first().cloned())
        .ok_or_else(|| invalid("no drawings given"))?;
    // The style picked on the source page; other pages are matched by the style's description.
    let mut picked_style: Option<Style> = None;
    if let Some(at) = args.pick {
        let page = load_page(&source, args.page)?;
        let index = RunIndex::new(&page);
        let seed = index.pick(at, args.pick_radius).ok_or_else(|| {
            invalid(format!(
                "no line within {} pt of {},{} on {} page {}",
                args.pick_radius,
                at[0],
                at[1],
                source.display(),
                args.page
            ))
        })?;
        picked_style = page.segments.get(seed).and_then(|s| page.style(s)).cloned();
        if let Some(s) = &picked_style {
            eprintln!("picked: {}", s.label());
        }
    }
    let mut rows: Vec<LengthRow> = Vec::new();
    each_page(&args.files, |file, page| {
        let drawing = drawing_name(file);
        let mut selected: Vec<usize> = Vec::new();
        let row = |style: String, segments: usize, points: f64| LengthRow {
            drawing: drawing.clone(),
            page: page.index + 1,
            style,
            segments,
            points,
            length: scale.real(points),
            unit: scale.unit.name(),
        };
        match (&picked_style, args.pick) {
            (Some(style), Some(at)) if args.mode == PickMode::Run => {
                if same_file(file, &source) && page.index + 1 == args.page {
                    let index = RunIndex::new(page);
                    if let Some(seed) = index.pick(at, args.pick_radius) {
                        selected = index.trace(
                            seed,
                            &TraceOptions {
                                same_style: !args.any_style,
                                tolerance: args.join_tolerance,
                            },
                        );
                        let label = if args.any_style {
                            "run (any style)".to_string()
                        } else {
                            format!("run of {}", style.label())
                        };
                        rows.push(row(
                            label,
                            selected.len(),
                            length(page, selected.iter().copied()),
                        ));
                    }
                }
            }
            (Some(style), _) => {
                if let Some(ix) = page.styles.iter().position(|s| s == style) {
                    selected = page
                        .segments
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| s.style as usize == ix)
                        .map(|(i, _)| i)
                        .collect();
                    rows.push(row(
                        style.label(),
                        selected.len(),
                        length(page, selected.iter().copied()),
                    ));
                }
            }
            _ => {
                for t in style_totals(page)
                    .iter()
                    .filter(|t| t.length >= args.min_points)
                {
                    rows.push(row(
                        page.styles
                            .get(t.style)
                            .map(Style::label)
                            .unwrap_or_default(),
                        t.segments,
                        t.length,
                    ));
                }
            }
        }
        if let Some(dir) = &args.svg_dir {
            let title = format!("{drawing} page {}", page.index + 1);
            write(
                &svg_path(dir, file, page.index + 1),
                &render(
                    page,
                    &Overlay {
                        highlight: &selected,
                        title: &title,
                        ..Overlay::default()
                    },
                ),
            )?;
        }
        Ok(())
    })?;
    if let Some(path) = &args.csv {
        let mut out = String::from("drawing,page,style,segments,sheet_points,length,unit\n");
        for r in &rows {
            out.push_str(&format!(
                "{},{},{},{},{:.2},{:.3},{}\n",
                field(&r.drawing),
                r.page,
                field(&r.style),
                r.segments,
                r.points,
                r.length,
                r.unit
            ));
        }
        write(path, &out)?;
    }
    if args.json {
        return print_json(&rows);
    }
    let unit_name = scale.unit.name();
    println!(
        "{:<30} {:>4} {:>12} {:>8}  style",
        "drawing",
        "page",
        format!("length ({unit_name})"),
        "segments"
    );
    let mut by_style: BTreeMap<&str, f64> = BTreeMap::new();
    for r in &rows {
        let name: String = r.drawing.chars().take(30).collect();
        println!(
            "{name:<30} {:>4} {:>12.2} {:>8}  {}",
            r.page, r.length, r.segments, r.style
        );
        *by_style.entry(&r.style).or_default() += r.length;
    }
    if rows.len() > 1 {
        println!("\ntotals by style, all drawings:");
        let mut totals: Vec<_> = by_style.into_iter().collect();
        totals.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (style, total) in totals {
            println!("{total:>12.2} {unit_name}  {style}");
        }
    }
    Ok(())
}

fn svg(args: &Svg) -> Res<()> {
    let page = load_page(&args.file, args.page)?;
    let title = format!("{} page {}", drawing_name(&args.file), args.page);
    write(
        &args.out,
        &render(
            &page,
            &Overlay {
                title: &title,
                ..Overlay::default()
            },
        ),
    )
}

fn report(args: &Report) -> Res<()> {
    let job = takeoff::job::Job::load(&args.job)?;
    if args.json {
        return print_json(&job.summary());
    }
    if let Some(path) = &args.accubid {
        write(path, &job.accubid_csv())?;
        // On its own it is the whole request; with --csv both files are written.
        if args.csv.is_none() {
            return Ok(());
        }
    }
    match &args.csv {
        Some(path) => write(path, &job.csv()),
        None => {
            print!("{}", job.csv());
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match &cli.command {
        Command::Inspect(a) => inspect(a),
        Command::Grids(a) => grids(a),
        Command::Symbols(a) => symbols(a),
        Command::Tags(a) => tags(a),
        Command::Count(a) => count(a),
        Command::Length(a) => length_cmd(a),
        Command::Svg(a) => svg(a),
        Command::Report(a) => report(a),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

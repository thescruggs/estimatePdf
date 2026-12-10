//! Tools that read a sheet as the PDF holds it, not as a picture of it: the linework with its
//! styles and paths, the connected shapes it makes, blocks and images, tags with where each is
//! written, the column grid, what lies at a point, and what a symbol would match. None of them
//! changes the takeoff.

use std::collections::HashMap;

use serde_json::{Value, json};
use takeoff::{
    Point, Rect,
    columns::columns,
    job::TextQuery,
    symbol::{MatchOptions, PageIndex, Rotation, find, template_from_region},
};

use crate::{
    App, MIN_SCORE, TAG_LIMIT, TOLERANCE,
    ai::{Call, Reply},
    ai_tools::{Args, Started, ToolPage, arg, inside, pt, r1, rc, tool, with_page},
    count,
};

/// The most points of linework one answer writes out.
const POINT_LIMIT: usize = 1500;
/// The most shapes, tags or hits one answer lists.
const LIST_LIMIT: usize = 250;

pub fn definitions() -> Vec<Value> {
    let sheet = json!({"type": "integer", "description": "A sheet's id, from get_takeoff"});
    let rect = |what: &str| {
        json!({"type": "array", "items": {"type": "number"}, "minItems": 4, "maxItems": 4,
            "description": format!("{what}, as [x0, y0, x1, y1] in points")})
    };
    vec![
        tool(
            "read_vectors",
            "The linework inside a box exactly as the PDF draws it: each painted path as a polyline of points, grouped by line style (colour, width, dash, layer). Curves are given as short chords. This is the drawing's real geometry: use it to see what a symbol is made of, to follow a run, or to take exact points. Keep the box small; a busy area is summarised by style instead, to be narrowed with `style` or a smaller box.",
            json!({
                "sheet": sheet,
                "rect": rect("The part of the sheet to read"),
                "style": {"type": "integer", "description": "Only this line style, by its number in the answer or in sheet_info"},
                "background": {"type": "boolean", "description": "Include linework drawn in faint grey, the architect's plan under the trade's (default true)"},
            }),
            &["sheet", "rect"],
        ),
        tool(
            "read_shapes",
            "The symbol-sized pieces of connected linework on a sheet or in a box: each one's box, how many lines it has and their length, whether it is faint background, and how many other pieces on the sheet are the same size and make-up. It shows what is drawn where without a picture; lines of runs and walls are not shapes and are not listed.",
            json!({"sheet": sheet, "rect": rect("Only shapes inside this box")}),
            &["sheet"],
        ),
        tool(
            "read_blocks",
            "What the PDF kept of the drawing's structure on a sheet: blocks (repeated objects a CAD program exported once and placed many times, each with where it is placed), pictures (a scan is one big picture), and layers. Where symbols are kept as blocks, a block's placements are an exact count.",
            json!({"sheet": sheet}),
            &["sheet"],
        ),
        tool(
            "read_tags",
            "The tags written on a sheet (capitals with a number: LP-1, EF3, P-101A, and a tag with a second line under it as 'P1 / 4') with the box of every place each is written. Only text the PDF holds as text.",
            json!({"sheet": sheet, "rect": rect("Only tags inside this box")}),
            &["sheet"],
        ),
        tool(
            "read_grid",
            "The column grid of a sheet, read from its bubbles: each grid line's label, whether it runs up or across the sheet, and where it is. Gives positions on a plan a name ('between 3 and 4').",
            json!({"sheet": sheet}),
            &["sheet"],
        ),
        tool(
            "what_is_at",
            "Everything at a point on a sheet: the nearest lines with their styles, text there, the shape it is part of, and what the takeoff has there (counted marks, a measured run, an area, a region, the zone).",
            json!({
                "sheet": sheet,
                "at": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": "The point, as [x, y]"},
                "radius": {"type": "number", "description": "How far around it to look, in points (default 8)"},
            }),
            &["sheet", "at"],
        ),
        tool(
            "try_symbol",
            "See what a symbol would match on its sheet without adding anything: the linework inside `rect` is taken as the symbol, as count_symbol would, and every copy found is listed with its box, how it is turned and how well it matched. Use it to get the box and the settings right before counting.",
            json!({
                "sheet": sheet,
                "rect": rect("A tight box around one copy of the symbol"),
                "tolerance": {"type": "number", "description": "0.1 to 3 points (default 0.6)"},
                "min_score": {"type": "number", "description": "0.5 to 1 (default 0.9)"},
                "rotation": {"type": "string", "enum": ["any", "right_angles", "none"]},
                "mirror": {"type": "boolean"},
                "max_clutter": {"type": "number", "description": "Skip copies with more than this much other linework inside, as a fraction of the symbol's"},
            }),
            &["sheet", "rect"],
        ),
    ]
}

/// Carry out one of this module's tools, or hand the call on.
pub(crate) fn call(app: &mut App, args: &Args, call: Call) -> Started {
    match call.name.as_str() {
        "read_vectors" => read_vectors(app, args, call),
        "read_shapes" => read_shapes(app, args, call),
        "read_blocks" => read_blocks(app, args, call),
        "read_tags" => read_tags(app, args, call),
        "read_grid" => read_grid(app, args, call),
        "what_is_at" => what_is_at(app, args, call),
        "try_symbol" => try_symbol(app, args, call),
        _ => crate::ai_job::call(app, args, call),
    }
}

/// Answer with text worked out from the page alone.
fn page_text(
    app: &mut App,
    call: Call,
    sheet: u64,
    work: impl FnOnce(&ToolPage) -> Result<String, String> + Send + 'static,
) -> Started {
    with_page(app, call, sheet, work, |_, text, call| {
        call.answer(Reply::text(text))
    });
    Ok(())
}

/// Whether the line `a`–`b` has any part inside the box.
fn touches(a: Point, b: Point, r: Rect) -> bool {
    if inside(a, r) || inside(b, r) {
        return true;
    }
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
                return false;
            }
        } else if p < 0.0 {
            t0 = t0.max(q / p);
        } else {
            t1 = t1.min(q / p);
        }
    }
    t0 <= t1
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1]
}

fn close(a: Point, b: Point) -> bool {
    (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01
}

/// A painted path, or a part of one, as a run of points.
struct Polyline {
    path: u32,
    points: Vec<Point>,
    curved: bool,
}

fn read_vectors(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    let rect = arg!(call, args.rect("rect"));
    let only = args.0.get("style").and_then(Value::as_u64);
    let background = args.flag("background", true);
    page_text(app, call, sheet, move |page| {
        // Segments of a path follow one another: join them while each starts where the last
        // one ended.
        let mut by_style: HashMap<u32, Vec<Polyline>> = HashMap::new();
        let mut points = 0;
        for s in &page.segments {
            if !touches(s.a, s.b, rect) || only.is_some_and(|o| o != u64::from(s.style)) {
                continue;
            }
            if !background && page.style(s).is_some_and(|st| st.faint()) {
                continue;
            }
            let lines = by_style.entry(s.style).or_default();
            match lines.last_mut() {
                Some(l) if l.path == s.path && l.points.last().is_some_and(|p| close(*p, s.a)) => {
                    l.points.push(s.b);
                    l.curved |= s.curve;
                    points += 1;
                }
                _ => {
                    lines.push(Polyline {
                        path: s.path,
                        points: vec![s.a, s.b],
                        curved: s.curve,
                    });
                    points += 2;
                }
            }
        }
        if by_style.is_empty() {
            return Ok(if page.segments.is_empty() {
                "This sheet has no linework: it is a scan or a picture. Look at it with view_sheet."
                    .to_string()
            } else {
                "No linework in that box.".to_string()
            });
        }
        let mut styles: Vec<(u32, Vec<Polyline>)> = by_style.into_iter().collect();
        styles.sort_by_key(|s| s.0);
        let length = |lines: &[Polyline]| -> f64 {
            lines
                .iter()
                .flat_map(|l| l.points.windows(2))
                .map(|w| (w[0][0] - w[1][0]).hypot(w[0][1] - w[1][1]))
                .sum()
        };
        let label = |style: u32| {
            page.styles
                .get(style as usize)
                .map_or(String::new(), |s| s.label())
        };
        let brief = points > POINT_LIMIT;
        let paths: usize = styles.iter().map(|s| s.1.len()).sum();
        let mut out = format!(
            "{} in {} {} the box {}. Lines that cross its edge are given whole.{}\n",
            count(paths, "path"),
            count(styles.len(), "line style"),
            if paths == 1 { "touches" } else { "touch" },
            rc(rect),
            if brief {
                format!(
                    " That is {points} points, too many to write out: here is each style's total. Ask again with a `style` number or a smaller box."
                )
            } else {
                String::new()
            }
        );
        for (style, lines) in &styles {
            out.push_str(&format!(
                "style {style}: {} — {}, {:.0} pt\n",
                label(*style),
                count(lines.len(), "path"),
                length(lines)
            ));
            if brief {
                continue;
            }
            for l in lines {
                let closed = l.points.len() > 2
                    && l.points
                        .first()
                        .zip(l.points.last())
                        .is_some_and(|(a, b)| close(*a, *b));
                let text: Vec<String> = l.points.iter().map(|p| pt(*p).to_string()).collect();
                out.push_str(&format!(
                    "  path {}: {}{}{}\n",
                    l.path,
                    text.join(" "),
                    if closed { " closed" } else { "" },
                    if l.curved { " curve" } else { "" }
                ));
            }
        }
        Ok(out)
    })
}

fn read_shapes(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    let within = arg!(call, args.maybe_rect("rect"));
    page_text(app, call, sheet, move |page| {
        let all = page.clusters();
        // Pieces of the same size and make-up are very likely the same symbol.
        let kind = |c: &takeoff::discover::Cluster| {
            (
                (c.diameter * 2.0).round() as i64,
                c.segments,
                (c.length).round() as i64,
            )
        };
        let mut alike: HashMap<(i64, usize, i64), usize> = HashMap::new();
        for c in all.iter() {
            *alike.entry(kind(c)).or_default() += 1;
        }
        let mut found: Vec<&takeoff::discover::Cluster> = all
            .iter()
            .filter(|c| within.is_none_or(|r| overlaps(c.rect, r)))
            .collect();
        if found.is_empty() {
            return Ok(format!(
                "No symbol-sized shapes {}. The sheet has {} in all.",
                if within.is_some() {
                    "in that box"
                } else {
                    "on this sheet"
                },
                all.len()
            ));
        }
        // As a reader would go over the sheet: down it in bands, each from the left.
        found.sort_by(|a, b| {
            let band = |c: &takeoff::discover::Cluster| (c.rect[1] / 36.0).floor() as i64;
            band(a).cmp(&band(b)).then(a.rect[0].total_cmp(&b.rect[0]))
        });
        let mut out = format!(
            "{}{}: box, size, lines, total length, and how many on the sheet are alike.\n",
            count(found.len(), "shape"),
            if within.is_some() { " in that box" } else { "" }
        );
        for c in found.iter().take(LIST_LIMIT) {
            out.push_str(&format!(
                "{} {:.0}×{:.0} pt, {} lines, {:.0} pt{}{}, {} alike\n",
                rc(c.rect),
                c.rect[2] - c.rect[0],
                c.rect[3] - c.rect[1],
                c.segments,
                c.length,
                if c.faint { ", faint background" } else { "" },
                if c.paired { ", a facing pair" } else { "" },
                alike.get(&kind(c)).copied().unwrap_or(1)
            ));
        }
        if found.len() > LIST_LIMIT {
            out.push_str(&format!(
                "… and {} more. Give a `rect` to read one part of the sheet.\n",
                found.len() - LIST_LIMIT
            ));
        }
        Ok(out)
    })
}

fn read_blocks(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    page_text(app, call, sheet, move |page| {
        let mut by_object: HashMap<u32, Vec<&takeoff::extract::FormUse>> = HashMap::new();
        for f in &page.forms {
            if let Some(o) = f.object {
                by_object.entry(o).or_default().push(f);
            }
        }
        let mut blocks: Vec<Value> = page
            .form_counts()
            .into_iter()
            .take(60)
            .filter_map(|(object, count)| {
                let uses = by_object.get(&object)?;
                let boxes: Vec<Value> = uses
                    .iter()
                    .filter_map(|f| f.rect)
                    .take(80)
                    .map(rc)
                    .collect();
                Some(json!({
                    "block": object,
                    "name": uses.first().map(|f| f.name.clone()),
                    "placed": count,
                    "nested": uses.iter().any(|f| f.depth > 1),
                    "where": boxes,
                }))
            })
            .collect();
        // A block placed once that covers the sheet is the exporter's wrapper, not a symbol.
        blocks.retain(|b| b["placed"] != json!(0));
        let images: Vec<Value> = page
            .images
            .iter()
            .take(40)
            .map(|i| json!({"box": rc(i.rect), "pixels": i.pixels}))
            .collect();
        Ok(json!({
            "made_of": format!("{:?}", page.kind()).to_lowercase(),
            "blocks": blocks,
            "block_note": if page.forms.is_empty() {
                "The PDF kept no blocks: symbols are plain linework. Find them with find_symbols or read_shapes."
            } else {
                "A block placed many times at symbol size is very likely a symbol; one placed once is usually a wrapper around the whole drawing."
            },
            "pictures": images,
            "pictures_inline": page.inline_images,
            "picture_coverage": r1(page.image_coverage() * 100.0) / 100.0,
            "layers": page.layers,
            "painted_paths": page.paths,
            "line_segments": page.segments.len(),
            "stopped_early_at_a_limit": page.truncated,
            "unreadable_content_streams": page.unreadable,
        })
        .to_string())
    })
}

fn read_tags(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    let within = arg!(call, args.maybe_rect("rect"));
    page_text(app, call, sheet, move |page| {
        if page.texts.is_empty() {
            return Ok("This sheet has no text that can be read: its lettering is drawn as linework, or it is a scan.".to_string());
        }
        let mut out = String::new();
        let (mut tags, mut places) = (0, 0);
        for tag in takeoff::text::tags(&[page], TAG_LIMIT) {
            let query = TextQuery {
                text: tag.text.clone(),
                whole_word: true,
            };
            let boxes: Vec<String> = takeoff::text::find_text(page, &query)
                .iter()
                .filter(|h| within.is_none_or(|r| inside(h.center, r)))
                .map(|h| rc(h.rect).to_string())
                .collect();
            if boxes.is_empty() {
                continue;
            }
            tags += 1;
            places += boxes.len();
            if places <= LIST_LIMIT * 4 {
                out.push_str(&format!(
                    "{} ×{}: {}\n",
                    tag.text,
                    boxes.len(),
                    boxes.join(" ")
                ));
            }
        }
        if tags == 0 {
            return Ok("No tags found there. sheet_text lists all the text.".to_string());
        }
        Ok(format!(
            "{} written {}, each with the box of every place it is written:\n{out}",
            count(tags, "tag"),
            count(places, "time")
        ))
    })
}

fn read_grid(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    page_text(app, call, sheet, move |page| {
        let mut lines = columns(page);
        if lines.is_empty() {
            return Ok("No column grid could be read: it needs grid labels as text, in circles at the ends of horizontal or vertical grid lines.".to_string());
        }
        lines.sort_by(|a, b| b.vertical.cmp(&a.vertical).then(a.at.total_cmp(&b.at)));
        let list: Vec<Value> = lines
            .iter()
            .map(|l| {
                json!({
                    "label": l.label,
                    "runs": if l.vertical { "up the sheet, at x" } else { "across the sheet, at y" },
                    "at": r1(l.at),
                    "bubble": pt(l.bubble),
                })
            })
            .collect();
        Ok(Value::from(list).to_string())
    })
}

fn what_is_at(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    let at = arg!(call, args.point("at"));
    let radius = args.number("radius").unwrap_or(8.0).clamp(0.5, 100.0);
    with_page(
        app,
        call,
        sheet,
        move |page| {
            let mut near: Vec<(f64, &takeoff::Segment)> = page
                .segments
                .iter()
                .map(|s| (distance(at, s.a, s.b), s))
                .filter(|(d, _)| *d <= radius)
                .collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            let lines: Vec<Value> = near
                .iter()
                .take(15)
                .map(|(d, s)| {
                    json!({
                        "away": r1(*d),
                        "from": pt(s.a),
                        "to": pt(s.b),
                        "style": s.style,
                        "drawn": page.style(s).map(|st| st.label()),
                        "path": s.path,
                    })
                })
                .collect();
            let grow = [
                at[0] - radius,
                at[1] - radius,
                at[0] + radius,
                at[1] + radius,
            ];
            let text: Vec<Value> = page
                .texts
                .iter()
                .filter(|t| overlaps(t.rect, grow))
                .take(15)
                .map(|t| json!({"text": t.text, "box": rc(t.rect)}))
                .collect();
            let shape = page
                .clusters()
                .iter()
                .filter(|c| inside(at, c.rect))
                .min_by(|a, b| a.diameter.total_cmp(&b.diameter))
                .map(|c| json!({"box": rc(c.rect), "lines": c.segments, "faint_background": c.faint}));
            Ok(json!({
                "lines_within_radius": near.len(),
                "nearest_lines": lines,
                "text": text,
                "shape": shape,
            }))
        },
        move |app, mut found, call| {
            let job = &app.job;
            let marks: Vec<Value> = job
                .items
                .iter()
                .filter_map(|i| {
                    let m = job.mark_at(i.id, sheet, at, radius.min(job.mark_radius(i.id)))?;
                    Some(json!({
                        "item": i.id,
                        "name": i.name,
                        "mark": m.id,
                        "at": pt(m.at),
                        "counted": job.counts(m),
                    }))
                })
                .collect();
            let name = |id: u64| job.item(id).map(|i| i.name.clone());
            found["takeoff"] = json!({
                "marks": marks,
                "run": job.run_at(sheet, at, radius).map(|(item, run)| json!({"item": item, "name": name(item), "run": run})),
                "area": job.shape_at(sheet, at, 0.0).map(|(item, shape)| json!({"item": item, "name": name(item), "shape": shape})),
                "region": job.region_at(sheet, at).map(|r| json!({"region": r.id, "rect": rc(r.rect)})),
                "zone": job.zone_at(sheet, at),
                "found_symbols_count_here": job.in_scope(sheet, at),
            });
            call.answer(Reply::text(found.to_string()));
        },
    );
    Ok(())
}

/// Distance from `p` to the line `a`–`b`.
fn distance(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 <= f64::EPSILON {
        0.0
    } else {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0)
    };
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
}

fn try_symbol(app: &mut App, args: &Args, call: Call) -> Started {
    let sheet = arg!(call, args.id("sheet"));
    let rect = arg!(call, args.rect("rect"));
    let rotation = match args.0.get("rotation").and_then(Value::as_str) {
        None | Some("any") => Rotation::Any,
        Some("right_angles") => Rotation::RightAngles,
        Some("none") => Rotation::None,
        Some(other) => {
            return Err(Box::new((
                call,
                format!("`rotation` is any, right_angles or none, not {other}."),
            )));
        }
    };
    let options = MatchOptions {
        tolerance: args
            .number("tolerance")
            .unwrap_or(TOLERANCE)
            .clamp(0.1, 3.0),
        min_score: args
            .number("min_score")
            .unwrap_or(MIN_SCORE)
            .clamp(0.5, 1.0),
        rotation,
        mirror: args.flag("mirror", false),
        max_clutter: args.number("max_clutter").map(|c| c.clamp(0.0, 3.0)),
    };
    page_text(app, call, sheet, move |page| {
        let template = template_from_region(page, rect, "", false).map_err(|e| {
            format!("{e}. The box must hold all of one copy of the symbol's linework.")
        })?;
        let hits = find(&PageIndex::with_filter(page, false), &template, &options);
        let list: Vec<Value> = hits
            .iter()
            .take(LIST_LIMIT)
            .map(|h| {
                json!({
                    "box": rc(h.rect),
                    "turned": h.angle.round(),
                    "mirrored": h.mirrored,
                    "score": (h.score * 100.0).round() / 100.0,
                    "other_linework_inside": (h.clutter * 100.0).round() / 100.0,
                })
            })
            .collect();
        Ok(json!({
            "symbol": {
                "lines": template.segments.len(),
                "size": [r1(template.width), r1(template.height)],
                "length": r1(template.length),
                "made_of": match template.faint {
                    Some(true) => "faint background linework",
                    _ => "dark linework",
                },
            },
            "copies_on_this_sheet": hits.len(),
            "copies": list,
            "note": "Nothing was added. count_symbol with the same box counts it on every sheet.",
        })
        .to_string())
    })
}

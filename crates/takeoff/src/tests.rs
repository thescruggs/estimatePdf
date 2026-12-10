use crate::{
    extract::{PageKind, Paint, extract_page},
    runs::{RunIndex, TraceOptions, length, style_totals},
    scale::{Scale, Unit},
    symbol::{MatchOptions, PageIndex, Rotation, find, template_from_region},
    synth::{SYMBOL, pdf, placed, stream},
};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn segments_are_in_display_space_with_their_style() {
    let doc = pdf(
        200.0,
        100.0,
        "",
        "",
        "1 0 0 RG 2 w [3 1] 0 d 10 20 m 110 20 l S 0 0 1 rg 50 50 20 10 re f",
        &[],
    );
    let page = extract_page(&doc, 0).unwrap();
    assert_eq!(
        (page.width, page.height, page.kind()),
        (200.0, 100.0, PageKind::Vector)
    );
    let line = page.segments[0];
    // PDF y is up from the bottom; display y is down from the top.
    assert_eq!((line.a, line.b), ([10.0, 80.0], [110.0, 80.0]));
    let style = page.style(&line).unwrap();
    assert_eq!(
        (style.paint, style.color, style.width_c, style.dash.clone()),
        (Paint::Stroke, Some([255, 0, 0]), 200, vec![300, 100])
    );
    let fill = page.style(&page.segments[1]).unwrap();
    assert_eq!(
        (fill.paint, fill.color, fill.width_c),
        (Paint::Fill, Some([0, 0, 255]), 0)
    );
    assert_eq!(page.segments.len(), 5);
    assert!(extract_page(&doc, 1).is_err());
}

#[test]
fn rotation_scaling_and_clipping_paths() {
    // A scaled transform widens the line; a clipping path (W n) paints nothing.
    let doc = pdf(
        200.0,
        100.0,
        "/Rotate 90",
        "",
        "0 0 50 50 re W n q 2 0 0 2 0 0 cm 1 w 10 10 m 90 10 l S Q",
        &[],
    );
    let page = extract_page(&doc, 0).unwrap();
    assert_eq!((page.width, page.height, page.rotation), (100.0, 200.0, 90));
    assert_eq!(page.segments.len(), 1);
    let s = page.segments[0];
    assert!(close(s.length(), 160.0));
    assert_eq!(page.style(&s).unwrap().width_c, 200);
    for p in [s.a, s.b] {
        assert!(
            p[0] >= 0.0 && p[0] <= 100.0 && p[1] >= 0.0 && p[1] <= 200.0,
            "{p:?} is on the displayed page"
        );
    }
    // Turned a quarter clockwise, the horizontal line runs down the page.
    assert!(close(s.a[0], s.b[0]));
}

#[test]
fn curves_flatten_to_fixed_chords() {
    let doc = pdf(100.0, 100.0, "", "", "10 10 m 10 40 40 70 70 70 c S", &[]);
    let page = extract_page(&doc, 0).unwrap();
    assert_eq!(page.segments.len(), crate::extract::CURVE_STEPS);
    assert!(page.segments.iter().all(|s| s.curve));
    assert_eq!(page.segments.last().unwrap().b, [70.0, 30.0]);
}

fn symbol_sheet() -> pdfcraft_cos::Document {
    let mut c = String::new();
    for (x, deg) in [
        (50.0, 0.0),
        (150.0, 90.0),
        (250.0, 180.0),
        (350.0, 37.0),
        (450.0, 0.0),
    ] {
        c.push_str(&placed(SYMBOL, x, 50.0, deg));
    }
    // Decoys: an empty box, a box with the diagonal but no tail, a larger copy, and conductors.
    c.push_str(&placed("0 0 10 10 re S", 50.0, 200.0, 0.0));
    c.push_str(&placed("0 0 10 10 re S 0 0 m 10 10 l S", 150.0, 200.0, 0.0));
    c.push_str(&format!("q 2 0 0 2 250 200 cm {SYMBOL} Q\n"));
    c.push_str("0 300 m 600 300 l S 55 0 m 55 42 l S\n");
    pdf(600.0, 400.0, "", "", &c, &[])
}

#[test]
fn counts_a_symbol_at_any_rotation() {
    let doc = symbol_sheet();
    let page = extract_page(&doc, 0).unwrap();
    // The first copy: x 50–60, y 42–60 in PDF space, so y 340–358 as displayed.
    let template = template_from_region(&page, [48.0, 338.0, 62.0, 360.0], "box", false).unwrap();
    assert_eq!(template.segments.len(), 6);
    assert!(close(template.width, 10.0) && close(template.height, 18.0));
    let index = PageIndex::new(&page);
    let count = |rotation| {
        find(
            &index,
            &template,
            &MatchOptions {
                rotation,
                ..MatchOptions::default()
            },
        )
    };
    let any = count(Rotation::Any);
    assert_eq!(any.len(), 5, "{any:#?}");
    assert!(any.iter().all(|h| h.score > 0.99 && h.center[1] > 330.0));
    assert!(any.iter().any(|h| (h.angle.abs() - 37.0).abs() < 0.5));
    assert_eq!(count(Rotation::RightAngles).len(), 4);
    assert_eq!(count(Rotation::None).len(), 2);
    // Reading order.
    assert!(any.windows(2).all(|w| w[0].center[0] < w[1].center[0]));
}

#[test]
fn a_lower_score_admits_partial_symbols_and_clutter_separates_them() {
    let doc = symbol_sheet();
    let page = extract_page(&doc, 0).unwrap();
    let index = PageIndex::new(&page);
    // The tail-less decoy has 54 of the symbol's 62 points of linework.
    let full = template_from_region(&page, [48.0, 338.0, 62.0, 360.0], "box", false).unwrap();
    let loose = find(
        &index,
        &full,
        &MatchOptions {
            min_score: 0.8,
            ..MatchOptions::default()
        },
    );
    assert_eq!(loose.len(), 6);
    // A plain box is found inside every boxed symbol; the clutter limit keeps only the bare one.
    let bare = template_from_region(&page, [48.0, 188.0, 62.0, 202.0], "bare", false).unwrap();
    assert_eq!(bare.segments.len(), 4);
    assert_eq!(find(&index, &bare, &MatchOptions::default()).len(), 7);
    let strict = find(
        &index,
        &bare,
        &MatchOptions {
            max_clutter: Some(0.1),
            ..MatchOptions::default()
        },
    );
    assert_eq!(strict.len(), 1);
    assert!(close(strict[0].center[0], 55.0));
}

#[test]
fn mirrored_copies_need_the_mirror_option() {
    let c = format!(
        "{}q -1 0 0 1 200 50 cm {SYMBOL} Q\n",
        placed(SYMBOL, 50.0, 50.0, 0.0)
    );
    let doc = pdf(300.0, 100.0, "", "", &c, &[]);
    let page = extract_page(&doc, 0).unwrap();
    let template = template_from_region(&page, [48.0, 38.0, 62.0, 60.0], "box", false).unwrap();
    let index = PageIndex::new(&page);
    let plain = find(&index, &template, &MatchOptions::default());
    assert_eq!(plain.len(), 1, "{plain:#?}");
    let both = find(
        &index,
        &template,
        &MatchOptions {
            mirror: true,
            ..MatchOptions::default()
        },
    );
    assert_eq!(both.len(), 2);
    assert_eq!(both.iter().filter(|h| h.mirrored).count(), 1);
}

#[test]
fn symbols_kept_as_form_xobjects_are_counted_and_reported() {
    let content =
        "q 1 0 0 1 50 50 cm /S1 Do Q q 0 1 -1 0 150 50 cm /S1 Do Q q 1 0 0 1 250 50 cm /S1 Do Q";
    let form = stream("/Type /XObject /Subtype /Form /BBox [0 -8 10 10]", SYMBOL);
    let doc = pdf(
        400.0,
        100.0,
        "",
        "/XObject << /S1 5 0 R >>",
        content,
        &[form],
    );
    let page = extract_page(&doc, 0).unwrap();
    assert_eq!(page.form_counts(), vec![(5, 3)]);
    let template = template_from_region(&page, [48.0, 38.0, 62.0, 60.0], "box", false).unwrap();
    assert_eq!(
        find(&PageIndex::new(&page), &template, &MatchOptions::default()).len(),
        3
    );
}

#[test]
fn a_form_that_draws_itself_is_cut_off() {
    let form = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 10 10] /Resources << /XObject << /S1 5 0 R >> >>",
        "0 0 m 10 0 l S /S1 Do",
    );
    let doc = pdf(
        100.0,
        100.0,
        "",
        "/XObject << /S1 5 0 R >>",
        "/S1 Do",
        &[form],
    );
    let page = extract_page(&doc, 0).unwrap();
    assert_eq!(page.segments.len(), 1);
}

#[test]
fn layers_come_from_optional_content() {
    let doc = pdf(
        200.0,
        100.0,
        "",
        "/Properties << /L1 5 0 R >>",
        "/OC /L1 BDC 0 10 m 100 10 l S EMC 0 20 m 100 20 l S EMC 0 30 m 50 30 l S",
        &["<< /Type /OCG /Name (E-CONDUIT) >>".to_string()],
    );
    let page = extract_page(&doc, 0).unwrap();
    let layer = |i: usize| page.style(&page.segments[i]).unwrap().layer.clone();
    assert_eq!(
        (layer(0), layer(1), layer(2)),
        (Some("E-CONDUIT".to_string()), None, None)
    );
    assert_eq!(page.layers, vec!["E-CONDUIT".to_string()]);
}

fn run_sheet() -> pdfcraft_cos::Document {
    // Red: an L-shaped run with a tee branch, drawn twice over one stretch, and a separate
    // stub. Blue: a line crossing the run without joining it.
    let content = "1 0 0 RG 1 w 10 90 m 110 90 l 110 40 l S 60 90 m 60 60 l S 10 90 m 110 90 l S 200 90 m 260 90 l S \
                   0 0 1 RG 30 100 m 30 70 l S";
    pdf(300.0, 100.0, "", "", content, &[])
}

#[test]
fn style_totals_count_double_drawn_lines_once() {
    let doc = run_sheet();
    let page = extract_page(&doc, 0).unwrap();
    let totals = style_totals(&page);
    assert_eq!(totals.len(), 2);
    assert_eq!(page.styles[totals[0].style].color, Some([255, 0, 0]));
    assert!(close(totals[0].length, 240.0), "{totals:?}");
    assert!(close(totals[1].length, 30.0));
}

#[test]
fn a_run_follows_joins_and_tees_but_not_crossings() {
    let doc = run_sheet();
    let page = extract_page(&doc, 0).unwrap();
    let index = RunIndex::new(&page);
    // (20, 90) in PDF space is (20, 10) as displayed.
    let seed = index.pick([20.0, 11.0], 3.0).unwrap();
    assert!(index.pick([150.0, 50.0], 3.0).is_none());
    for same_style in [true, false] {
        let run = index.trace(
            seed,
            &TraceOptions {
                same_style,
                ..TraceOptions::default()
            },
        );
        assert!(
            close(length(&page, run.iter().copied()), 180.0),
            "same_style {same_style}: {run:?}"
        );
    }
    assert!(close(length(&page, index.same_style(seed)), 240.0));
}

#[test]
fn scales() {
    let ft = |s: &str| Scale::parse(s, Unit::Ft).unwrap();
    // Lengths that would be misread are refused rather than guessed at.
    use crate::scale::parse_length;
    assert!(parse_length("-5ft", Unit::Ft).is_none());
    assert!(parse_length("10m 50", Unit::Ft).is_none());
    assert!(close(
        parse_length("5' 6", Unit::Ft).unwrap().0,
        5.5 * 0.3048
    ));
    assert!(close(
        parse_length("5'-6\"", Unit::Ft).unwrap().0,
        5.5 * 0.3048
    ));
    assert!(close(ft("1/8in=1ft").real(72.0), 8.0));
    assert!(close(ft("1\"=20'").real(72.0), 20.0));
    assert!(close(ft("1/4\" = 1'-0\"").real(72.0), 4.0));
    assert!(close(ft("1 1/2in=1ft").real(108.0), 1.0));
    assert!(close(ft("3/32\"=1'").real(72.0), 32.0 / 3.0));
    assert!(close(ft("1in=10m").real(36.0), 5.0));
    assert_eq!(ft("1in=10m").unit, Unit::M);
    assert!(close(
        Scale::parse("1:100", Unit::M).unwrap().real(72.0),
        2.54
    ));
    assert!(close(Scale::sheet(Unit::In).real(144.0), 2.0));
    for bad in ["", "abc", "1in=", "1:0", "0in=1ft", "1/0in=1ft"] {
        assert!(Scale::parse(bad, Unit::Ft).is_err(), "{bad}");
    }
}

#[test]
fn a_scan_is_recognised() {
    let image = stream(
        "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8",
        "abcd",
    );
    let doc = pdf(
        200.0,
        100.0,
        "",
        "/XObject << /I 5 0 R >>",
        "q 200 0 0 100 0 0 cm /I Do Q",
        &[image],
    );
    let page = extract_page(&doc, 0).unwrap();
    assert_eq!(page.kind(), PageKind::Raster);
    assert!(close(page.image_coverage(), 1.0));
    assert!(template_from_region(&page, [0.0, 0.0, 50.0, 50.0], "x", false).is_err());
}

#[test]
fn hostile_content_does_not_panic() {
    let junk = "q q q 1e308 1e308 m 1e400 nan l S 0 0 0 0 0 0 cm 1 1 m 2 2 l S Q Q Q Q Q /Nope Do /OC BDC EMC EMC EMC 1 2 3 4 5 6 7 c h re f* [ (a) ] TJ ) > ] 5 w 0 0 m";
    let doc = pdf(100.0, 100.0, "/UserUnit 0 /Rotate 45", "", junk, &[]);
    let page = extract_page(&doc, 0).unwrap();
    assert!(
        page.segments
            .iter()
            .all(|s| s.a.iter().chain(&s.b).all(|v| v.is_finite()))
    );
    let index = PageIndex::new(&page);
    let _ = RunIndex::new(&page).pick([f64::NAN, 0.0], f64::INFINITY);
    if let Ok(t) = template_from_region(
        &page,
        [f64::NEG_INFINITY, -1e9, f64::INFINITY, 1e9],
        "all",
        false,
    ) {
        let _ = find(
            &index,
            &t,
            &MatchOptions {
                tolerance: f64::NAN,
                min_score: f64::NAN,
                ..MatchOptions::default()
            },
        );
    }
    let _ = crate::svg::render(&page, &crate::svg::Overlay::default());
}

mod job {
    use crate::{
        extract::extract_page,
        job::{ItemKind, Job, MarkEdit, Outline, ScaleSource, Symbol},
        runs::{RunIndex, TraceOptions, length, lines, style_totals},
        scale::Unit,
        snap::{SnapKind, Snapper},
        symbol::{PageIndex, Rotation, find, template_from_region},
        synth::{SYMBOL, pdf, placed},
    };
    use std::path::Path;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    /// Three copies of the test symbol on a 400×300 page.
    fn three() -> crate::Page {
        let content = [
            placed(SYMBOL, 50.0, 200.0, 0.0),
            placed(SYMBOL, 150.0, 200.0, 90.0),
            placed(SYMBOL, 250.0, 100.0, 0.0),
        ]
        .concat();
        extract_page(&pdf(400.0, 300.0, "", "", &content, &[]), 0).unwrap()
    }

    fn counted(job: &mut Job, page: &crate::Page) -> (u64, u64) {
        let sheet = job.add_sheet(Path::new("/set/e101.pdf"), 0, "E-101");
        let item = job.add_count("Receptacle");
        let rect = [48.0, 80.0, 62.0, 102.0];
        let template = template_from_region(page, rect, "Receptacle", false).unwrap();
        job.set_symbol(
            item,
            Symbol {
                sheet,
                rect,
                template,
                tolerance: 0.4,
                min_score: 0.9,
                rotation: Rotation::Any,
                mirror: false,
                strokes_only: false,
                max_clutter: None,
            },
        )
        .unwrap();
        let symbol = job
            .item(item)
            .unwrap()
            .count()
            .unwrap()
            .symbol
            .clone()
            .unwrap();
        let hits = find(&PageIndex::new(page), &symbol.template, &symbol.options());
        job.merge_hits(item, sheet, &hits).unwrap();
        (item, sheet)
    }

    #[test]
    fn manual_corrections_survive_a_recount() {
        let page = three();
        let mut job = Job::new();
        let (item, sheet) = counted(&mut job, &page);
        assert_eq!(job.summary().count_total(item), 3);

        // Exclude the first hit, add a mark where the matcher found nothing.
        let first = job.item(item).unwrap().count().unwrap().marks[0].at;
        assert_eq!(
            job.toggle_mark(item, sheet, first).unwrap(),
            MarkEdit::Excluded
        );
        assert_eq!(
            job.toggle_mark(item, sheet, [330.0, 40.0]).unwrap(),
            MarkEdit::Added
        );
        let row = job.summary().counts[0].clone();
        assert_eq!(
            (row.found, row.added, row.excluded, row.total),
            (2, 1, 1, 3)
        );

        // Counting again keeps both corrections.
        let symbol = job
            .item(item)
            .unwrap()
            .count()
            .unwrap()
            .symbol
            .clone()
            .unwrap();
        let hits = find(&PageIndex::new(&page), &symbol.template, &symbol.options());
        job.merge_hits(item, sheet, &hits).unwrap();
        let row = job.summary().counts[0].clone();
        assert_eq!(
            (row.found, row.added, row.excluded, row.total),
            (2, 1, 1, 3)
        );

        // Clicking again restores the hit and removes the manual mark.
        assert_eq!(
            job.toggle_mark(item, sheet, first).unwrap(),
            MarkEdit::Restored
        );
        assert_eq!(
            job.toggle_mark(item, sheet, [331.0, 41.0]).unwrap(),
            MarkEdit::Removed
        );
        assert_eq!(job.summary().count_total(item), 3);
    }

    #[test]
    fn a_hit_under_a_manual_mark_is_counted_once() {
        let page = three();
        let mut job = Job::new();
        let sheet = job.add_sheet(Path::new("/set/e101.pdf"), 0, "E-101");
        let item = job.add_count("Receptacle");
        // The user marks a symbol by hand before any search.
        job.toggle_mark(item, sheet, [55.0, 92.0]).unwrap();
        let rect = [48.0, 80.0, 62.0, 102.0];
        let template = template_from_region(&page, rect, "r", false).unwrap();
        let hits = find(&PageIndex::new(&page), &template, &Default::default());
        job.merge_hits(item, sheet, &hits).unwrap();
        assert_eq!(job.summary().count_total(item), 3);
    }

    #[test]
    fn calibration_and_typed_scales_give_real_lengths() {
        let mut job = Job::new();
        let a = job.add_sheet(Path::new("/set/e101.pdf"), 0, "E-101");
        let b = job.add_sheet(Path::new("/set/e101.pdf"), 1, "E-102");
        let emt = job.add_length("3/4 in EMT");
        // 144 points drawn on each sheet.
        job.add_run(
            emt,
            a,
            vec![vec![[10.0, 10.0], [82.0, 10.0], [82.0, 82.0]]],
            false,
        )
        .unwrap();
        job.add_run(emt, b, vec![vec![[0.0, 0.0], [144.0, 0.0]]], false)
            .unwrap();
        // No scale yet: nothing is reported as a real length.
        assert_eq!(job.summary().length_total(emt), (0.0, 2));

        // Sheet A: a 72-point dimension line is 20 ft, so 144 points are 40 ft.
        job.calibrate(&[a], [100.0, 50.0], [172.0, 50.0], "20'")
            .unwrap();
        // Sheet B: 1/8 in = 1 ft, so 144 points (2 in) are 16 ft.
        job.set_scale(&[b], "1/8in=1ft").unwrap();
        let s = job.summary();
        assert!(close(s.lengths[0].length.unwrap(), 40.0));
        assert!(close(s.lengths[1].length.unwrap(), 16.0));
        assert!(close(s.length_total(emt).0, 56.0));
        assert!(matches!(
            job.sheet(a).unwrap().scale.as_ref().unwrap().source,
            ScaleSource::Calibrated { .. }
        ));

        // Reporting in metres changes the numbers, not the scale.
        job.unit = Unit::M;
        assert!(close(job.summary().length_total(emt).0, 56.0 * 0.3048));

        assert!(job.calibrate(&[a], [1.0, 1.0], [1.2, 1.0], "10ft").is_err());
        assert!(
            job.calibrate(&[a], [0.0, 0.0], [72.0, 0.0], "soon")
                .is_err()
        );
        assert!(job.set_scale(&[a], "big").is_err());
        assert!(job.add_run(emt, a, vec![vec![[5.0, 5.0]]], false).is_err());
    }

    #[test]
    fn a_traced_run_is_stored_as_lines_and_can_be_picked_and_removed() {
        // An L-shaped run and a separate line in the same style.
        let page = extract_page(
            &pdf(
                300.0,
                200.0,
                "",
                "",
                "10 100 m 110 100 l 110 40 l S 200 100 m 260 100 l S",
                &[],
            ),
            0,
        )
        .unwrap();
        let mut job = Job::new();
        let sheet = job.add_sheet(Path::new("p.pdf"), 0, "P-1");
        let pipe = job.add_length("2 in CW");
        let index = RunIndex::new(&page);
        let seed = index.pick([60.0, 100.5], 3.0).unwrap();
        let ids = index.trace(seed, &TraceOptions::default());
        let paths = lines(&page, ids).into_iter().map(|l| l.to_vec()).collect();
        let run = job.add_run(pipe, sheet, paths, true).unwrap();
        assert!(close(job.summary().lengths[0].points, 160.0));
        assert_eq!(job.run_at(sheet, [110.5, 130.0], 2.0), Some((pipe, run)));
        assert_eq!(job.run_at(sheet, [230.0, 100.0], 2.0), None);
        assert!(job.remove_run(pipe, run));
        assert!(job.summary().lengths.is_empty());
    }

    #[test]
    fn hand_marks_take_the_symbols_size_and_marks_can_be_moved() {
        let page = three();
        let mut job = Job::new();
        let (item, sheet) = counted(&mut job, &page);
        let found = job.item(item).unwrap().count().unwrap().marks[0].clone();
        let size = |r: crate::Rect| (r[2] - r[0], r[3] - r[1]);

        // A mark added by hand is a box of the symbol's size around the click.
        assert_eq!(
            job.toggle_mark(item, sheet, [330.0, 150.0]).unwrap(),
            MarkEdit::Added
        );
        let hand = job
            .item(item)
            .unwrap()
            .count()
            .unwrap()
            .marks
            .last()
            .unwrap()
            .clone();
        let symbol = job
            .item(item)
            .unwrap()
            .count()
            .unwrap()
            .symbol
            .clone()
            .unwrap();
        let (w, h) = size(hand.rect.unwrap());
        assert!(close(w, symbol.template.width) && close(h, symbol.template.height));
        assert_eq!(job.mark_box(item, &hand), hand.rect.unwrap());

        // Moving it takes its box along and keeps the count.
        assert_eq!(
            job.move_mark(item, hand.id, [340.0, 160.0]).unwrap(),
            hand.id
        );
        let moved = job
            .item(item)
            .unwrap()
            .count()
            .unwrap()
            .marks
            .last()
            .unwrap()
            .clone();
        assert_eq!(moved.at, [340.0, 160.0]);
        assert!(close(moved.rect.unwrap()[0], hand.rect.unwrap()[0] + 10.0));
        assert_eq!(job.summary().count_total(item), 4);

        // Moving a found hit far away: still one mark for it, and counting again changes nothing.
        let to = [found.at[0] + 60.0, found.at[1] - 40.0];
        let new = job.move_mark(item, found.id, to).unwrap();
        assert_ne!(new, found.id);
        assert_eq!(job.summary().count_total(item), 4);
        let hits = find(&PageIndex::new(&page), &symbol.template, &symbol.options());
        job.merge_hits(item, sheet, &hits).unwrap();
        assert_eq!(job.summary().count_total(item), 4);
        let at_new = job.mark_at(item, sheet, to, 2.0).unwrap();
        assert!(!at_new.auto && at_new.counted());
        assert_eq!(size(at_new.rect.unwrap()), size(found.rect.unwrap()));
        // A removed mark can't be moved.
        assert!(job.move_mark(item, found.id, [1.0, 1.0]).is_err());
    }

    #[test]
    fn repeated_symbols_are_found_without_being_pointed_at() {
        use crate::discover::{clusters, discover};
        // Three copies of the symbol (one turned), joined by a long conductor, a second kind of
        // symbol twice (a triangle), and a one-off shape.
        let triangle = "0 0 m 12 0 l 6 10 l h S";
        let at = |s: &str, x: f64, y: f64| format!("q 1 0 0 1 {x} {y} cm {s} Q\n");
        let content = [
            placed(SYMBOL, 50.0, 200.0, 0.0),
            placed(SYMBOL, 150.0, 200.0, 90.0),
            placed(SYMBOL, 250.0, 100.0, 0.0),
            "20 60 m 380 60 l S\n".to_string(),
            at(triangle, 100.0, 120.0),
            at(triangle, 300.0, 220.0),
            "330 30 m 350 30 l 350 44 l 338 50 l 330 30 l S\n".to_string(),
        ]
        .concat();
        let page = extract_page(&pdf(400.0, 300.0, "", "", &content, &[]), 0).unwrap();
        let pieces = clusters(&page);
        assert_eq!(pieces.len(), 6, "{pieces:?}");

        let options = crate::symbol::MatchOptions {
            tolerance: 0.6,
            min_score: 0.9,
            rotation: Rotation::Any,
            mirror: false,
            max_clutter: None,
        };
        let blank = extract_page(&pdf(100.0, 100.0, "", "", "", &[]), 0).unwrap();
        let found = discover(&[&blank, &page], &options, 40);
        let counts: Vec<usize> = found.iter().map(|d| d.count()).collect();
        // Three of the symbol, two triangles, and the one-off left out.
        assert_eq!(counts, vec![3, 2], "{found:?}");
        assert_eq!((found[0].page, found[0].hits[1].len()), (1, 3));
        assert!(found[0].hits[0].is_empty());
        // An empty page and no pages at all are fine.
        assert!(discover(&[&blank], &options, 40).is_empty());
        assert!(discover(&[], &options, 40).is_empty());
    }

    #[test]
    fn a_symbol_in_two_facing_halves_is_found_whole() {
        use crate::discover::{clusters, discover};
        // A winding: four humps in a row, 40 long and 6 tall. A transformer is two of them
        // facing each other across a gap; a lone winding is a coil.
        let winding = "0 0 m 0 6 l 10 6 l 10 0 l 10 6 l 20 6 l 20 0 l 20 6 l 30 6 l 30 0 l 30 6 l 40 6 l 40 0 l S";
        let at = |x: f64, y: f64, flip: bool| {
            let d = if flip { -1 } else { 1 };
            format!("q 1 0 0 {d} {x} {y} cm {winding} Q\n")
        };
        let transformer = |x: f64, y: f64| [at(x, y, false), at(x, y - 4.0, true)].concat();
        let content = [
            transformer(50.0, 200.0),
            transformer(200.0, 120.0),
            transformer(300.0, 240.0),
            at(60.0, 60.0, false),
        ]
        .concat();
        let page = extract_page(&pdf(400.0, 300.0, "", "", &content, &[]), 0).unwrap();
        let pieces = clusters(&page);
        assert_eq!(pieces.iter().filter(|c| c.paired).count(), 3, "{pieces:?}");
        assert_eq!(pieces.len(), 4);

        // With two lone coils the coil is a symbol too: 2 of its own, and the six windings
        // set aside as parts of the transformers. Added as counts, a re-count keeps it at 2.
        let more = [content.clone(), at(250.0, 40.0, false)].concat();
        let both = extract_page(&pdf(400.0, 300.0, "", "", &more, &[]), 0).unwrap();
        let options = crate::symbol::MatchOptions {
            tolerance: 0.6,
            min_score: 0.9,
            rotation: Rotation::Any,
            mirror: false,
            max_clutter: None,
        };
        let found = discover(&[&both], &options, 40);
        let counts: Vec<usize> = found.iter().map(|d| d.count()).collect();
        assert_eq!(counts, vec![3, 2], "{found:?}");
        let (big, coil) = (&found[0], &found[1]);
        assert_eq!(coil.inside[0].len(), 6);
        assert!(coil.inside[0].iter().all(|i| i.1 == big.id));
        let mut job = Job::new();
        let sheet = job.add_sheet(Path::new("t.pdf"), 0, "T-1");
        let item = job.add_count("Coil");
        let mut all = coil.hits[0].clone();
        all.extend(coil.inside[0].iter().map(|i| i.0));
        job.merge_hits(item, sheet, &all).unwrap();
        for (hit, _) in &coil.inside[0] {
            assert!(job.exclude_found(item, sheet, hit.center));
        }
        assert_eq!(job.summary().count_total(item), 2);
        let again = find(&PageIndex::new(&both), &coil.template, &options);
        assert_eq!(again.len(), 8, "the matcher alone finds the windings too");
        job.merge_hits(item, sheet, &again).unwrap();
        assert_eq!(job.summary().count_total(item), 2);
        // A variant copy is kept as a mark of its own through a re-count that misses it.
        job.add_found_mark(item, sheet, &hit(350.0, 20.0)).unwrap();
        job.merge_hits(item, sheet, &again).unwrap();
        assert_eq!(job.summary().count_total(item), 3);

        let options = crate::symbol::MatchOptions {
            tolerance: 0.6,
            min_score: 0.9,
            rotation: Rotation::Any,
            mirror: false,
            max_clutter: None,
        };
        let found = discover(&[&page], &options, 40);
        // Three whole transformers; their windings are not offered again as six coils.
        let counts: Vec<usize> = found.iter().map(|d| d.count()).collect();
        assert_eq!(counts, vec![3], "{found:?}");
        let r = found[0].rect;
        assert!(r[3] - r[1] > 15.0, "both halves: {r:?}");
    }

    #[test]
    fn areas_and_volumes() {
        let mut job = Job::new();
        let sheet = job.add_sheet(Path::new("s.pdf"), 0, "S-1");
        let other = job.add_sheet(Path::new("s.pdf"), 1, "S-2");
        let slab = job.add_area("Slab");
        let pour = job.add_volume("Footing concrete");
        // One inch on the sheet is ten feet.
        job.set_scale(&[sheet], "1in=10ft").unwrap();

        // A 2 in by 1 in rectangle is 20 ft by 10 ft.
        let rect = Outline::Rect {
            rect: [72.0, 72.0, 216.0, 144.0],
        };
        let a = job.add_shape(slab, sheet, rect.clone(), None).unwrap();
        // A circle of 1 in radius is 10 ft radius.
        let circle = Outline::Circle {
            center: [300.0, 300.0],
            radius: 72.0,
        };
        job.add_shape(slab, sheet, circle, None).unwrap();
        let s = job.summary();
        let want = 200.0 + std::f64::consts::PI * 100.0;
        assert!(close(s.areas[0].quantity.unwrap(), want), "{:?}", s.areas);
        assert_eq!(s.areas[0].shapes, 2);

        // A volume needs a readable, positive height or depth.
        assert!(job.add_shape(pour, sheet, rect.clone(), None).is_err());
        assert!(
            job.add_shape(pour, sheet, rect.clone(), Some("deep"))
                .is_err()
        );
        assert!(job.add_shape(pour, sheet, rect.clone(), Some("0")).is_err());
        let v = job
            .add_shape(pour, sheet, rect.clone(), Some("18in"))
            .unwrap();
        // 200 sq ft, 1.5 ft deep.
        assert!(close(job.summary().area_total(pour).0, 300.0));
        // A bare number is in the job's unit.
        job.add_shape(pour, other, rect.clone(), Some("2")).unwrap();
        let (total, missing) = job.summary().area_total(pour);
        assert!(close(total, 300.0) && missing == 1);
        job.set_scale(&[other], "1in=10ft").unwrap();
        assert!(close(job.summary().area_total(pour).0, 700.0));

        // Shapes with no area, and shapes on the wrong kind of item, are refused.
        let flat = Outline::Rect {
            rect: [10.0, 10.0, 10.0, 50.0],
        };
        assert!(job.add_shape(slab, sheet, flat, None).is_err());
        let emt = job.add_length("EMT");
        assert!(job.add_shape(emt, sheet, rect.clone(), None).is_err());

        // Picking takes the smallest shape under the point; names and the CSV.
        assert_eq!(job.shape_at(sheet, [100.0, 100.0], 1.0), Some((slab, a)));
        assert_eq!(job.shape_at(sheet, [500.0, 500.0], 1.0), None);
        job.name_measurement(pour, v, "F1").unwrap();
        let csv = job.csv();
        assert!(csv.contains("Slab,area,S-1,514.16,sq ft"), "{csv}");
        assert!(
            csv.contains("Footing concrete,volume,TOTAL,700.00,cu ft"),
            "{csv}"
        );
        assert!(
            csv.contains("F1,Footing concrete,S-1,300.00,cu ft,18in high or deep"),
            "{csv}"
        );

        let back: Job = serde_json::from_str(&serde_json::to_string(&job).unwrap()).unwrap();
        assert_eq!(back, job);
        assert!(job.remove_shape(slab, a));
        job.remove_sheet(sheet);
        assert!(job.item(slab).unwrap().shapes().unwrap().is_empty());
    }

    #[test]
    fn polygons_cut_outs_and_perimeters() {
        let mut job = Job::new();
        let sheet = job.add_sheet(Path::new("s.pdf"), 0, "A-1");
        job.set_scale(&[sheet], "1in=10ft").unwrap();
        let floor = job.add_area("Floor");
        // An L-shaped room: a 3 in by 2 in box with a 1 in by 1 in corner missing.
        let room = Outline::Polygon {
            points: vec![
                [72.0, 72.0],
                [288.0, 72.0],
                [288.0, 144.0],
                [216.0, 144.0],
                [216.0, 216.0],
                [72.0, 216.0],
            ],
        };
        assert!(close(room.area(), 5.0 * 5184.0));
        assert!(close(room.perimeter(), 10.0 * 72.0));
        assert!(room.contains([100.0, 200.0], 0.0));
        assert!(!room.contains([250.0, 200.0], 0.0), "the missing corner");
        let id = job.add_shape(floor, sheet, room, None).unwrap();
        let s = job.summary();
        assert!(close(s.area_total(floor).0, 500.0));
        assert!(close(s.perimeter_total(floor), 100.0));

        // A column cut out of it: 0.5 in square, 25 sq ft. The perimeter is the outline's.
        let column = Outline::Rect {
            rect: [100.0, 100.0, 136.0, 136.0],
        };
        job.add_hole(floor, id, column.clone()).unwrap();
        let s = job.summary();
        assert!(close(s.area_total(floor).0, 475.0), "{:?}", s.areas);
        assert!(close(s.perimeter_total(floor), 100.0));
        // A click in the cut-out is not a click on the floor.
        assert_eq!(job.shape_at(sheet, [118.0, 118.0], 0.5), None);
        assert_eq!(job.shape_at(sheet, [80.0, 200.0], 0.5), Some((floor, id)));

        // A cut-out outside the shape, or as big as it, is refused.
        let outside = Outline::Circle {
            center: [250.0, 200.0],
            radius: 10.0,
        };
        assert!(job.add_hole(floor, id, outside).is_err());
        let huge = Outline::Circle {
            center: [120.0, 120.0],
            radius: 400.0,
        };
        assert!(job.add_hole(floor, id, huge).is_err());
        // Fewer than three corners is no polygon.
        let line = Outline::Polygon {
            points: vec![[0.0, 0.0], [10.0, 10.0]],
        };
        assert!(job.add_shape(floor, sheet, line, None).is_err());

        let csv = job.csv();
        assert!(csv.contains("Floor,area,TOTAL,475.00,sq ft"), "{csv}");
        assert!(csv.contains("Floor,perimeter,TOTAL,100.00,ft"), "{csv}");
        let back: Job = serde_json::from_str(&serde_json::to_string(&job).unwrap()).unwrap();
        assert_eq!(back, job);
        job.clear_holes(floor, id).unwrap();
        assert!(close(job.summary().area_total(floor).0, 500.0));
    }

    #[test]
    fn zones_break_the_quantities_down_and_regions_limit_the_count() {
        use crate::job::RegionKind;
        let page = three();
        let mut job = Job::new();
        let (item, sheet) = counted(&mut job, &page);
        assert_eq!(job.summary().count_total(item), 3);
        assert!(job.summary().zones.is_empty(), "no zones, no breakdown");

        // The sheet is Level 1; its right-hand part is the plant room.
        job.set_sheet_zone(sheet, " Level 1 ").unwrap();
        let zone = RegionKind::Zone {
            name: "Plant room".into(),
        };
        let plant = job
            .add_region(sheet, [200.0, 0.0, 400.0, 300.0], zone)
            .unwrap();
        assert_eq!(job.zone_names(), vec!["Level 1", "Plant room"]);
        assert_eq!(job.zone_at(sheet, [250.0, 200.0]), "Plant room");
        assert_eq!(job.zone_at(sheet, [50.0, 100.0]), "Level 1");
        let rows: Vec<(String, f64)> = job
            .summary()
            .zones
            .iter()
            .map(|z| (z.zone.clone(), z.quantity))
            .collect();
        assert_eq!(
            rows,
            vec![
                ("Level 1".to_string(), 2.0),
                ("Plant room".to_string(), 1.0)
            ]
        );
        // A run is in the zone its middle is in; an area where its centre is.
        job.set_scale(&[sheet], "1in=10ft").unwrap();
        let emt = job.add_length("EMT");
        job.add_run(emt, sheet, vec![vec![[210.0, 50.0], [354.0, 50.0]]], false)
            .unwrap();
        let s = job.summary();
        let z = s.zones.iter().find(|z| z.item == emt).unwrap();
        assert_eq!(
            (z.zone.as_str(), z.kind),
            ("Plant room", crate::job::Kind::Length)
        );
        assert!(close(z.quantity, 20.0));
        let csv = job.csv();
        assert!(csv.contains("zone,item,type,quantity,unit,note"), "{csv}");
        assert!(csv.contains("Plant room,Receptacle,count,1,ea,"), "{csv}");
        assert!(csv.contains("Plant room,EMT,length,20.00,ft,"), "{csv}");
        assert!(
            job.add_region(sheet, [0.0, 0.0, 0.5, 50.0], RegionKind::Exclude)
                .is_err()
        );
        let unnamed = RegionKind::Zone { name: " ".into() };
        assert!(
            job.add_region(sheet, [0.0, 0.0, 50.0, 50.0], unnamed)
                .is_err()
        );

        // The legend at the left is not to be counted: the symbol found there drops out, but
        // one added there by hand still counts.
        let legend = job
            .add_region(sheet, [30.0, 60.0, 80.0, 120.0], RegionKind::Exclude)
            .unwrap();
        let row = job.summary().counts[0].clone();
        assert_eq!((row.found, row.outside, row.total), (2, 1, 2));
        assert_eq!(
            job.toggle_mark(item, sheet, [55.0, 95.0]).unwrap(),
            MarkEdit::Added
        );
        assert_eq!(job.summary().count_total(item), 3);
        job.toggle_mark(item, sheet, [55.0, 95.0]).unwrap();
        // Taking the region away brings the found one back.
        assert!(job.remove_region(legend));
        assert_eq!(job.summary().count_total(item), 3);

        // Count only in the plant room.
        job.add_region(sheet, [200.0, 0.0, 400.0, 300.0], RegionKind::Only)
            .unwrap();
        let row = job.summary().counts[0].clone();
        assert_eq!((row.found, row.outside, row.total), (1, 2, 1));

        let back: Job = serde_json::from_str(&serde_json::to_string(&job).unwrap()).unwrap();
        assert_eq!(back, job);
        assert!(job.remove_region(plant));
        job.remove_sheet(sheet);
        assert!(job.regions.is_empty());
    }

    #[test]
    fn a_measured_length_becomes_a_length_to_order() {
        let page = three();
        let mut job = Job::new();
        let (boxes, sheet) = counted(&mut job, &page);
        job.set_scale(&[sheet], "1in=10ft").unwrap();
        let wire = job.add_length("#12 THHN");
        job.add_run(wire, sheet, vec![vec![[0.0, 0.0], [72.0, 0.0]]], false)
            .unwrap();
        job.add_run(wire, sheet, vec![vec![[0.0, 9.0], [144.0, 9.0]]], false)
            .unwrap();
        // Nothing set: to order is what was measured, and the CSV says nothing more.
        let s = job.summary();
        assert!(close(s.length_total(wire).0, 30.0));
        assert!(close(s.order_total(wire), 30.0));
        assert!(!job.csv().contains("length to order"));

        // An 8 ft drop at both ends of each run and one per box (3), three conductors, 10%
        // waste: (30 + 8 x (2 x 2 + 3)) x 3 x 1.1.
        let drop = job.parse_depth("8ft").unwrap();
        match &mut job.item_mut(wire).unwrap().kind {
            ItemKind::Length(l) => {
                l.drop = Some(drop);
                l.drops_per_run = 2;
                l.drop_for = Some(boxes);
                l.multiplier = 3.0;
                l.waste = 10.0;
            }
            _ => unreachable!(),
        }
        let s = job.summary();
        assert!(close(s.length_total(wire).0, 30.0), "measured is unchanged");
        assert!(close(s.order_total(wire), (30.0 + 8.0 * 7.0) * 3.0 * 1.1));
        let csv = job.csv();
        assert!(csv.contains("#12 THHN,length,TOTAL,30.00,ft"), "{csv}");
        assert!(
            csv.contains("#12 THHN,length to order,TOTAL,283.80,ft,,,,\"measured 30.00 ft, 2 x 8ft per run, 8ft per Receptacle, x 3, + 10% waste\""),
            "{csv}"
        );
        // Boxes counted on a sheet with none of the wire's runs add their drops too.
        let other = job.add_sheet(Path::new("/set/e102.pdf"), 0, "E-102");
        job.toggle_mark(boxes, other, [10.0, 10.0]).unwrap();
        let s = job.summary();
        assert!(
            close(s.order_total(wire), (30.0 + 8.0 * 8.0) * 3.0 * 1.1),
            "{:?}",
            s.lengths
        );
        assert!(close(s.length_total(wire).0, 30.0) && s.length_total(wire).1 == 0);
        job.remove_sheet(other);
        // A drop that can't be read as a length adds nothing and is not an extra.
        let unread = crate::job::LengthItem {
            drop: Some(crate::job::Depth {
                text: "8f".into(),
                meters: 0.0,
            }),
            drops_per_run: 2,
            ..Default::default()
        };
        assert!(!unread.has_extras());
        // A removed symbol no longer adds its drop.
        let first = job.item(boxes).unwrap().count().unwrap().marks[0].at;
        job.toggle_mark(boxes, sheet, first).unwrap();
        assert!(close(
            job.summary().order_total(wire),
            (30.0 + 8.0 * 6.0) * 3.0 * 1.1
        ));
        let back: Job = serde_json::from_str(&serde_json::to_string(&job).unwrap()).unwrap();
        assert_eq!(back, job);
        // A job saved before these existed still loads, with nothing added.
        let old: crate::job::LengthItem = serde_json::from_str("{\"runs\":[]}").unwrap();
        assert!(!old.has_extras() && old.multiplier == 1.0);
    }

    const FONT: &str = "/Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >>";

    fn lettered(extra: &str) -> crate::Page {
        let content = format!(
            "BT /F1 8 Tf 1 0 0 1 50 250 Tm (LP-1) Tj ET\n\
             BT /F1 8 Tf 1 0 0 1 150 250 Tm (LP-1 AND LP-12) Tj ET\n\
             BT /F1 8 Tf 1 0 0 1 50 150 Tm (lp-1) Tj ET\n\
             BT /F1 6 Tf 1 0 0 1 60 100 Tm (M-2) Tj ET\n\
             BT /F1 6 Tf 1 0 0 1 250 30 Tm (SCALE: 1/8\" = 1'-0\") Tj ET\n\
             BT /F1 18 Tf 1 0 0 1 330 12 Tm (E-101) Tj ET\n\
             10 10 m 390 10 l S\n{extra}"
        );
        extract_page(&pdf(400.0, 300.0, "", FONT, &content, &[]), 0).unwrap()
    }

    #[test]
    fn text_is_counted_and_the_title_block_is_read() {
        use crate::{
            job::TextQuery,
            text::{find_text, scale_notes, sheet_number},
        };
        let page = lettered("");
        assert_eq!(page.texts.len(), 6, "{:?}", page.texts);
        // In display space: the first tag is written 250 up a 300-high page.
        let first = &page.texts[0];
        assert_eq!(first.text, "LP-1");
        assert!(first.rect[0] >= 49.0 && first.rect[3] <= 52.0 && first.rect[1] >= 40.0);

        // Whole tags only: LP-12 is not LP-1; case doesn't matter.
        let query = |text: &str, whole_word| TextQuery {
            text: text.into(),
            whole_word,
        };
        let hits = find_text(&page, &query("LP-1", true));
        assert_eq!(hits.len(), 3, "{hits:?}");
        assert_eq!(find_text(&page, &query("LP-1", false)).len(), 4);
        assert_eq!(find_text(&page, &query("nothing", true)).len(), 0);
        // A hit inside a longer line is the part of the line it takes up.
        let part = hits[1].rect;
        let line = page.texts[1].rect;
        assert!((part[0] - line[0]).abs() < 1.5 && part[2] < line[0] + (line[2] - line[0]) / 2.0);

        // As a count item.
        let mut job = Job::new();
        let sheet = job.add_sheet(Path::new("e.pdf"), 0, "p1");
        let item = job.add_count("LP-1");
        assert!(job.set_text(item, query("  ", true)).is_err());
        job.set_text(item, query(" LP-1 ", true)).unwrap();
        let q = job
            .item(item)
            .unwrap()
            .count()
            .unwrap()
            .text
            .clone()
            .unwrap();
        job.merge_hits(item, sheet, &find_text(&page, &q)).unwrap();
        assert_eq!(job.summary().count_total(item), 3);
        let back: Job = serde_json::from_str(&serde_json::to_string(&job).unwrap()).unwrap();
        assert_eq!(back, job);

        // The big number at the bottom right is the sheet; the tag in the drawing is not.
        assert_eq!(sheet_number(&page).as_deref(), Some("E-101"));
        assert_eq!(scale_notes(&page, Unit::Ft), vec!["1/8\" = 1'-0\""]);
        job.set_scale(&[sheet], &scale_notes(&page, Unit::Ft)[0])
            .unwrap();
        assert!(close(job.real(sheet, 9.0).unwrap(), 1.0));
        // A sheet without text has neither.
        let bare = three();
        assert_eq!(sheet_number(&bare), None);
        assert!(scale_notes(&bare, Unit::Ft).is_empty());
    }

    #[test]
    fn a_text_hit_sits_on_its_letters() {
        use crate::{job::TextQuery, text::find_text};
        let page = lettered("");
        let query = |text: &str| TextQuery {
            text: text.into(),
            whole_word: true,
        };
        // 8-point capitals on a baseline 250 up a 300-high page: the box is the ink of the
        // letters as drawn, from the baseline (50 down) to the top of the capitals (5.74
        // above it), and from the stem of the L to the end of the 1.
        let own = find_text(&page, &query("LP-1"))[0].rect;
        assert!((own[3] - 50.0).abs() < 0.1, "{own:?}");
        assert!((own[1] - 44.26).abs() < 0.1, "{own:?}");
        assert!((50.0..=51.0).contains(&own[0]), "{own:?}");
        assert!((64.5..=66.5).contains(&own[2]), "{own:?}");
        // Inside a longer line the box is the ink of that word alone: `AND` of
        // `LP-1 AND LP-12` starts 19.1 along and is 16.9 wide.
        let and = find_text(&page, &query("AND"))[0].rect;
        assert!((and[0] - 169.1).abs() < 0.5, "{and:?}");
        assert!((and[2] - 186.0).abs() < 0.5, "{and:?}");
        assert!((and[1] - 44.26).abs() < 0.1 && (and[3] - 50.0).abs() < 0.1);

        // A font that says its letters are far wider than they are drawn gives a line box
        // that is far too long. The highlight is still the ink.
        let mut long = page.clone();
        long.texts[0].rect[2] += 80.0;
        long.texts[0].rect[1] -= 6.0;
        assert_eq!(find_text(&long, &query("LP-1"))[0].rect, own);
        // Where the ink could not be read, the box is worked out from the line's: closed in
        // on the capitals, and centred on them.
        let mut blind = page.clone();
        blind.texts[0].ink.clear();
        let guess = find_text(&blind, &query("LP-1"))[0].rect;
        assert!(
            ((guess[1] + guess[3]) / 2.0 - 47.1).abs() < 0.5,
            "{guess:?}"
        );
        assert!(guess[3] - guess[1] < 8.0, "{guess:?}");
    }

    #[test]
    fn tags_are_found_without_being_named() {
        use crate::text::{tag_like, tags};
        for yes in ["LP-1", "EF3", "81O", "P-101A", "RTU-12", "MH-1.2", "A1"] {
            assert!(tag_like(yes), "{yes}");
        }
        for no in [
            "LP",
            "101",
            "120V",
            "20A",
            "3P",
            "2X4",
            "1/2",
            "10kW",
            "Lp-1",
            "-A1",
            "A",
            "3/4C",
            "AVERYLONGTAG-12345",
        ] {
            assert!(!tag_like(no), "{no}");
        }
        // A note is not searched for tags; what it mentions is still counted with the tag.
        let page = lettered(
            "BT /F1 6 Tf 1 0 0 1 50 200 Tm (FEED M-2 AND X-9 FROM THE PANEL) Tj ET\n\
             BT /F1 6 Tf 1 0 0 1 50 190 Tm (120V) Tj ET\n\
             BT /F1 6 Tf 1 0 0 1 90 190 Tm ((LP-2),) Tj ET\n\
             BT /F1 6 Tf 1 0 0 1 150 190 Tm (LP-10) Tj ET\n",
        );
        let found = tags(&[&page, &page], 50);
        let list: Vec<(&str, usize, usize)> = found
            .iter()
            .map(|t| (t.text.as_str(), t.count(), t.pages()))
            .collect();
        // The sheet number E-101 is not a tag, nor is the rating; LP-2 sorts before LP-10.
        assert_eq!(
            list,
            vec![
                ("LP-1", 6, 2),
                ("LP-2", 2, 2),
                ("LP-10", 2, 2),
                ("LP-12", 2, 2),
                ("M-2", 4, 2),
            ]
        );
        // Only the most frequent are kept when there are too many.
        let few = tags(&[&page], 1);
        let names: Vec<&str> = few.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(names, vec!["LP-1"]);
    }

    #[test]
    fn a_tag_on_two_lines_is_found_with_its_second_line() {
        use crate::{
            job::TextQuery,
            text::{find_text, stacks, tags},
        };
        // 8-point lettering, a second line 11.3 under the first, as a fixture's type is
        // written over its circuit.
        let two = |x: f64, y: f64, over: &str, under: &str| {
            format!(
                "BT /F1 8 Tf 1 0 0 1 {x} {y} Tm ({over}) Tj ET\n\
                 BT /F1 8 Tf 1 0 0 1 {} {} Tm ({under}) Tj ET\n",
                x + 2.0,
                y - 11.3
            )
        };
        let content = [
            two(50.0, 250.0, "P1", "4"),
            two(150.0, 250.0, "P1", "4"),
            two(250.0, 250.0, "P1", "2"),
            // One tag drawn close under another: two tags, not a column of four.
            two(50.0, 180.0, "W2", "7"),
            two(50.0, 155.2, "X1", "6"),
            // A column of a table, evenly spaced: no tag of two lines in it.
            two(300.0, 180.0, "K1", "5"),
            "BT /F1 8 Tf 1 0 0 1 302 157.4 Tm (6) Tj ET\n".to_string(),
            // Beside a tag is not under it.
            "BT /F1 8 Tf 1 0 0 1 150 180 Tm (R3) Tj ET\n".to_string(),
            "BT /F1 8 Tf 1 0 0 1 165 178 Tm (9) Tj ET\n".to_string(),
        ]
        .concat();
        let page = extract_page(&pdf(400.0, 300.0, "", FONT, &content, &[]), 0).unwrap();
        let pairs: Vec<(&str, &str)> = stacks(&page.texts)
            .into_iter()
            .map(|(i, j)| (page.texts[i].text.as_str(), page.texts[j].text.as_str()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("P1", "4"),
                ("P1", "4"),
                ("P1", "2"),
                ("W2", "7"),
                ("X1", "6")
            ]
        );

        let found = tags(&[&page], 50);
        let list: Vec<(&str, usize)> = found.iter().map(|t| (t.text.as_str(), t.count())).collect();
        assert_eq!(
            list,
            vec![
                ("K1", 1),
                ("P1", 3),
                ("P1 / 2", 1),
                ("P1 / 4", 2),
                ("R3", 1),
                ("W2", 1),
                ("W2 / 7", 1),
                ("X1", 1),
                ("X1 / 6", 1),
            ]
        );

        // Counted as text, with a slash between the lines; the box is around both lines.
        let query = |text: &str| TextQuery {
            text: text.into(),
            whole_word: true,
        };
        let hits = find_text(&page, &query("p1 / 4"));
        assert_eq!(hits.len(), 2, "{hits:?}");
        let one = find_text(&page, &query("P1"))[0].rect;
        let both = hits[0].rect;
        assert!(
            both[3] - both[1] > 2.5 * (one[3] - one[1]),
            "{both:?} {one:?}"
        );
        assert!((both[1] - one[1]).abs() < 0.1 && both[2] > one[2] - 0.1);
        assert_eq!(find_text(&page, &query("P1 / 7")).len(), 0);
        assert_eq!(find_text(&page, &query("K1 / 5")).len(), 0);
        assert_eq!(find_text(&page, &query("R3 / 9")).len(), 0);
        // Text that has a slash in it on one line is still found as it is written.
        let plain = lettered("BT /F1 8 Tf 1 0 0 1 50 200 Tm (A1 / B) Tj ET\n");
        assert_eq!(find_text(&plain, &query("A1 / B")).len(), 1);
    }

    #[test]
    fn a_symbol_is_told_from_the_faint_background_behind_it() {
        use crate::{
            discover::discover,
            symbol::{Tone, template_of_tone},
        };
        // Three copies of a symbol drawn black. Behind the first two, bits of a grey
        // background that differ from copy to copy; and the same shape once in grey, as
        // the background might draw it.
        let grey = |s: &str| format!("0.5 G {s} 0 G\n");
        let content = [
            placed(SYMBOL, 50.0, 200.0, 0.0),
            grey("51 195 m 59 197 l S 52 205 m 58 207 l S"),
            placed(SYMBOL, 150.0, 200.0, 0.0),
            grey("152 194 m 158 199 l S"),
            placed(SYMBOL, 250.0, 100.0, 90.0),
            grey(&placed(SYMBOL, 350.0, 200.0, 0.0)),
        ]
        .concat();
        let page = extract_page(&pdf(400.0, 300.0, "", "", &content, &[]), 0).unwrap();
        let options = crate::symbol::MatchOptions {
            tolerance: 0.6,
            ..Default::default()
        };
        // Picked with a box around the first copy: the grey inside the box is not part of
        // the symbol, and the grey look-alike is not a copy of it.
        let rect = [48.0, 88.0, 62.0, 110.0];
        let template = template_from_region(&page, rect, "s", false).unwrap();
        assert_eq!((template.segments.len(), template.faint), (6, Some(false)));
        let index = PageIndex::new(&page);
        assert_eq!(find(&index, &template, &options).len(), 3);
        // The grey one can be picked too, and is then the only one of its kind.
        let pale = template_from_region(&page, [348.0, 88.0, 362.0, 110.0], "g", false).unwrap();
        assert_eq!((pale.segments.len(), pale.faint), (6, Some(true)));
        assert_eq!(find(&index, &pale, &options).len(), 1);
        // Asked for the faint linework in the first box, that is the two grey bits.
        let bits = template_of_tone(&page, rect, "b", false, Tone::Faint).unwrap();
        assert_eq!(bits.segments.len(), 2);
        // A template saved before this was recorded is looked for in everything.
        let old = crate::symbol::Template {
            faint: None,
            ..template.clone()
        };
        assert_eq!(find(&index, &old, &options).len(), 4);
        let json = serde_json::to_string(&old).unwrap();
        assert!(!json.contains("faint"));
        assert_eq!(
            serde_json::from_str::<crate::symbol::Template>(&json).unwrap(),
            old
        );
        // On a sheet with nothing dark, the grey is all there is, and is looked through.
        let only = extract_page(
            &pdf(
                400.0,
                300.0,
                "",
                "",
                &grey(&placed(SYMBOL, 350.0, 200.0, 0.0)),
                &[],
            ),
            0,
        )
        .unwrap();
        assert_eq!(find(&PageIndex::new(&only), &template, &options).len(), 1);

        // Found without being pointed at: the three black copies, as one symbol.
        let found = discover(&[&page], &options, 40);
        let counts: Vec<(usize, bool)> = found.iter().map(|d| (d.count(), d.faint)).collect();
        assert_eq!(counts, vec![(3, false)], "{found:?}");
    }

    #[test]
    fn a_round_symbol_is_one_copy_however_it_is_turned() {
        // Two rings, each four curves: 64 short chords of two lengths, the way a recessed
        // light is drawn. Three copies, one of them turned, among a lot of other short lines.
        let ring = |r: f64| {
            let k = r * 0.5523;
            format!(
                "{r} 0 m {r} {k} {k} {r} 0 {r} c -{k} {r} -{r} {k} -{r} 0 c \
                 -{r} -{k} -{k} -{r} 0 -{r} c {k} -{r} {r} -{k} {r} 0 c S "
            )
        };
        let light = [ring(6.0), ring(3.0)].concat();
        let mut content = [
            placed(&light, 60.0, 200.0, 0.0),
            placed(&light, 160.0, 200.0, 37.0),
            placed(&light, 260.0, 100.0, 90.0),
        ]
        .concat();
        for i in 0..400 {
            let (x, y) = (
                20.0 + f64::from(i % 40) * 9.0,
                20.0 + f64::from(i / 40) * 4.0,
            );
            content.push_str(&format!("{x} {y} m {} {} l S\n", x + 4.0, y + 2.0));
        }
        let page = extract_page(&pdf(400.0, 300.0, "", "", &content, &[]), 0).unwrap();
        let template = template_from_region(&page, [53.0, 93.0, 67.0, 107.0], "l", false).unwrap();
        assert_eq!(template.segments.len(), 64);
        let options = crate::symbol::MatchOptions {
            tolerance: 0.6,
            ..Default::default()
        };
        let hits = find(&PageIndex::new(&page), &template, &options);
        assert_eq!(hits.len(), 3, "{hits:?}");
        for h in &hits {
            // Reported upright, with a box the size of the symbol, whichever way a copy
            // happens to have been reached.
            assert!(h.angle.abs() < 1e-6, "{h:?}");
            assert!((h.rect[2] - h.rect[0] - 12.0).abs() < 0.5, "{h:?}");
            assert!(h.score > 0.99);
        }
    }

    #[test]
    fn a_revision_is_compared_with_the_drawing_it_replaces() {
        use crate::revise::{affected, diff};
        let old = three();
        // The revision: the third symbol is gone, a new line is drawn, and the first two
        // symbols are as they were (one of them drawn in a different order).
        let content = [
            placed(
                "5 0 m 5 -8 l S 0 0 10 10 re S 0 0 m 10 10 l S",
                50.0,
                200.0,
                0.0,
            ),
            placed(SYMBOL, 150.0, 200.0, 90.0),
            "300 250 m 380 250 l S\n".to_string(),
        ]
        .concat();
        let new = extract_page(&pdf(400.0, 300.0, "", "", &content, &[]), 0).unwrap();
        assert!(diff(&old, &old, 0.5).is_empty());
        let d = diff(&old, &new, 0.5);
        assert_eq!((d.added.len(), d.removed.len()), (1, 6), "{d:?}");
        assert_eq!(d.boxes.len(), 2, "{:?}", d.boxes);
        assert!(
            d.touches([255.0, 195.0, 260.0, 200.0]),
            "where the symbol was"
        );
        assert!(
            !d.touches([40.0, 80.0, 70.0, 110.0]),
            "the first symbol is unchanged"
        );

        // The takeoff moves to the revision: the count keeps its marks, and the one that sat
        // on the removed symbol is the one to check.
        let mut job = Job::new();
        let (item, sheet) = counted(&mut job, &old);
        assert_eq!(affected(&job, sheet, &d), 1);
        job.revise_sheet(sheet, Path::new("/set/e101-rev1.pdf"), 0)
            .unwrap();
        let s = job.sheet(sheet).unwrap();
        assert_eq!(s.file, Path::new("/set/e101-rev1.pdf"));
        assert_eq!(
            s.previous.as_ref().unwrap().file,
            Path::new("/set/e101.pdf")
        );
        assert_eq!(
            job.summary().count_total(item),
            3,
            "until it is counted again"
        );
        // Counting again on the revision finds the two that are left.
        let symbol = job
            .item(item)
            .unwrap()
            .count()
            .unwrap()
            .symbol
            .clone()
            .unwrap();
        let hits = find(&PageIndex::new(&new), &symbol.template, &symbol.options());
        job.merge_hits(item, sheet, &hits).unwrap();
        assert_eq!(job.summary().count_total(item), 2);
        assert!(
            job.revise_sheet(sheet, Path::new("/set/e101-rev1.pdf"), 0)
                .is_err()
        );

        // A gap cut out of a line is a change, though both of the line's ends are still there.
        let line =
            |content: &str| extract_page(&pdf(400.0, 300.0, "", "", content, &[]), 0).unwrap();
        let whole = line("100 100 m 300 100 l S");
        let cut = line("100 100 m 220 100 l S 260 100 m 300 100 l S");
        let d = diff(&whole, &cut, 0.5);
        assert_eq!((d.added.len(), d.removed.len(), d.boxes.len()), (0, 1, 1));
        assert!(diff(&cut, &whole, 0.5).added.len() == 1);

        // Text that changed is a change too.
        let d = diff(
            &lettered(""),
            &lettered("BT /F1 8 Tf 1 0 0 1 200 200 Tm (NEW) Tj ET"),
            0.5,
        );
        assert_eq!(
            (d.added_text.len(), d.removed_text.len(), d.boxes.len()),
            (1, 0, 1)
        );
    }

    #[test]
    fn the_takeoff_is_drawn_onto_a_copy_of_the_drawing() {
        let content = [
            placed(SYMBOL, 50.0, 200.0, 0.0),
            placed(SYMBOL, 150.0, 200.0, 90.0),
            placed(SYMBOL, 250.0, 100.0, 0.0),
        ]
        .concat();
        let doc = pdf(400.0, 300.0, "/Rotate 90", "", &content, &[]);
        let dir = std::env::temp_dir().join(format!("takeoff-markup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("e101.pdf");
        std::fs::write(&file, doc.bytes().as_slice()).unwrap();
        let page = extract_page(&doc, 0).unwrap();

        let mut job = Job::new();
        let sheet = job.add_sheet(&file, 0, "E-101");
        job.set_scale(&[sheet], "1in=10ft").unwrap();
        let item = job.add_count("Receptacle");
        // Hand marks at the three symbols as the rotated page shows them.
        let before = page.segments.len();
        for at in [[100.0, 55.0], [100.0, 150.0], [200.0, 255.0]] {
            job.toggle_mark(item, sheet, at).unwrap();
        }
        let emt = job.add_length("EMT");
        job.add_run(emt, sheet, vec![vec![[20.0, 20.0], [20.0, 164.0]]], false)
            .unwrap();
        let slab = job.add_area("Slab");
        let pad = Outline::Rect {
            rect: [150.0, 300.0, 250.0, 380.0],
        };
        let id = job.add_shape(slab, sheet, pad, None).unwrap();
        let hole = Outline::Circle {
            center: [200.0, 340.0],
            radius: 10.0,
        };
        job.add_hole(slab, id, hole).unwrap();

        let written = crate::markup::export(&job, &dir).unwrap();
        assert_eq!(written, vec![dir.join("e101-takeoff.pdf")]);
        // The original is untouched; the copy has the marks where the viewer shows them.
        assert_eq!(std::fs::read(&file).unwrap(), doc.bytes().as_slice());
        let marked = extract_page(&crate::open(&written[0]).unwrap(), 0).unwrap();
        assert_eq!((marked.width, marked.height), (page.width, page.height));
        assert!(
            marked.segments.len() > before + 12,
            "{}",
            marked.segments.len()
        );
        let run = marked
            .segments
            .iter()
            .any(|s| (s.a[0] - 20.0).abs() < 0.01 && (s.length() - 144.0).abs() < 0.01);
        assert!(run, "the run is drawn where it was measured");
        let texts: Vec<&str> = marked.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(texts.contains(&"Takeoff: E-101"), "{texts:?}");
        assert!(texts.contains(&"Receptacle: 3 ea"), "{texts:?}");
        // A name outside ASCII survives, and a source drawing is never written over.
        job.rename_item(emt, "Câble 3×2,5").unwrap();
        let again = crate::markup::marked(&job, &file).unwrap();
        let doc = pdfcraft_cos::Document::open(std::sync::Arc::new(again)).unwrap();
        let named = extract_page(&doc, 0).unwrap();
        assert!(
            named
                .texts
                .iter()
                .any(|t| t.text == "Câble 3×2,5: 20.00 ft"),
            "{:?}",
            named.texts
        );
        job.rename_item(emt, "EMT").unwrap();
        // A part left out of the count is clouded and labelled on the copy.
        assert!(!texts.contains(&"not counted"), "{texts:?}");
        let left_out = job
            .add_region(
                sheet,
                [260.0, 20.0, 290.0, 60.0],
                crate::job::RegionKind::Exclude,
            )
            .unwrap();
        let clouded = crate::markup::marked(&job, &file).unwrap();
        let doc = pdfcraft_cos::Document::open(std::sync::Arc::new(clouded)).unwrap();
        let clouded = extract_page(&doc, 0).unwrap();
        assert!(
            clouded.texts.iter().any(|t| t.text == "not counted"),
            "{:?}",
            clouded.texts
        );
        assert!(clouded.segments.len() > named.segments.len());
        assert!(job.remove_region(left_out));
        let clash = job.add_sheet(&dir.join("e101-takeoff.pdf"), 0, "copy");
        assert!(crate::markup::export(&job, &dir).is_err());
        job.remove_sheet(clash);
        assert!(texts.contains(&"EMT: 20.00 ft"), "{texts:?}");
        assert!(texts.iter().any(|t| t.starts_with("Slab: ")), "{texts:?}");
        // The legend reads the right way up at the top left of the sheet as shown.
        let title = marked
            .texts
            .iter()
            .find(|t| t.text == "Takeoff: E-101")
            .unwrap();
        assert!(
            title.rect[0] < 30.0 && title.rect[1] < 30.0,
            "{:?}",
            title.rect
        );
        assert!(title.rect[2] - title.rect[0] > title.rect[3] - title.rect[1]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn hit(x: f64, y: f64) -> crate::symbol::Hit {
        crate::symbol::Hit {
            center: [x, y],
            rect: [x - 4.0, y - 4.0, x + 4.0, y + 4.0],
            angle: 0.0,
            mirrored: false,
            score: 1.0,
            clutter: 0.0,
        }
    }

    #[test]
    fn a_correction_applies_to_the_nearest_mark_only() {
        let mut job = Job::new();
        let sheet = job.add_sheet(Path::new("e.pdf"), 0, "E-1");
        let item = job.add_count("Tag");
        // Two hits 5 points apart: closer than the reach of a click.
        let hits = [hit(100.0, 100.0), hit(105.0, 100.0), hit(300.0, 100.0)];
        job.merge_hits(item, sheet, &hits).unwrap();
        assert_eq!(
            job.toggle_mark(item, sheet, [99.0, 100.0]).unwrap(),
            MarkEdit::Excluded
        );
        assert_eq!(job.summary().count_total(item), 2);
        // Counting again leaves the neighbour counted.
        job.merge_hits(item, sheet, &hits).unwrap();
        assert_eq!(job.summary().count_total(item), 2);

        // A found hit that was nudged: its unseen original must not catch the next click.
        let far = job
            .item(item)
            .unwrap()
            .count()
            .unwrap()
            .marks
            .iter()
            .find(|m| m.at == [300.0, 100.0])
            .unwrap()
            .id;
        job.move_mark(item, far, [303.0, 100.0]).unwrap();
        assert_eq!(job.summary().count_total(item), 2);
        assert_eq!(
            job.toggle_mark(item, sheet, [301.0, 100.0]).unwrap(),
            MarkEdit::Removed
        );
        assert_eq!(job.summary().count_total(item), 1);
        // Hits for a sheet that is gone are refused, not kept as marks nobody can see.
        job.remove_sheet(sheet);
        assert!(job.merge_hits(item, sheet, &hits).is_err());
    }

    #[test]
    fn shapes_that_would_give_a_wrong_area_are_refused() {
        let mut job = Job::new();
        let sheet = job.add_sheet(Path::new("s.pdf"), 0, "A-1");
        let floor = job.add_area("Floor");
        // A bow-tie: its sides cross, and the shoelace area would be nothing.
        let bow = Outline::Polygon {
            points: vec![[0.0, 0.0], [100.0, 100.0], [100.0, 0.0], [0.0, 100.0]],
        };
        assert!(bow.crosses_itself());
        assert!(job.add_shape(floor, sheet, bow, None).is_err());
        let room = Outline::Rect {
            rect: [0.0, 0.0, 200.0, 100.0],
        };
        let id = job.add_shape(floor, sheet, room, None).unwrap();
        // A cut-out that sticks out of the area, and one that overlaps another.
        let half_out = Outline::Rect {
            rect: [150.0, 20.0, 250.0, 60.0],
        };
        assert!(job.add_hole(floor, id, half_out).is_err());
        let first = Outline::Rect {
            rect: [20.0, 20.0, 60.0, 60.0],
        };
        job.add_hole(floor, id, first).unwrap();
        let over = Outline::Circle {
            center: [60.0, 60.0],
            radius: 15.0,
        };
        assert!(job.add_hole(floor, id, over).is_err());
        let clear = Outline::Circle {
            center: [150.0, 50.0],
            radius: 15.0,
        };
        job.add_hole(floor, id, clear).unwrap();
        let s = &job.item(floor).unwrap().shapes().unwrap()[0];
        assert!(close(
            s.area(),
            20_000.0 - 1600.0 - std::f64::consts::PI * 225.0
        ));
    }

    #[test]
    fn what_the_sheet_does_not_show_is_not_taken_off() {
        use crate::synth::pdf_with_catalog;
        // A layer switched off, a line cropped away, and a line that crosses the crop edge.
        let content = "/OC /L1 BDC 10 10 m 50 10 l S EMC\n\
                       /OC /L2 BDC 10 30 m 50 30 l S EMC\n\
                       300 50 m 380 50 l S\n150 70 m 250 70 l S\n";
        let doc = pdf_with_catalog(
            "/OCProperties << /OCGs [5 0 R 6 0 R] /D << /OFF [5 0 R] >> >>",
            400.0,
            300.0,
            "/CropBox [0 0 200 300]",
            "/Properties << /L1 5 0 R /L2 6 0 R >>",
            content,
            &[
                "<< /Type /OCG /Name (Demolition) >>".to_string(),
                "<< /Type /OCG /Name (Power) >>".to_string(),
            ],
        );
        let page = extract_page(&doc, 0).unwrap();
        assert_eq!(page.width, 200.0);
        let ys: Vec<f64> = page.segments.iter().map(|s| s.a[1]).collect();
        assert_eq!(ys, vec![270.0, 230.0], "{:?}", page.segments);
        assert!(close(
            style_totals(&page).iter().map(|t| t.length).sum::<f64>(),
            140.0
        ));

        // A line outside the clipping path, one that crosses it, one drawn after the clip is
        // lifted, and a line "erased" in white.
        let content = "q 0 0 100 100 re W n 150 50 m 190 50 l S 50 60 m 150 60 l S Q\n\
                       150 70 m 190 70 l S\n1 1 1 RG 10 80 m 90 80 l S\n";
        let page = extract_page(&pdf(400.0, 300.0, "", "", content, &[]), 0).unwrap();
        let ys: Vec<f64> = page.segments.iter().map(|s| s.a[1]).collect();
        assert_eq!(ys, vec![240.0, 230.0], "{:?}", page.segments);
        // On a sheet drawn on black, white lines are the drawing.
        let dark = format!("0 0 0 rg 0 0 400 300 re f\n{content}");
        let page = extract_page(&pdf(400.0, 300.0, "", "", &dark, &[]), 0).unwrap();
        assert_eq!(page.segments.len(), 4 + 3);
        // A form shows nothing outside its bounding box.
        let form = crate::synth::stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 20 20]",
            "5 5 m 15 5 l S 50 5 m 80 5 l S",
        );
        let page = extract_page(
            &pdf(
                400.0,
                300.0,
                "",
                "/XObject << /F 5 0 R >>",
                "/F Do",
                &[form],
            ),
            0,
        )
        .unwrap();
        assert_eq!(page.segments.len(), 1);
    }

    #[test]
    fn lines_drawn_over_one_another_are_measured_once() {
        // 0..100 and 50..150 on one line, the first drawn twice, and a separate line that only
        // meets the end.
        let content =
            "10 50 m 110 50 l S 10 50 m 110 50 l S 60 50 m 160 50 l S 160 50 m 160 90 l S";
        let page = extract_page(&pdf(400.0, 300.0, "", "", content, &[]), 0).unwrap();
        assert_eq!(page.segments.len(), 4);
        assert!(close(length(&page, 0..4), 150.0 + 40.0));
        let run = lines(&page, 0..4);
        assert_eq!(run.len(), 2, "{run:?}");
        assert_eq!(run[0], [[10.0, 250.0], [160.0, 250.0]]);
        assert!(close(style_totals(&page)[0].length, 190.0));
    }

    #[test]
    fn items_sheets_and_measurements_can_be_named() {
        let mut job = Job::new();
        let sheet = job.add_sheet(Path::new("p.pdf"), 0, "p");
        let emt = job.add_length("Length 1");
        let run = job
            .add_run(emt, sheet, vec![vec![[0.0, 0.0], [72.0, 0.0]]], false)
            .unwrap();
        job.add_run(emt, sheet, vec![vec![[0.0, 9.0], [36.0, 9.0]]], false)
            .unwrap();
        // Without named measurements the CSV is the one table.
        assert!(!job.csv().contains("measurement,"));

        job.rename_item(emt, "  3/4 in EMT ").unwrap();
        job.rename_sheet(sheet, "E-101").unwrap();
        job.name_run(emt, run, "Feeder to MCC-1").unwrap();
        assert!(job.rename_item(emt, "  ").is_err());
        assert!(job.rename_sheet(sheet, "").is_err());
        assert!(job.name_run(emt, 999, "x").is_err());
        assert_eq!(job.item(emt).unwrap().name, "3/4 in EMT");
        assert_eq!(job.sheet(sheet).unwrap().name, "E-101");

        job.set_scale(&[sheet], "1in=10ft").unwrap();
        let csv = job.csv();
        assert!(csv.contains("3/4 in EMT,length,E-101,15.00,ft"), "{csv}");
        assert!(
            csv.contains(
                "\nmeasurement,item,drawing,quantity,unit,note\nFeeder to MCC-1,3/4 in EMT,E-101,10.00,ft,\n"
            ),
            "{csv}"
        );

        // The name is saved, and a file written before names existed still opens.
        let text = serde_json::to_string(&job).unwrap();
        let back: Job = serde_json::from_str(&text).unwrap();
        assert_eq!(back, job);
        job.name_run(emt, run, "").unwrap();
        assert!(
            !serde_json::to_string(&job)
                .unwrap()
                .contains("\"name\":\"\"")
        );
    }

    #[test]
    fn snapping_prefers_ends_then_crossings_then_lines() {
        let page = extract_page(
            &pdf(
                200.0,
                200.0,
                "",
                "",
                "20 100 m 180 100 l S 100 20 m 100 180 l S",
                &[],
            ),
            0,
        )
        .unwrap();
        let snap = Snapper::new(&page);
        let s = snap.snap(&page, [21.5, 101.0], 4.0);
        assert_eq!((s.kind, s.point), (SnapKind::End, [20.0, 100.0]));
        let s = snap.snap(&page, [101.5, 98.5], 4.0);
        assert_eq!(s.kind, SnapKind::Cross);
        assert!(close(s.point[0], 100.0) && close(s.point[1], 100.0));
        let s = snap.snap(&page, [60.0, 102.0], 4.0);
        assert_eq!((s.kind, s.point), (SnapKind::Line, [60.0, 100.0]));
        let s = snap.snap(&page, [40.0, 40.0], 4.0);
        assert_eq!((s.kind, s.point), (SnapKind::Free, [40.0, 40.0]));
    }

    #[test]
    fn a_job_round_trips_through_its_file_with_relative_drawing_paths() {
        let page = three();
        let dir = std::env::temp_dir().join(format!("takeoff-job-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("drawings")).unwrap();
        let mut job = Job::new();
        let sheet = job.add_sheet(&dir.join("drawings/e101.pdf"), 0, "E-101");
        assert_eq!(
            job.add_sheet(&dir.join("drawings/e101.pdf"), 0, "again"),
            sheet
        );
        let item = job.add_count("Receptacle");
        let rect = [48.0, 80.0, 62.0, 102.0];
        let template = template_from_region(&page, rect, "r", false).unwrap();
        let hits = find(&PageIndex::new(&page), &template, &Default::default());
        job.merge_hits(item, sheet, &hits).unwrap();
        let emt = job.add_length("=EMT, 3/4");
        job.add_run(emt, sheet, vec![vec![[0.0, 0.0], [72.0, 0.0]]], false)
            .unwrap();
        job.set_scale(&[sheet], "1in=10ft").unwrap();

        let file = dir.join("job.json");
        job.save(&file).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("\"drawings/e101.pdf\"") || text.contains("drawings\\\\e101.pdf"));
        let mut back = Job::load(&file).unwrap();
        assert_eq!(back, job);
        // New ids don't collide with loaded ones.
        let fresh = back.add_count("Switch");
        assert!(job.items.iter().all(|i| i.id != fresh));
        assert!(matches!(back.item(fresh).unwrap().kind, ItemKind::Count(_)));

        let csv = job.csv();
        assert!(csv.contains("Receptacle,count,E-101,3,ea,3,0,0,"));
        assert!(csv.contains("\"'=EMT, 3/4\",length,E-101,10.00,ft"));
        assert!(Job::load(&dir.join("missing.json")).is_err());
        std::fs::write(&file, "{ not json").unwrap();
        assert!(Job::load(&file).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A traced run saved by an earlier version, a two-point path per line, is joined into
    /// paths on loading, as a fresh trace of the same lines would be, so the guards against
    /// measuring the same lines twice still recognise it.
    #[test]
    fn a_run_traced_by_an_earlier_version_is_joined_on_loading() {
        use crate::{Point, runs::polylines};
        let dir = std::env::temp_dir().join(format!("takeoff-old-run-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut job = Job::new();
        let sheet = job.add_sheet(&dir.join("p.pdf"), 0, "P-1");
        let pipe = job.add_length("2 in CW");
        let lines = [
            [[10.0, 100.0], [110.0, 100.0]],
            [[110.0, 100.0], [110.0, 40.0]],
            [[200.0, 100.0], [260.0, 100.0]],
        ];
        let old: Vec<Vec<Point>> = lines.iter().map(|l| l.to_vec()).collect();
        let run = job.add_run(pipe, sheet, old.clone(), true).unwrap();
        // A hand-drawn run of two-point paths is left as it was drawn.
        let hand = job.add_run(pipe, sheet, old.clone(), false).unwrap();
        let length = job.summary().lengths[0].points;
        let file = dir.join("job.json");
        job.save(&file).unwrap();
        let back = Job::load(&file).unwrap();
        let ItemKind::Length(l) = &back.item(pipe).unwrap().kind else {
            panic!("not a length item");
        };
        let traced = l.runs.iter().find(|r| r.id == run).unwrap();
        assert_eq!(traced.paths, polylines(&lines));
        assert_eq!(traced.paths.len(), 2);
        let drawn = l.runs.iter().find(|r| r.id == hand).unwrap();
        assert_eq!(drawn.paths, old);
        assert!(close(back.summary().lengths[0].points, length));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Groups: a column of the CSV where any item has one, and none where no item has. How
    /// the list was filtered and grouped is kept in the takeoff file.
    #[test]
    fn groups_are_a_csv_column_and_the_list_layout_is_saved() {
        use crate::job::{GroupBy, Kind, ListLayout, RegionKind};
        let dir = std::env::temp_dir().join(format!("takeoff-groups-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut job = Job::new();
        let sheet = job.add_sheet(&dir.join("E-1.pdf"), 0, "E-1");
        job.set_scale(&[sheet], "1in=10ft").unwrap();
        let lights = job.add_count("Light, type A");
        job.toggle_mark(lights, sheet, [100.0, 100.0]).unwrap();
        let emt = job.add_length("EMT");
        let run = job
            .add_run(emt, sheet, vec![vec![[0.0, 0.0], [72.0, 0.0]]], false)
            .unwrap();
        job.name_measurement(emt, run, "Feeder").unwrap();
        let zone = RegionKind::Zone {
            name: "Level 1".into(),
        };
        job.add_region(sheet, [0.0, 0.0, 300.0, 300.0], zone)
            .unwrap();

        // No groups: the tables as they always were.
        let plain = job.csv();
        assert!(plain.starts_with("item,type,drawing,"), "{plain}");
        assert!(plain.contains("\nmeasurement,item,drawing,"), "{plain}");
        assert!(plain.contains("\nzone,item,type,"), "{plain}");

        // One item in a group: every table leads with the group, empty where an item has none.
        job.set_item_group(lights, " Lighting ").unwrap();
        assert_eq!(job.group_names(), ["Lighting"]);
        let csv = job.csv();
        assert!(csv.starts_with("group,item,type,drawing,"), "{csv}");
        assert!(
            csv.contains("\nLighting,\"Light, type A\",count,TOTAL,1,ea"),
            "{csv}"
        );
        assert!(csv.contains("\n,EMT,length,TOTAL,10.00,ft"), "{csv}");
        assert!(csv.contains("\ngroup,measurement,item,drawing,"), "{csv}");
        assert!(csv.contains("\n,Feeder,EMT,E-1,10.00,ft"), "{csv}");
        assert!(csv.contains("\ngroup,zone,item,type,"), "{csv}");
        assert!(
            csv.contains("\nLighting,Level 1,\"Light, type A\",count,1,ea"),
            "{csv}"
        );
        // Every row of a table has as many columns as its heading.
        for table in csv.split("\n\n") {
            let mut rows = table.lines();
            let columns = |row: &str| {
                let mut quoted = false;
                row.chars()
                    .filter(|c| {
                        quoted ^= *c == '"';
                        *c == ',' && !quoted
                    })
                    .count()
            };
            let heading = columns(rows.next().unwrap());
            for row in rows {
                assert_eq!(columns(row), heading, "{row}");
            }
        }
        job.set_item_group(lights, "").unwrap();
        assert_eq!(job.csv(), plain);

        // The list's layout: not written while it is plain, and read back as it was saved.
        let file = dir.join("takeoff.json");
        job.save(&file).unwrap();
        assert!(!std::fs::read_to_string(&file).unwrap().contains("\"list\""));
        assert_eq!(Job::load(&file).unwrap().list, ListLayout::default());
        job.set_item_group(lights, "Lighting").unwrap();
        job.list = ListLayout {
            filter: "light".into(),
            kind: Some(Kind::Count),
            on_sheet: true,
            group_by: GroupBy::Group,
        };
        job.save(&file).unwrap();
        let back = Job::load(&file).unwrap();
        assert_eq!(back.list, job.list);
        assert_eq!(back.item(lights).unwrap().group, "Lighting");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The list for Accubid: one row per item with what is bought, by zone where there are
    /// zones, and saying what a missing scale leaves out.
    #[test]
    fn the_accubid_list_has_what_is_bought() {
        use crate::job::RegionKind;
        let mut job = Job::new();
        let (one, two) = (
            job.add_sheet(Path::new("/d/E-1.pdf"), 0, "E-1"),
            job.add_sheet(Path::new("/d/E-2.pdf"), 0, "E-2"),
        );
        job.set_scale(&[one], "1in=10ft").unwrap();
        let lights = job.add_count("Light, type A");
        job.toggle_mark(lights, one, [100.0, 100.0]).unwrap();
        job.toggle_mark(lights, one, [500.0, 100.0]).unwrap();
        job.set_item_code(lights, " LT-A ").unwrap();
        job.set_item_group(lights, "Lighting").unwrap();
        let emt = job.add_length("3/4 in EMT");
        job.add_run(emt, one, vec![vec![[0.0, 0.0], [72.0, 0.0]]], false)
            .unwrap();
        // A run on the sheet without a scale has no real length.
        job.add_run(emt, two, vec![vec![[0.0, 0.0], [72.0, 0.0]]], false)
            .unwrap();
        let wire = job.add_length("#12 THHN");
        job.add_run(wire, one, vec![vec![[0.0, 0.0], [72.0, 0.0]]], false)
            .unwrap();
        if let Some(ItemKind::Length(l)) = job.item_mut(wire).map(|i| &mut i.kind) {
            l.multiplier = 3.0;
            l.waste = 10.0;
        }
        let slab = job.add_area("Slab");
        let rect = Outline::Rect {
            rect: [0.0, 0.0, 72.0, 144.0],
        };
        job.add_shape(slab, one, rect, None).unwrap();
        let unused = job.add_count("Unused");

        let csv = job.accubid_csv();
        let rows: Vec<&str> = csv.lines().collect();
        assert_eq!(rows[0], "Item,Qty,Unit,Part,Location,Group,Note");
        assert_eq!(rows[1], "\"Light, type A\",2,ea,LT-A,,Lighting,");
        assert_eq!(
            rows[2],
            "3/4 in EMT,10.00,ft,,,,1 on sheets without a scale are NOT included"
        );
        assert_eq!(
            rows[3],
            "#12 THHN,33.00,ft,,,,\"length to order: with conductors, drops and waste\""
        );
        assert_eq!(rows[4], "Slab,200.00,sq ft,,,,");
        // Nothing counted, nothing to import.
        assert_eq!(rows.len(), 5, "{csv}");
        assert!(job.item(unused).is_some());

        // With zones each item is a row per zone, and the rows add up to the item's total.
        let zone = RegionKind::Zone {
            name: "East".into(),
        };
        job.add_region(one, [300.0, 0.0, 700.0, 300.0], zone)
            .unwrap();
        job.set_sheet_zone(one, "Level 1").unwrap();
        let csv = job.accubid_csv();
        assert!(
            csv.contains("\n\"Light, type A\",1,ea,LT-A,Level 1,Lighting,\n"),
            "{csv}"
        );
        assert!(
            csv.contains("\n\"Light, type A\",1,ea,LT-A,East,Lighting,\n"),
            "{csv}"
        );
        assert!(csv.contains("\n#12 THHN,33.00,ft,,Level 1,,"), "{csv}");
    }
}

/// A path that names a folder or a device is refused at once, not read forever.
#[test]
fn only_ordinary_files_are_read() {
    let dir = std::env::temp_dir();
    let started = std::time::Instant::now();
    assert!(matches!(
        crate::read(&dir),
        Err(crate::TakeoffError::Invalid(_))
    ));
    #[cfg(unix)]
    {
        let refused = crate::read(std::path::Path::new("/dev/zero"));
        assert!(matches!(refused, Err(crate::TakeoffError::Invalid(_))));
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    let file = dir.join(format!("takeoff-read-{}.txt", std::process::id()));
    std::fs::write(&file, b"plain").unwrap();
    assert_eq!(crate::read(&file).unwrap(), b"plain");
    let _ = std::fs::remove_file(file);
}

/// Traced lines are joined end to end into paths, ending where more than two lines meet,
/// with nothing drawn twice or left out.
#[test]
fn lines_are_joined_into_paths() {
    use crate::{Point, job::path_length, runs::polylines};
    let total =
        |lines: &[[Point; 2]]| -> f64 { lines.iter().map(|l| crate::dist(l[0], l[1])).sum() };
    // An L drawn as three lines, one of them backwards, given out of order.
    let l = [
        [[100.0, 0.0], [100.0, 50.0]],
        [[0.0, 0.0], [50.0, 0.0]],
        [[100.0, 0.0], [50.0, 0.0]],
    ];
    let paths = polylines(&l);
    assert_eq!(
        paths,
        vec![vec![[0.0, 0.0], [50.0, 0.0], [100.0, 0.0], [100.0, 50.0]]]
    );
    assert!((path_length(&paths) - total(&l)).abs() < 1e-9);
    // A tee: the three arms meet at one point, so each is a path of its own.
    let tee = [
        [[0.0, 0.0], [10.0, 0.0]],
        [[10.0, 0.0], [20.0, 0.0]],
        [[10.0, 0.0], [10.0, 10.0]],
        [[10.0, 10.0], [10.0, 20.0]],
    ];
    let paths = polylines(&tee);
    assert_eq!(paths.len(), 3, "{paths:?}");
    assert_eq!(paths[2], vec![[10.0, 0.0], [10.0, 10.0], [10.0, 20.0]]);
    assert!((path_length(&paths) - total(&tee)).abs() < 1e-9);
    // A closed square is one path round, back to where it started.
    let square = [
        [[0.0, 0.0], [5.0, 0.0]],
        [[5.0, 0.0], [5.0, 5.0]],
        [[5.0, 5.0], [0.0, 5.0]],
        [[0.0, 5.0], [0.0, 0.0]],
    ];
    let paths = polylines(&square);
    assert_eq!(paths.len(), 1);
    assert_eq!(paths[0].len(), 5);
    assert_eq!(paths[0].first(), paths[0].last());
    // The same lines give the same paths every time.
    assert_eq!(polylines(&tee), polylines(&tee));
    assert!(polylines(&[]).is_empty());
}

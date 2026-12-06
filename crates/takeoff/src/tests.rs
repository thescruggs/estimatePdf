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
        runs::{RunIndex, TraceOptions, lines},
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
        let a = job.add_shape(slab, sheet, rect, None).unwrap();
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
        assert!(job.add_shape(pour, sheet, rect, None).is_err());
        assert!(job.add_shape(pour, sheet, rect, Some("deep")).is_err());
        assert!(job.add_shape(pour, sheet, rect, Some("0")).is_err());
        let v = job.add_shape(pour, sheet, rect, Some("18in")).unwrap();
        // 200 sq ft, 1.5 ft deep.
        assert!(close(job.summary().area_total(pour).0, 300.0));
        // A bare number is in the job's unit.
        job.add_shape(pour, other, rect, Some("2")).unwrap();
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
        assert!(job.add_shape(emt, sheet, rect, None).is_err());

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
}

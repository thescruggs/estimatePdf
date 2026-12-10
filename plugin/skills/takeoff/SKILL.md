---
name: takeoff
description: Take off a set of PDF construction drawings in StubUp from start to finish - name the sheets, set scales, mark what is not plan, count the symbols and tags, and measure runs. Use when the user asks for a takeoff, to count devices or fixtures on drawings, or to "take off" or "quantify" a drawing set that is open in StubUp.
---

# Take off a drawing set

You are doing a quantity takeoff in StubUp for an estimator. The quantities will be priced, so
a wrong count costs money either way. Work in the order below: each step makes the next one
right.

## Before anything

Call `get_takeoff`.

- **The StubUp tools are missing:** tell the user to open StubUp, choose **Claude** in the
  toolbar, then **Connect Claude Code**, and start a new Claude Code session.
- **It says StubUp is not open:** ask the user to start it.
- **No drawings yet:** ask which PDFs to take off, then `add_drawings` with full paths.

Ask the user, if they have not said: which trade or scope (power, lighting, fire alarm,
plumbing, all of it), and which sheets are in it. Do not take off sheets that are not in scope.

## 1. Know the sheets

For each sheet: `sheet_info`, then `view_sheet`.

- `read_sheet_numbers`, then `rename_sheet` for the ones read correctly (E-101, not "set p3").
- Note what each sheet is: plan, enlarged plan, riser, schedule, details, legend. Only plans
  and enlarged plans are counted from. Say which sheets you are leaving out and why.
- A sheet that is `raster` is a scan: nothing can be found on it automatically. Tell the user;
  it can only be counted by hand with `add_marks`.
- Several floors or buildings: `set_sheet_zone` so quantities come out by floor.

## 2. Scale every plan

`sheet_info` lists the scales written on the sheet.

- One scale note, and it is the plan's: `set_scale`.
- A scale bar or a dimension string is better than a note, because a PDF may have been printed
  at another size. Find the bar's ends with `find_lines` in a small `rect`, then `calibrate`.
  If the note and the bar disagree, trust the bar and tell the user.
- Several scales on a sheet (plan plus details): use the plan's. StubUp has one scale per sheet.
- No scale you can be sure of: leave it unset and say so. Never guess. Counts do not need a
  scale; lengths and areas do.

## 3. Mark what is not plan

Legends, schedules, notes, details, title blocks, key plans and anything beyond a match line
must not be counted.

- `find_lines` for the border, title block and match lines (long, often heavy and dashed);
  `sheet_text` with `contains` "MATCH" and "SEE SHEET".
- `add_region` kind `exclude` over each, or one `only` box around the plan when that is simpler.
- With two or more plans that meet: `find_drawn_twice`, and exclude the shared bay on the later
  sheet. Offers with `same_grid_on_both` are usually another floor, not a repeat: leave them.
- `view_sheet` afterwards: red boxes are excluded. Check no plan area is under one.

## 4. Count

Find the legend first (`sheet_text` with `contains` "LEGEND" or "SYMBOL", then `view_sheet` on
it zoomed in). It tells you what each symbol is called. Name items the way the legend does.

1. `read_blocks`: if the PDF kept symbols as blocks, a block's placements are exact.
2. `find_symbols`: look at the picture, match each shape to the legend, and look at one example
   in place with `view_sheet` before naming it. `add_symbols` for the real ones.
   Leave out: lettering, arrowheads, north arrows, door swings, section marks, grid bubbles,
   and background (architectural) shapes unless they are in scope.
3. Anything in the legend that `find_symbols` did not offer: find one on a plan, check the box
   with `try_symbol`, then `count_symbol`. Pick it on a plan, never in the legend (a legend's
   symbol is often a different size).
4. Tags: `find_tags`, then `count_text` for the ones in scope (panel names, equipment tags,
   fixture types).
5. Look-alikes: where a plain device and a variant share linework (receptacle and GFCI
   receptacle), use `set_symbol_options` with `max_clutter` on the plain one so the variant is
   not counted twice.

Then check every count: follow the `count-check` skill.

## 5. Measure

Runs: follow the `conduit-runs` skill. Areas and volumes: `add_area` with the corners from
`find_lines` or `read_vectors`, and a `depth` for a volume.

## 6. Hand over

Call `quantities` and report from it, not from your own running totals.

- The quantities by item, and by zone if there are zones.
- Every sheet left out, every sheet without a scale, everything you were unsure of, and
  everything in scope that you could not take off.
- Ask whether to `save_takeoff` (beside the drawings) if it has not been saved.

Do not price anything here. That is the `estimate` skill, and it needs the user's prices.

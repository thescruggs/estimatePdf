---
name: conduit-runs
description: Measure conduit, wire, cable, pipe or duct runs on drawings in StubUp by size or type, snapped to the linework, and turn them into lengths to order with conductors, drops and waste. Use when the user asks to measure conduit, homeruns, feeders, branch circuits, piping or any run length.
---

# Measure runs

Lengths need a scale. `get_takeoff` first: any sheet with `scale` null must be scaled before
its runs mean anything (see the `takeoff` skill, step 2). If the StubUp tools are missing or
StubUp is not open, tell the user to open StubUp and choose **Claude → Connect Claude Code**.

## 1. Learn how runs are drawn on this set

Ask the user if you cannot tell: what is to be measured (all conduit, feeders only, by size),
and how sizes are shown.

- `sheet_info`: the line styles with the length drawn in each. Conduit and wiring are usually
  one or two styles, often on their own layer (`E-POWR-CIRC`, `E-LITE-CIRC`), drawn as arcs or
  dashed. Walls and the background plan are other styles, often faint grey.
- `view_sheet` zoomed in on a typical room, and the legend's line types.
- `read_vectors` on one run to see its style number and layer.
- Sizes are rarely drawn: they come from tags on the run (`3/4"C`), tick marks (conductor
  count), the panel schedule, or a general note ("ALL CONDUIT 3/4\" UNLESS NOTED"). Read the
  notes with `sheet_text`.

Say what you concluded before measuring a whole set.

## 2. Measure

One length item per size and type, named as it is bought: `3/4 in EMT`, `#12 THHN`,
`1 in PVC sch 40`.

- **A whole style is one kind of run:** `trace_run` with `whole_style` true on a line of it.
  Fast and exact. Check the answer's `box` and `lines` are sensible, and look at it.
- **Run by run:** `trace_run` at a point on the run. It follows touching ends and tees but not
  crossings. Check the `box`: a trace that took in a wall or the border went wrong; remove it
  with `remove_measurement`.
- **Not real lines** (filled outlines, a scan, or runs you route yourself): `measure_run` with
  points along it. Take the points from `find_lines` or `read_vectors` and let it snap.
- **Dashed runs exploded into dashes** measure as ink, short. Use `measure_run` along them, or
  `find_lines` with a `gap` to get the joined line's ends.
- Name important runs with `name_measurement` ("Feeder to LP-1").
- Homerun arrows are not a route: the run to the panel is not drawn. Either route it with
  `measure_run` the way it would be installed (along corridors, square to the building) or
  report homeruns separately for the user to allow for. Say which you did.

`view_sheet` after each sheet: runs are coloured lines. Nothing measured twice, nothing left.

## 3. Lengths to order

Plan length is not what is bought. `set_length_extras` on each item:

- `multiplier`: conductors pulled in the conduit (3 for two hots and a neutral, as the user's
  practice says). Use a separate wire item when conduit and wire are both priced: trace the
  same runs into a second item and set the multiplier there.
- `drop` and `drops_per_run` / `one_drop_per_counted`: the vertical length that is not on the
  plan: down to a device, up to the ceiling. Ask the user for their allowance (8 ft is common
  for a wall device from above a ceiling); do not invent one.
- `waste_percent`: the user's figure.

The measured length stays reported beside the length to order.

## Report

From `quantities`: each item's measured length and length to order, and how the order length
was worked out. Then: sheets without a scale, runs you routed yourself, homeruns not measured,
sizes you assumed and from which note, and anything you could not tell apart.

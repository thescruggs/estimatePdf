---
name: count-check
description: Check the counts of a StubUp takeoff sheet by sheet against the drawing and correct them by hand - add missed symbols, remove wrong ones, fix look-alikes. Use after counting symbols, or when the user asks to verify, audit, QA or correct counts, or says a count looks wrong.
---

# Check and correct the counts

A matcher found these symbols. It misses copies drawn a little differently or with a line
through them, and it counts look-alikes. Your job is to make each count true, and to say how
sure you are.

Call `get_takeoff` first. If the StubUp tools are missing or StubUp is not open, tell the user
to open StubUp and choose **Claude → Connect Claude Code**.

## For each count item, on each sheet it is on

1. **Look.** `view_sheet` with the takeoff drawn: counted symbols are boxed in the item's
   colour. A whole E-size sheet is too coarse to judge: go over it in `rect` tiles of about
   600 × 450 points (roughly 8 by 6 inches), in rows, so nothing is skipped.
2. **Missed copies** (a symbol with no box):
   - Many missed: the match is too strict. `set_symbol_options` with a higher `tolerance`
     (try 0.9, then 1.2), then look again. If they are turned or mirrored, check `rotation`
     and `mirror`.
   - A few, drawn differently (another size, clipped by a wall, a line through them): add them
     with `add_marks` at each one's middle. Take the middle from `read_shapes` in that tile,
     not by eye, when you can.
3. **Wrong copies** (a box on something else):
   - A busier symbol that contains this one (a GFCI where a plain receptacle is drawn): set
     `max_clutter` (0.25) with `set_symbol_options`.
   - Part of lettering, a hatch or a wall: lower `tolerance`, or `remove_marks` on those.
   - In a legend, schedule or detail: that area needs an `exclude` region, not hand removal.
4. **Counted twice.** Two items whose boxes sit on the same symbol: one of them is wrong.
   `what_is_at` on the spot lists every item that has a mark there.
5. **Cross-check with tags.** Where fixtures or devices carry a tag (`read_tags`), the number
   of tags and the number of symbols should agree. Where they do not, look at that area.
6. **Cross-check with a schedule.** If a panel or fixture schedule gives a quantity, compare.
   A difference is a finding to report, not something to force.

Changing a setting recounts the item and keeps marks added and removed by hand.

## Things only a hand count can do

- A scanned sheet: `new_item` kind `count`, then `add_marks` on each one you can see.
- Something that is not a repeating symbol (a one-off piece of equipment, a note such as
  "TYP. OF 4"): count it by hand, and say in your report that it came from a note.
- "TYP." and "(4)" notes multiply what is drawn. Do not multiply silently: add the marks or
  tell the user the note is there.

## Report

For each item: the count before and after, what you added and removed and why, and whether you
looked at every part of every sheet or sampled. List what you could not decide, with the
sheet and position, so the user can look at exactly that.

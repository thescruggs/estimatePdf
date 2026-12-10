---
name: revision
description: Take revised drawings into a StubUp takeoff - replace sheets with their revisions, recount, find what changed, fix the marks and measurements in changed places, and report the change in quantities. Use when the user has an addendum, a bulletin, an ASI, revised or reissued drawings, or asks what changed between drawing sets.
---

# Take in a revision

The takeoff is kept and the drawing under it is replaced. Marks and measurements made by hand
stay where they were, which is exactly why the changed places must be looked at.

Call `get_takeoff` first. If the StubUp tools are missing or StubUp is not open, tell the user
to open StubUp and choose **Claude → Connect Claude Code**.

## 1. Before

- `save_takeoff` if there are unsaved changes, and suggest the user keeps a copy of the
  takeoff file as it was bid. A revision is taken in on top of it.
- Call `quantities` and keep the result: it is the "before".
- Work out which revised page replaces which sheet. Match by sheet number in the title block
  (`read_sheet_numbers` on the current set; for the revised PDF, ask the user or add it with
  `add_drawings`, read its numbers, then `remove_sheet` the added copies). Do not match by
  page order unless the user says the PDFs are page for page.
- Sheets that are new in the revision are added with `add_drawings` and taken off like any
  sheet. Sheets that were deleted: ask before `remove_sheet`.

## 2. Replace

`replace_with_revision` for each sheet (`all_sheets_of_the_pdf` when the revised PDF is page
for page with the old one). Symbols and tags are counted again; it answers with the new counts.

## 3. Look at what changed

For each replaced sheet: `revision_changes`.

- It lists a box around each changed place and how many marks and measurements lie in them.
- Compared by position: a sheet that was moved or rescaled on the page shows as changed
  everywhere. If nearly everything changed, say so and check the scale again (`sheet_info`,
  and re-`calibrate` if there is a bar) before trusting anything.
- `view_sheet` on each changed box, zoomed in. Look for the revision cloud and delta.

In each changed place:

- Found symbols have been recounted already. Check them as in the `count-check` skill.
- **Marks added by hand are still there** even if the symbol was deleted: `remove_marks`.
- **Marks removed by hand stay removed** even if that symbol is now wanted: `add_marks`.
- **Runs and areas do not move.** A run whose route changed: `remove_measurement` and measure
  it again. An area whose outline changed: the same.
- Regions (legend, match line) may need moving if the sheet was rearranged.

## 4. Report the change

Call `quantities` again and compare with the "before", item by item:

| Item | Before | After | Change |

Then, per sheet: what changed and where, what you corrected by hand, and what you could not
decide. Changes in quantity that you cannot trace to a changed place on a drawing are
suspicious: say so.

If the user wants the change priced, that is the `estimate` skill on the difference, with
their prices.

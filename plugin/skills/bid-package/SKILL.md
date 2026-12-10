---
name: bid-package
description: Package a StubUp takeoff as bid backup - save the takeoff, write the quantities CSV and the marked-up PDFs, and write a scope sheet of what was counted, assumed and excluded. Use when the user asks to export, package, document or hand off a takeoff, or wants marked-up drawings or backup for a bid.
---

# Package the takeoff

The backup is what lets someone else, or the user in three months, see where a number came
from. Call `get_takeoff` first. If the StubUp tools are missing or StubUp is not open, tell
the user to open StubUp and choose **Claude → Connect Claude Code**.

## 1. Where

Ask for a folder if the user has not named one. Default: a folder named `takeoff` beside the
saved takeoff (`saved_as` in `get_takeoff`), or beside the drawings. All paths given to
StubUp's tools must be full paths.

## 2. Tidy first

- Items still called "Count 3" or "Symbol 7": name them with `update_item`, or ask what they
  are. An unnamed item in a bid file is a question waiting to be asked.
- Sheets still named after the file and page: `read_sheet_numbers`, then `rename_sheet`.
- Items that should not be in the package (trials, duplicates): ask before `remove_item`.
- Hidden items are in the legend of the marked PDF but not drawn. Show what should be seen
  (`update_item` with `hidden` false).

## 3. Write

1. `save_takeoff`: `<folder>/takeoff.json`, or where it already lives.
2. `export_csv`: `<folder>/quantities.csv`.
   If the user estimates in Accubid, also `export_accubid`: `<folder>/accubid.csv`, a flat
   list (Item, Qty, Unit, Part, Location, Group, Note) for Accubid's import, where they say
   which column is which. `Part` is each item's `code`: ask for their Accubid item codes, or
   a file that has them, and set them with `update_item`. Never make a code up.
3. `export_marked_pdf`: `<folder>/marked`. One `<drawing>-takeoff.pdf` per drawing file, with
   every counted symbol boxed, every run and area in its item's colour, excluded areas clouded
   in red, and a legend of quantities at the top left. The originals are not changed.
4. A scope sheet, `<folder>/scope.md`, written by you from `get_takeoff` and `quantities`:

   - **Drawings:** each sheet with its name, file and page, scale (and whether it was typed or
     calibrated), and zone. Sheets in the set that were not taken off, and why.
   - **Quantities:** the table by item, and by zone if there are zones.
   - **How lengths to order were worked out:** multiplier, drops and waste per item.
   - **Left out of the count:** each excluded region and what it covers (legend, title block,
     beyond match line to sheet X, drawn again on sheet Y).
   - **Counted by hand:** items or marks added by hand, and from what (a note, a scan).
   - **Assumptions and open questions:** everything unsure, anything in scope that could not
     be taken off, sheets without a scale.
   - The date, and the StubUp version if you know it.

Write only what is true of this takeoff. If you did not do the takeoff in this session, say
the scope sheet is read from the takeoff file and you cannot vouch for how counts were checked.

## 4. Confirm

List the files written with their full paths. Open nothing and send nothing anywhere unless
asked.

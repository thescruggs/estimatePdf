---
name: estimate
description: Build a priced estimate from the takeoff open in StubUp - material, labour, and markups - from the user's own prices and labour units, as a spreadsheet or a table. Use when the user asks for an estimate, a bid price, a budget, a cost breakdown or to price a takeoff.
---

# Price a takeoff

An estimate is quantities times prices. StubUp has the quantities. **The prices are the
user's.** Never supply a unit price, a labour unit, a labour rate, a tax rate or a markup from
your own knowledge, not even as a placeholder that looks real. A made-up price in a bid is
worse than a blank.

## 1. Get the quantities

Call `quantities` (CSV, the same as StubUp's Export CSV). If the StubUp tools are missing or
StubUp is not open, tell the user to open StubUp and choose **Claude → Connect Claude Code**.

The tables are read by their headings, not by column position: where items are in groups
(Lighting, Power) every table has a `group` column first, and an estimate laid out by group
should follow it.

Use these rows:

- `count` rows, `TOTAL`: each.
- `length to order` rows where an item has one (conductors, drops and waste are in it);
  otherwise the `length` total.
- `area` and `volume` totals.
- The by-zone table when the estimate is wanted by floor or phase.

Before pricing, check and tell the user:

- **Sheets without a scale.** Their lengths and areas are not in the totals. `get_takeoff`
  shows `sheets_without_a_scale` per item. Do not price a length that is short for this reason
  without saying so.
- **Has it been checked?** If the counts have not been verified (the `count-check` skill),
  say the estimate is on unchecked counts.
- **What is not in the takeoff at all.** Items a job of this kind needs that nobody counted:
  boxes, fittings, supports, wire terminations, panels and gear, permits, lifts, temporary
  power. List them as open items. Do not quietly add them with a price.

## 2. Get the prices

Ask for what you do not have, in one go:

- A price sheet, a supplier quote or a past estimate (a file: read it; `.xlsx` and `.csv` are
  both fine), or prices typed in.
- Labour units (hours per each, per foot or per 100 ft) and the labour rate, if labour is
  wanted.
- Tax on material, overhead, profit, and any contingency or bond, with what each is applied to.

Match takeoff items to price lines by what they are, and show the match. Where an item has no
price, leave the price blank and list it. Where a price line could be one of two items, ask.
Mind units: a price per 100 ft against a quantity in feet, per C or per M (hundred, thousand).

## 3. Build it

One line per takeoff item:

| Item | Qty | Unit | Material each | Material | Hours each | Hours | Labour | Total |

Then: material subtotal, tax on material, labour subtotal, any direct job costs the user gave,
overhead, profit, total. Apply markups in the order and on the base the user gave; if they did
not say, ask (overhead and profit on cost is not the same as margin on price).

- Compute, do not estimate: every extension is quantity times price, and every subtotal is a
  sum of the lines above it. In a spreadsheet use formulas so the user can change a price.
- Keep StubUp's item names so the estimate can be traced back to the takeoff.
- Round money to cents on each line and report the total as the sum of rounded lines.

If the user wants a spreadsheet and you have a spreadsheet skill, use it; otherwise write a
CSV. Save it where the user says, or beside the takeoff (`get_takeoff` gives `saved_as`).

## 4. Hand over

State, with the total:

- What the price includes and excludes.
- Every blank price and every open item.
- Every assumption the user gave you (conductors per conduit, drops, waste, rates, markups),
  so they can be read back.
- Sheets without a scale and unchecked counts, again, if either applies.

Offer the backup: `export_csv` and `export_marked_pdf` (the `bid-package` skill).

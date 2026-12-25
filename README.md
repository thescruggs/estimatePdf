# ![StubUp](docs/brand/measured-run/wordmark.png)

*(Called Takeoff until now. The repository, the programs `estimate-app` and `estimate`, and the
release files still carry the earlier names.)*

Quantity takeoff from PDF drawings: pick a symbol and count it on every sheet, correct the count
by hand, set each sheet's scale, and measure runs of conduit or pipe by size.

It reads the vector linework that CAD-exported ("non-scanned") PDFs contain, so counts and
lengths are computed from exact geometry, not from pixels. Scanned sheets have no linework: you
can still calibrate and measure them by hand, but symbols on them are not found automatically.

![An orange conduit run traced over a floor plan](docs/brand/measured-run/plan-artwork.png)

> **Alpha.** Version 0.1.0-alpha.16. Expect rough edges, save often, and check quantities before
> relying on them.

## Screenshots

Each is shown as drawn and with **Dark sheet** on. The drawing is a made-up power plan generated
by the test suite, not a real project.

| | As drawn | Dark sheet |
|---|---|---|
| **Count symbols and tags.** A receptacle and a light fixture picked once and counted everywhere; the tag `LP-1` counted as text. | ![Counting symbols](docs/images/count.png) | ![Counting symbols, dark sheet](docs/images/count-dark.png) |
| **Zones and count regions.** The legend is marked "not counted"; the conference room is a zone, and the count is broken down by zone. | ![Zones and regions](docs/images/zones.png) | ![Zones and regions, dark sheet](docs/images/zones-dark.png) |
| **Measure runs.** Runs traced from the linework, one of them named, with the length to order: three conductors, a drop per receptacle and 10% waste. | ![Measuring runs](docs/images/measure.png) | ![Measuring runs, dark sheet](docs/images/measure-dark.png) |
| **Areas and volumes.** A polygon area with a cut-out and its perimeter, and a slab volume. | ![Areas and volumes](docs/images/areas.png) | ![Areas and volumes, dark sheet](docs/images/areas-dark.png) |
| **Revisions.** The sheet replaced with its revision: added linework in green, removed in red, each change boxed, and the takeoff kept. | ![A revision compared](docs/images/revision.png) | ![A revision compared, dark sheet](docs/images/revision-dark.png) |

**Find symbols** offers the shapes that repeat, with a picture and a count:

![Find symbols](docs/images/find-symbols.png)

**Export marked PDF** writes a copy of the drawing with the takeoff and a legend on it (shown
here in another PDF viewer):

![The marked-up PDF](docs/images/marked-pdf.png)

To make these pictures again after a change to the interface:

```sh
TAKEOFF_README_SHOTS=docs/images cargo test -p estimate-app --test screenshots
```

## Install

Download the archive for your system from the
[Releases page](https://github.com/thescruggs/estimatePdf/releases). Nothing is installed: unpack
it and run. Each archive holds the viewer (`estimate-app`), the command-line tool (`estimate`),
`QUICKSTART.txt` and licence files.

### Windows (64-bit, Windows 10 or later)

1. Download `takeoff-0.1.0-alpha.16-windows-x64.zip`.
2. Right-click it, choose **Extract All…**, and pick a folder (for example `C:\StubUp`).
3. Double-click `estimate-app.exe`.
4. The program is not code-signed, so the first run shows "Windows protected your PC". Choose
   **More info**, then **Run anyway**.

To open drawings straight away, drag PDF files onto `estimate-app.exe`, or from a terminal:

```powershell
cd C:\StubUp\takeoff-0.1.0-alpha.16-windows-x64
.\estimate-app.exe C:\Drawings\E-101.pdf C:\Drawings\E-102.pdf
```

### Linux (64-bit, glibc 2.35 or newer: Ubuntu 22.04, Debian 12, Fedora 36 and later)

```sh
tar -xzf takeoff-0.1.0-alpha.16-linux-x64.tar.gz
cd takeoff-0.1.0-alpha.16-linux-x64
./estimate-app ~/drawings/*.pdf
```

It needs a working graphics driver (Vulkan or OpenGL) and runs on both Wayland and X11. The
file-open and save dialogs use the desktop portal (`xdg-desktop-portal`, present on GNOME, KDE and
most desktops); without it, pass the PDFs on the command line or drop them on the window.

To check a download, compare it with `SHA256SUMS` from the same release:

```sh
sha256sum -c SHA256SUMS --ignore-missing
```

### macOS (11 Big Sur or later, Apple silicon and Intel)

1. Download `StubUp-0.1.0-alpha.16-macos-universal.dmg`.
2. Open it and drag **StubUp** onto **Applications**.
3. Open StubUp from Applications.

If the build is not notarized by Apple, the first run is refused ("Apple could not verify…", or
"from an unidentified developer"). On macOS 14 and earlier, right-click StubUp, choose **Open**,
then **Open** again. On macOS 15 and later, try to open it once, then choose **Open Anyway** in
**System Settings → Privacy & Security**. This is needed only once.

The command-line tool is inside the app:

```sh
/Applications/StubUp.app/Contents/MacOS/estimate --help
```

To check the download on a Mac: `shasum -a 256 -c SHA256SUMS --ignore-missing`.

## Usage

### 1. Open the drawings

Start `estimate-app`, then choose **Add drawings…** or drop PDFs on the window. Every page of
every PDF becomes a sheet in the list on the left; click a sheet to show it.

- **Zoom:** scroll the mouse wheel. **Fit** shows the whole sheet.
- **Pan:** drag with the middle or right mouse button, or hold Space and drag.
- **Magnify:** hold Shift, and what is under the pointer is shown three times larger in a frame
  that follows it, measurements and counts included. Scroll while holding it to magnify more
  or less. Let go and it is gone; the view itself doesn't change, and clicks land where the
  pointer is, so it helps to place a point exactly. (While a line is being measured, Shift also
  keeps it square.)
- **Dark sheet:** tick it in the toolbar to show drawings as light lines on a dark background.
  Colours keep their hue (a red line stays red). Only the view changes, never the PDF, and the
  choice is remembered the next time you start.
- **Rename a sheet:** double-click it in the list (or right-click, **Rename**), for example to its
  drawing number. The name is used in the quantities and the CSV.
- **Name from title blocks** reads the sheet number (`E-101`, `A3.01`) from each sheet's title
  block and offers it as the sheet's name. It is a guess from the lettering at the edge of the
  sheet: untick or correct any that are wrong before choosing **Rename**.

### 2. Count a symbol

1. Choose **Pick symbol** and drag a tight box around one copy of the symbol.
2. It is counted on every sheet. The item appears on the right with its count by sheet.
3. Its name is ready to type in the list on the right: type it ("Duplex receptacle") and press
   Enter. To rename any item later, double-click it in the list. Pick its colour beside the name.

If copies are missed, raise **Tolerance**; if look-alikes are counted, lower it. Copies can be
limited to upright or 90° turns, and mirror images can be included. The item is counted again by
itself when you change any of these.

**Skip copies with more drawn inside** leaves out a busier symbol that contains the one you
picked, so a plain receptacle is not also counted where a GFCI one is drawn. A line running
through a symbol counts as extra linework too: raise the allowance if plain copies go missing.

Drawings added later are searched for every symbol and tag you are already counting. If a sheet
can't be searched (its PDF was moved, say), the status bar says how many sheets are **not** in
the count.

Only what the sheet shows is counted: linework on a layer the drawing has switched off, cropped
off the page, outside a clipping path, or drawn in white on white paper is left out.

**Symbols over a background.** Electrical and mechanical plans are usually drawn dark over the
architect's plan in light grey. Where the box you drag holds both, the grey is taken to be
background and left out of the symbol, so a fixture picked over a floor hatch or a desk is still
found where something else is behind it. Its copies are then looked for in the dark linework
only: a bit of the background that happens to look like it is not counted. A box with only grey
linework in it picks a symbol of the background (a door, a desk), counted in the grey linework.
"Light grey" is a neutral grey no darker than mid-grey; black, dark grey and colours are not
background.

**Find symbols for you.** **Find symbols…** looks through every sheet for shapes that repeat and
lists them with a small picture and a count. Tick the ones that are symbols and choose **Add as
counts**: each becomes a count item ("Symbol 1", "Symbol 2", …) with its count on every sheet,
ready to rename. It is a suggestion list: lettering drawn as lines and other repeated linework
can show up too, and a symbol that only appears once, or always with different lines attached, is
not offered. Pick those yourself.

The list is in this order: symbols drawn dark, most frequent first; then shapes that are solid
fill with no line in them (dots, arrowheads, the lettering of an engineer's seal); then what is
drawn in the light grey of a background (doors, furniture). Dashes of dashed lines are not
offered, and a symbol is put together from linework of its own kind, without the background it
is drawn over.

A copy that is part of a bigger found symbol (one winding of a transformer) belongs to the bigger
one, and the counts in the list change as you tick and untick to show that. Those copies are
added as removed marks, and copies that are drawn slightly differently on some sheets as added
marks, so **Count again** gives the same count later.

**Count text.** **Count text…** counts a tag written on the sheets, such as `LP-1` or `52`, on
every sheet, as a count item you can correct like any other. **Whole tags only** keeps `52` from
being counted inside `152`. It finds text the PDF holds as text; lettering a CAD program exported
as lines can't be found this way, nor text inside blocks.

Counted text is marked like a highlighter: a shaded box in the item's colour on the ink of the
tag itself. Each tag's letters are read from the PDF as they are drawn, so the box is as wide
and as tall as that tag, whatever the font says about its own size.

**Find tags for you.** **Find tags…** looks through every sheet for text that reads as a tag —
capitals with a number, such as `LP-1`, `EF3` or `P-101A`, written on its own or with a word or
two — and lists each with how often it is written. Tick the ones to count; each becomes a count
item like one made with Count text. The sheet's own number, ratings and sizes (`120V`, `20A`,
`2X4`) and what is only mentioned in notes are left out, and so are tags without a number
(`GFI`, `WP`): count those with Count text. It is a list of guesses to choose from.

**Tags on two lines.** Where a tag has a second line written under it, such as a light fixture's
type over its circuit (`P1` over `4`), Find tags lists the tag again with that line, as `P1 / 4`:
the `P1` fixtures on circuit 4, beside `P1` for all of them. These are listed unticked, since
they split a count that is already offered. In Count text, type the two lines with a slash
between them (`P1 / 4`). The highlight is one box around both lines. The second line must be a
single short word or number, directly under the first and in the same size of lettering; one
such tag drawn under another is read as two tags, and words evenly spaced in a column (a
schedule) are not read as tags.

**Show and hide.** The tick box at the start of each item shows or hides it on the sheets; **Hide
all** / **Show all** does every item. A hidden item is still counted and exported. Working on a
hidden item with a tool shows it again.

**The takeoff list.** The list on the right can be narrowed and laid out, which matters once
a job has dozens of items:

- **Filter:** type part of a name or a group in the box above the list. **All kinds** lists
  only counts, lengths, areas or volumes, and **On this sheet** only what has something counted
  or measured on the sheet on screen. **Clear** lists everything again.
- **Group:** give an item a group in its details (**Group**: "Lighting", "Power", "Fire
  alarm"), or right-click it and choose **Put in group**. Then choose **By group** above the
  list: each group is a heading with its number of items, the symbols counted under it, and a
  tick box that shows or hides the whole group on the sheets. **By kind** lists counts,
  lengths, areas and volumes under headings; **By sheet** lists each sheet with what is taken
  off on it and how much. Click a heading's arrow to fold it away.
- **Pop out** puts the list in a window of its own, to keep on a second screen while the
  sheet has the whole main window. **Dock**, or closing that window, puts it back.

Filtering and grouping only change what is listed: the quantities are the same. Groups, the
filter and the grouping are saved with the takeoff, so it opens listed as you left it (a
takeoff saved before this opens with the plain list). Changing the filter or the grouping is
not an edit: it makes no undo step and does not ask to be saved.

Where items are in groups, **Export CSV** writes the group as the first column of each table
(`group,item,type,…`), empty for an item in no group, so a spreadsheet can sort and subtotal
by it. With no groups the CSV is as before.

### 3. Correct the count by hand

Choose **Add / remove** with the count item selected:

- Click a **missed symbol** to add it. It is highlighted like the ones found for you: a box the
  size of the symbol, in the item's colour.
- Click a **highlight** to remove it from the count. The highlight disappears; click the same
  spot again to put it back.
- **Drag a highlight** to move it.

Corrections are kept when you press **Count again**. The item's table shows how many were found,
added and removed on each sheet.

**Where to count.** The **Regions** menu draws boxes that apply to every count on the sheet:

- **Don't count here:** drag a box around the symbol legend, or a detail drawn twice. Symbols
  found inside are left out: they lose their highlight, and the box is drawn as a red cloud
  marked "not counted", on the sheet and on the marked-up PDF.
- **Count only here:** drag a box around the part of the sheet to count. Symbols found outside
  every such box are left out.

Symbols you add by hand always count, wherever they are. To remove a region, click it with
**Select** and press Delete; what it left out is counted again.

**What is drawn twice.** Where two plans meet, both usually show the bay between them, and what
is in it would be counted on each. **Regions → Find what is drawn twice…** compares the sheets by
their column lines: it reads each sheet's grid bubbles (`A`, `B.1`, `7`), finds the sheets that
name the same grid lines, and offers the part between those lines, on the later sheet of each
pair, as a "Don't count here" box. Each offer says which grids bound it, which sheet also shows
it and how many counted symbols are inside; **Show** draws it on its sheet. Tick the ones to use
and choose **Leave out**. They become ordinary regions: click one and press Delete to count it
again.

It is a reading of the drawing for you to check, with these limits:

- Grid labels must be text in the PDF, in a circle at the end of a horizontal or vertical grid
  line. Labels drawn as linework, bubbles of another shape and grids at an angle are not read.
- Two sheets must share at least two grid lines each way, laid out alike. Their scales may
  differ.
- Sheets with exactly the same grid are offered unticked: they are usually another floor or
  another trade's plan of the same area, not a repeat. Give sheets a zone (section 6) to keep
  floors from being compared at all.
- The box takes out found symbols and tags. Runs, areas and marks added by hand are not changed.

### 4. Set the scale

Each sheet has its own scale. Either:

- type it in the toolbar (`1/8in=1ft`, `1"=20'`, `1:100`) and press **Set** or **Set all sheets**, or
- choose **Calibrate**, click the two ends of a known distance (a dimension or the scale bar),
  type its real length (`10ft`, `25'-6"`, `3m`) and choose this sheet, this PDF or every sheet.

Calibrating is the safer choice when a PDF may have been printed at a different size. A sheet
without a scale shows lengths as inches on the sheet and is left out of totals, with a warning.

Where the sheet has a scale written on it as text (`SCALE: 1/8" = 1'-0"`), a **Use …** button
beside the scale field sets it in one click. Check it is the scale of the drawing you are
measuring: a sheet can carry several, and a note says nothing about a PDF printed at another size.

### 5. Measure runs, areas and volumes

The **Measure** entry in the toolbar is a menu: **Line**, **Area**, **Volume** and **Cut-out**,
with **Polygon**, **Rectangle**, **Square** and **Circle** under the last three. Lines are covered first; areas and
volumes follow below.

Press **+ Length** for each size or type, type its name ("3/4 in EMT") and press Enter, then:

- **Measure:** you draw the run. Click along it; to finish, double-click, click the last point
  again, press Enter or choose **Finish**. Clicks snap to line ends, crossings and lines. The run is highlighted in the item's colour with its length as you
  draw. Backspace undoes a point, Esc cancels, Shift keeps lines square, Alt turns snapping off.
- **Trace run:** the program follows the run. Click a line to take the whole connected run it
  belongs to, or tick **Whole line style on the sheet** to take every line drawn the same way.
  It needs real lines in the PDF: where lines were turned into filled shapes (Word, Visio and
  "Print to PDF" output often are) there is nothing to follow, and the status bar says so. Use
  Measure there.
- **Select:** click a measured run and press Delete to remove it. Pointing at a run or a counted
  symbol shows what it is.

**Length to order.** A length item's details turn what was measured into what to order:

- **Multiply by:** how many times the run is pulled, such as 3 for three conductors in a conduit.
- **Drop / riser:** a length that is not on the plan (`8ft`), added a set number of times **per
  run** (2 is one at each end) and, if you choose a count item under **and one per**, once for
  each of its counted symbols.
- **Waste:** a percentage added last.

The measured length is still shown and exported as measured; **Length to order** is shown beside
it and is a row of its own in the CSV, with how it was worked out.

**Areas.** Press **+ Area** (or choose a shape under **Measure → Area**), then draw:

- **Polygon:** click the corners one after another. To finish, click the first corner again,
  double-click, press Enter or choose **Finish**. Backspace undoes a corner.
- **Rectangle:** click one corner, then the opposite corner, or drag between them.
- **Square:** click one corner, then click or drag to set its size.
- **Circle:** click the centre, then the edge.

The shape is shaded in the item's colour with its area; its size is shown as you draw. Clicks snap
to the drawing as for lines. An area item also reports its **perimeter**: the length of its
shapes' outlines.

**Cut-outs.** Choose a shape under **Measure → Cut-out** and draw it inside an area or volume: a
column, an opening, an island. Its area is taken off the shape it is drawn in. The perimeter stays
the outline's. A cut-out can't be edited afterwards; undo it, or delete the shape and draw again.

**Volumes.** Press **+ Volume** (or choose a shape under **Measure → Volume**) and draw the shape
the same way. You are then asked for its **height or depth** (`8ft`, `6in`, `2.5m`; a bare number
is in the reporting unit). The last value is offered again for the next one. Volume is the area
times that height or depth, in cubic units of the reporting unit (cu ft, not cubic yards).

With **Select**, click inside a shape to select it and press Delete to remove it. Rectangles and
squares follow the sheet's edges; they can't be rotated, and a shape can't be resized after it is
drawn (delete it and draw it again).

Each measurement can also have a name of its own ("Feeder to MCC-1"): type it beside the
measurement under **Measurements** in the right-hand panel. It is shown on the sheet with the
length, and named measurements are listed in a second table in the CSV.

### 6. Break quantities down by zone

A zone is a floor, a building, an area or a phase. Two ways to set one:

- **A whole sheet:** right-click the sheet, **Set zone…**, and type its name ("Level 2").
- **Part of a sheet:** **Regions → Zone…**, drag a box, and type its name ("Plant room"). What is
  inside the box is in that zone; the rest of the sheet keeps the sheet's zone.

Each item's details then show its quantity **By zone**, and the CSV has a third table by zone and
item. A counted symbol is in the zone its centre is in, an area where its middle is, and a run
where the middle of its length is: a run that crosses zones is not split. Zones are worked out
from where things are, so moving or deleting a zone box updates every quantity.

### 7. Take in a revision

When a revised drawing arrives, right-click the sheet and choose **Replace with revision…**, pick
the revised PDF and the page. Tick the box to do every sheet from the same PDF, page for page.

- Everything taken off the sheet stays where it is: your measurements, your added and removed
  marks, the scale, zones and regions.
- Symbols and text are counted again on the new drawing.
- **Show changes** draws what changed: added linework in green, removed in red, and an orange
  box around each change. The status bar says how many of your marks and measurements lie in a
  changed place, which are the ones to check.

Linework is compared by position, so a revision that was moved or rescaled on the sheet shows as
changed everywhere. Undo puts the earlier drawing back.

### 8. Save and export

- **Save** (Ctrl+S) writes the takeoff as a `.json` file. Keep it beside the drawings: they are
  then stored by relative path, so the folder can be moved or shared.
- **Open takeoff…** reopens it, or pass it on the command line: `estimate-app takeoff.json`.
- **Export CSV…** writes quantities by item and sheet, with totals, for a spreadsheet. Where items are
  in groups, each table has the group as its first column.
- **Export CSV ▸ For Accubid…** writes a flat list to import into Accubid: one row per item,
  or per item and zone where the takeoff has zones, with the columns `Item`, `Qty`, `Unit`,
  `Part`, `Location`, `Group` and `Note`. `Qty` is what is bought: the length to order where
  an item has conductors, drops or waste. `Part` is the **Code** you give an item in its
  details (its item number in your Accubid database), so a row can be matched to a database
  item; `Location` is the zone. Items with nothing taken off are left out, and `Note` says
  when runs or areas on a sheet without a scale are not in the quantity.
  Trimble publishes no fixed layout for this: Accubid's import asks which column is which, so
  choose them there once. The first five columns follow the Accubid template of the
  open-source [Trade BOM Normalizer](https://github.com/cincinnatus-management/trade-bom-normalizer).
  It has not been tried against Accubid itself.
- **Export marked PDF…** writes a copy of each drawing into a folder you choose, named
  `<drawing>-takeoff.pdf`, with every counted symbol boxed, every run and area drawn in its
  item's colour, and a legend of the quantities at the top left of each sheet. The original
  drawings are never changed. Hidden items are listed in the legend but not drawn.
- **Undo / Redo** (Ctrl+Z, Ctrl+Shift+Z) cover every edit, including values changed in the
  right-hand panel (a dragged value or a spell of typing is one step).

### 9. Have Claude work on the takeoff

**Claude** in the toolbar opens a panel that starts [Claude Code](https://claude.com/claude-code)
in a terminal window of its own, connected to the takeoff that is open. You type what you want
there; what Claude does appears on the sheets as it happens, is listed in the panel, and is
undone with Undo like anything else.

- **Open Claude** starts it for you to type to. The four buttons under it start it on a job:
  **Find symbols** (find the shapes that repeat, work out what each is, and add the real ones
  as named counts), **Measure conduit** (find how runs are drawn on the sheet on screen and
  measure them on the linework), **Set the scales** (from the scale note, or by calibrating on
  a scale bar or dimension) and **Mark outside the cut lines** (find match lines, borders,
  title blocks and legends, and put "Don't count here" regions over what is outside the plan).
- **Anything else you can do in the window**, Claude can do when asked: add drawings, name
  and colour items, count by hand (add, remove and move marks, or change how a symbol is
  matched), count tags, measure areas and volumes with cut-outs, set conductors, drops and
  waste on a length, name sheets from their title blocks, set zones, find what is drawn twice,
  take in a revision, undo, save, and write the CSV and the marked-up PDFs.
- **It reads the drawing, not just a picture of it.** Besides looking at a sheet, Claude can
  read what the PDF holds: the linework in a box point by point with its line styles, the
  symbol-sized shapes and how many are alike, blocks the CAD program kept (a block's
  placements are an exact count) and layers, every tag with where it is written, the column
  grid, what lies at a point, and what a symbol box would match before it is counted.
- **Estimates.** Claude reads the quantities exactly as Export CSV writes them, so it can build
  an estimate from them: give it your prices, or a price sheet, and say what you want back.
  Because it is an ordinary Claude Code session, your own skills and files work alongside the
  takeoff: a skill that fills in your estimate workbook can take its counts straight from it.
  Prices, labour units and markups are yours; Claude is told not to make them up.
- **Signing in** is Claude Code's own: the first time, it asks you to sign in with a Claude
  subscription or to use an API key (`ANTHROPIC_API_KEY`). StubUp never sees either.
- **Copy command** gives the command line, to run in a terminal of your own instead.

Claude Code must be installed and on the `PATH`. It is started in the takeoff's folder
once you have saved it in this session, otherwise in your home folder (never in a drawing's
folder, nor that of a takeoff you only opened, where a received bid package could carry
instructions of its own for Claude Code), with StubUp's tools allowed without asking, since each can be
undone; anything else it wants to do, it asks you in its window as usual. The tools only work
while StubUp is open.

**From any Claude Code session.** **Connect Claude Code** in the panel adds StubUp's tools to
Claude Code for good (it runs `claude mcp add --scope user stubup -- <estimate-app>
--mcp-bridge`). Every session you start afterwards, in any folder, has them, and they work
whenever StubUp is open: a running StubUp leaves a note of how to reach it in
`~/.stubup/mcp.json`, readable by you only. With StubUp closed the tools are still listed and
answer that it is not open. Do it again if you move StubUp to another folder. The first time
Claude uses a tool in such a session it asks your permission.

**Skills.** The repository is also a Claude Code plugin with skills for the work an estimator
does with a takeoff. In Claude Code:

```
/plugin marketplace add thescruggs/estimatePdf
/plugin install stubup@stubup
```

| Skill | Does |
|---|---|
| `/stubup:takeoff` | A drawing set from start to finish: sheets, scales, what is not plan, symbols, runs. |
| `/stubup:count-check` | Goes over the counts sheet by sheet and corrects them by hand. |
| `/stubup:conduit-runs` | Conduit and wire by size, with conductors, drops and waste. |
| `/stubup:estimate` | Prices the quantities into an estimate from your prices. |
| `/stubup:bid-package` | Writes the quantities, the marked-up drawings and a scope sheet. |
| `/stubup:revision` | Takes in revised drawings and reports what changed in the quantities. |

They are plain text in [`plugin/skills`](plugin/skills): change them to how you work. The
skills need the tools, so do **Connect Claude Code** first.

**What is sent.** To look at a sheet Claude is sent a picture of it, its text, or a list of its
lines, and those go to Anthropic under your own account's terms. Nothing is sent until you
start Claude and ask for something. Don't use it on drawings you may not share.

**Check the result.** Claude reads positions from pictures and lists of lines, and can name a
symbol wrongly, take a detail's scale for the plan's, or follow a wall instead of a conduit.
It is told to say what it was unsure of. Look at what it marked before pricing from it.

### Keyboard shortcuts

Single keys work when no text field has the cursor. These are the keys to begin with; any of
them can be changed.

**Changing the keys.** Choose **Settings** in the toolbar. Each thing done from the keyboard has
room for two keys: click one, then press the key to use instead (with Ctrl, Shift or Alt held if
you like). Backspace takes the key away and Esc leaves it as it was. A key does one thing only,
so giving it to something else takes it from what had it, and the window says so. The four
things that last while a key is held (magnify, pan, square lines, no snapping) take Shift, Ctrl
or Alt on its own, or any other single key; two of them may share a modifier, as magnifying and
square lines share Shift to begin with. Enter, Backspace, Esc, Delete and Tab keep their jobs
and cannot be given another. **Usual keys** sets everything back. Your keys are remembered the
next time you start.

| Key | Does |
|---|---|
| `V` | Select |
| `P` | Pick symbol |
| `C` | Add / remove counted symbols |
| `L` | Measure a line |
| `A` / `O` / `X` | Measure an area / a volume / a cut-out, with the shape used last |
| `T` | Trace run |
| `K` | Calibrate the scale |
| `R` | Regions, the kind used last |
| `F` or `0` | Fit the sheet |
| `+` / `-` | Zoom in and out |
| `Page Down` / `Page Up` | Next and previous sheet |
| `D` | Dark sheet |
| `H` | Hide or show the selected item |
| `Space` + drag | Pan |
| Hold `Shift` | Magnify what is under the pointer; scroll to magnify more or less |
| `Enter` | Finish a run or polygon |
| `Backspace` | Undo the last point |
| `Esc` | Cancel what is being drawn, then deselect, then back to Select |
| `Shift` / `Alt` | Keep lines square / turn snapping off while measuring |
| `Delete` | Remove the selected measurement or region |
| `Ctrl+S`, `Ctrl+Z`, `Ctrl+Shift+Z` | Save, undo, redo |

A tool key does nothing while a run, polygon or calibration is half drawn, so a stray key can't
throw the points away: finish with Enter or cancel with Esc first.

## iPad

An iPad version is being built as a separate app, `stubup-ipad`: touch and Apple Pencil, a
magnifier under a resting touch, files in the app's own folder, and the takeoff saved by
itself. It is built and signed by the "iPad build" workflow, runs in the Simulator there, and
goes to TestFlight. What only a real device shows is still to be checked. What it does, how to
try it in a desktop window, and how to build it on a Mac are in
[apps/stubup-ipad/README.md](apps/stubup-ipad/README.md).

## Command line

`estimate` (`estimate.exe` on Windows) runs the engine without the window. It is useful for
checking what a drawing set is made of before taking it off.

```sh
# What is each page made of? Vector or scan, line styles, layers, repeated blocks.
estimate inspect --styles drawings/*.pdf

# The column lines read from each page, and the parts two pages both show.
estimate grids drawings/*.pdf

# What Find symbols and Find tags would offer, to check them on a drawing set.
estimate symbols drawings/*.pdf
estimate tags drawings/*.pdf
estimate tags --lines drawings/E-101.pdf      # every line of text as read, with its box

# The quantities of a takeoff saved by the viewer.
estimate report takeoff.json
estimate report takeoff.json --csv quantities.csv
estimate report takeoff.json --accubid accubid.csv   # a flat list for Accubid to import

# Count a symbol. The region is the symbol's box on --page of the first file (or --from).
estimate count drawings/*.pdf --page 2 --region 350,257,376,284 --name relay \
    --csv out/relay.csv --svg-dir out/overlays

# Length of every line style on every sheet, at a scale.
estimate length drawings/*.pdf --scale '1/8in=1ft' --csv out/lengths.csv

# Length of everything drawn like the line under a point, or of just that connected run.
estimate length drawings/E-101.pdf --scale '1/8in=1ft' --pick 412,300 --mode run
```

Coordinates are **display points**: 1/72 inch, origin at the top-left of the page as shown, y
down. The viewer's status bar shows the pointer position in inches (multiply by 72).
`--svg-dir` writes what the engine saw with the hits boxed and numbered; open it beside the PDF
to check a count. Run `estimate <command> --help` for every option.

## Build from source

You need [Rust](https://rustup.rs) 1.90 or newer. PDF parsing and page display come from
[PdfCraft](https://github.com/storytold/pdfcraft), used as path dependencies on a checkout at
`../storytold/pdfcraft` relative to this repository, so clone both like this:

```sh
mkdir takeoff-src && cd takeoff-src
git clone https://github.com/thescruggs/estimatePdf
git clone https://github.com/thescruggs/pdfcraft storytold/pdfcraft
cd estimatePdf
cargo test                 # synthetic drawings only; needs no sample files
cargo build --release      # target/release/estimate-app and target/release/estimate
```

Last built against PdfCraft commit `83ba137` (branch `fix/to-unicode-unspaced-hex`). The renderer needs PdfCraft's patched PDF
libraries, so the workspace `Cargo.toml` repeats its `[patch.crates-io]` entries.

Release archives:

```sh
# Windows, cross-compiled from Linux (needs mingw-w64 and the Rust target)
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu

# Linux, built in Debian 12 so the binary runs on older distributions (run from takeoff-src/)
docker run --rm -v "$PWD":/w -w /w/estimatePdf rust:bookworm cargo build --release --locked

# macOS, on a Mac (Command Line Tools are enough): target/mac/StubUp-<version>-macos-universal.dmg
apps/estimate-app/macos/build.sh
```

The Mac script signs for the Mac it runs on only, unless `STUBUP_IDENTITY` names a "Developer ID
Application" certificate; it also has Apple notarize the build when `STUBUP_NOTARY_PROFILE`, or
`STUBUP_ASC_KEY`, `STUBUP_ASC_KEY_ID` and `STUBUP_ASC_ISSUER`, are set (see the top of the
script). The "Mac build" workflow (`.github/workflows/mac.yml`, started by hand) does the same.
Its `.dmg` holds the app, both programs and the licence files, and `target/mac/SHA256SUMS` has its
checksum line for the release's `SHA256SUMS`.

An archive holds the two programs, a quick-start text, and a `licenses` folder: this
repository's `licenses/` plus `LICENSE-MIT` and `LICENSE-APACHE`. When dependencies change,
bring `licenses/THIRD-PARTY-CRATES.txt` and the notice up to date before packaging.

## Layout

| Path | What |
|---|---|
| `crates/takeoff` | The engine. No UI. Page → styled segments and text, symbol matching, run lengths, scales, zones, revision compare, PDF markup, SVG overlay. |
| `apps/estimate-app` | `estimate-app`, the takeoff viewer: count, correct by hand, set scales, measure. `src/ai.rs` serves the takeoff to Claude Code as MCP tools; `src/ai_tools.rs`, `src/ai_read.rs` and `src/ai_job.rs` are the tools. |
| `apps/estimate-cli` | `estimate`, a command line over the engine, for testing on real drawings. |
| `apps/stubup-ipad` | StubUp for iPad: the same window set up for touch and Apple Pencil, with its files in its own folder. It runs in the Simulator and goes to TestFlight; see its [README](apps/stubup-ipad/README.md). |
| `plugin/` | The Claude Code plugin: skills for takeoffs and estimates. `.claude-plugin/marketplace.json` lets Claude Code install it from this repository. |
| `samples/` | Drawings to test with. Git-ignored: work sets are confidential and web samples aren't ours to redistribute. |

## How it works

**Extraction** interprets each page's content stream (paths, transforms, colour, line width, dash,
ExtGState, nested Form XObjects, optional-content layers) into segments, each with a *style*:
paint, colour, width, dash and layer. Curves become a fixed number of chords.

**Symbol counting** takes the segments inside the picked region as a template. A few distinctive
template segments (the ones whose lengths are rarest on the page) are laid over every page segment
of the same length; each placement fixes a rotation and position, is slid onto the nearby ink, and
the rest of the template is then checked point by point against the page's linework. It does not
depend on how the exporter grouped lines into paths. "The same length" is within a twentieth of
the line's length, so a symbol drawn with short strokes (the chords of a circle) is not tried on
every short line of a busy sheet; a line drawn twice is looked at once; and a symbol that looks
the same turned (a circle, a square) is one copy, reported upright. Command-line options: `--rotation any|right|none`,
`--mirror`, `--min-score` (how much of the symbol must be there), `--tolerance`,
`--max-clutter` (reject a hit that has other linework inside it, to tell a bare symbol from a
busier one that contains it), `--strokes-only`.

**Lengths** are summed per style, counting a line drawn twice once, and converted with the sheet
scale. A picked run follows touching ends and tees but not crossings.

## Known limits

- **Clipping is by box.** Linework hidden by a clipping path is left out when it lies wholly
  outside the box around that path; a line that crosses the edge is taken whole, and a clip
  that is not a rectangle hides a little less here than on the sheet. White linework is treated
  as invisible unless the sheet has a dark background. Linework hidden *behind* a filled shape
  is still seen.
- **Symbol size must match.** A copy drawn 5% smaller is not found. CAD blocks are normally
  identical; hand-sized shapes (Word/Visio diagrams) are not. Scale-tolerant matching is next.
- **Lines converted to filled outlines** (e.g. "Microsoft: Print To PDF") still count as symbols,
  but have no stroke to measure: lengths need a centreline step that doesn't exist yet.
- **Dashed lines exploded into separate dashes** measure as ink, not as the run. Needs collinear
  gap bridging. (Lines drawn over one another along the same line are measured once.)
- **Shapes can't be edited after they are drawn**: no moving a corner, no rotated rectangles
  (use a polygon), and a cut-out is only checked to start inside its area, not to stay inside it.
- **Text is read from the page's own text only.** Lettering exported as linework, and text inside
  blocks, is not seen by Count text, sheet naming or the scale note. Reading text also re-reads
  each page, which has not been timed on very large sheets.
- **A tag's box is its ink only where the letters have outlines.** Lettering in a Type 3 font,
  or that the two readers of the page read differently, falls back to a box worked out from the
  font's stated size, which can be too long or sit off the letters.
- **Find tags is a heuristic.** It goes by how a word is written, not by what it is: a grid
  reference or a detail number that reads like a tag is offered too, and a tag written in lower
  case or without a number is not. At most 300 are offered, the most frequent.
- **Sheet numbers and scale notes are guesses** from the lettering, offered for you to confirm.
- **Revision compare is by position.** It has only been tried on small test drawings; a re-export
  that shifts or redraws everything slightly will show as all changed.
- **A run is in one zone**, the one the middle of its length is in.
- **The marked-up PDF's legend sits at the top left** and can cover part of the drawing there.
- **One scale per sheet** in the viewer (one per command in the CLI). A detail drawn at another
  scale on the same sheet needs per-area scales.
- **Find symbols is a heuristic.** It looks for small connected shapes (up to about 1.3 in on the
  sheet, lines up to about 0.7 in) that repeat, and offers at most 60. It has been tried on one
  set of lighting plans exported from Revit; expect it to need tuning on other drawing sets.
- **Background is told by its colour.** A symbol is separated from the background behind it
  only where the background is a light neutral grey and the symbol is not. Where both are drawn
  black, what is inside the box you drag is all taken as the symbol, as before.
- **A legend's symbol is often not the plan's.** Fixtures drawn to scale on a plan are a
  different size in a not-to-scale legend, so a symbol picked on the legend sheet is not found
  on the plans. Pick it on a plan.
- **Marks added by hand are not matched to linework.** They are counted where you put them.
- **Whole PDFs are held in memory** while open. A zoomed-in sheet is drawn from sharp tiles
  that are kept while you pan (up to about 250 MB of them); very large sets and extreme zoom on
  E-size sheets are untested.
- **Drops and risers are allowances you type**, per run or per counted symbol, not read from
  the drawing.
- **Conduit size from text tags** (`3/4"C`) is not read; sizes are told apart by style or layer.
- **Scans**: symbols are not found automatically; calibrate and measure by hand.
- **Claude works from pictures and lists of lines.** Where it places a mark, a run or a region
  by eye it can be off by a symbol's width; it is given exact line ends and text boxes to work
  from, and snapping, but check what it marked. Regions are boxes, so a match line at an
  angle or a stepped one is covered by several. It cannot pan, zoom or switch tools in the
  window, only choose the sheet on screen. Files it reads and writes must be given as full
  paths. Opening the terminal window has been tried on Linux only; on Windows and macOS use
  **Copy command** if it does not open.
- **One StubUp at a time for Claude.** With two StubUp windows open, a Claude Code session
  you started yourself reaches the one opened last. A session started with **Open Claude**
  always reaches the window it was started from.
- **Windows build** is cross-compiled and has had little testing on real Windows machines.

## Next

1. Run the viewer and `inspect` on a real work set: do layers survive, are symbols kept as blocks, how are sizes shown?
2. Scale-tolerant matching, dash bridging, centrelines for outlined lines.
3. Per-area scales, fittings counted from a run's corners, pricing and labour per item.
4. Move the takeoff panel into the PdfCraft fork if its other tools (markup, compare) are wanted alongside.

## License and credits

StubUp is dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

It is built on [PdfCraft](https://github.com/storytold/pdfcraft) (MIT or Apache-2.0) and other
open-source libraries, and its programs contain a few fonts and data files under their own open
licences. [`licenses/NOTICE`](licenses/NOTICE) lists them; the licence texts are in
[`licenses/`](licenses), and every Rust library built in is listed in
[`licenses/THIRD-PARTY-CRATES.txt`](licenses/THIRD-PARTY-CRATES.txt). Each release archive
carries the same folder. StubUp does not use the ArtCraft name or logos, which are trademarks.

The Measured Run icon, wordmark and plan artwork are in
[`docs/brand/measured-run/`](docs/brand/measured-run/README.md).

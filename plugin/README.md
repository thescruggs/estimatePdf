# StubUp skills for Claude Code

Skills that have Claude do quantity takeoffs and estimates in
[StubUp](https://github.com/thescruggs/estimatePdf), the takeoff program in this repository.

## Install

1. **Get StubUp** (0.1.0-alpha.10 or later) from the
   [Releases page](https://github.com/thescruggs/estimatePdf/releases) and start it.
2. **Connect it to Claude Code.** In StubUp choose **Claude** in the toolbar, then **Connect
   Claude Code**. This registers StubUp's tools with Claude Code once (it runs
   `claude mcp add --scope user stubup -- <path to estimate-app> --mcp-bridge`). Do it again
   if you move StubUp to another folder.
3. **Install the skills.** In Claude Code:

   ```
   /plugin marketplace add thescruggs/estimatePdf
   /plugin install stubup@stubup
   ```

Start a new Claude Code session afterwards. The tools work whenever StubUp is open; the first
time Claude uses one it asks your permission, and you can choose to always allow StubUp's.

## Skills

| Skill | Use it to |
|---|---|
| `/stubup:takeoff` | Take off a drawing set from start to finish: sheets, scales, what is not plan, symbols, runs. |
| `/stubup:count-check` | Go over the counts sheet by sheet and correct them by hand. |
| `/stubup:conduit-runs` | Measure conduit and wire by size, with conductors, drops and waste. |
| `/stubup:estimate` | Price the quantities into an estimate from your prices. |
| `/stubup:bid-package` | Write the quantities, the marked-up drawings and a scope sheet for the bid file. |
| `/stubup:revision` | Take in revised drawings and report what changed in the quantities. |

Claude also uses them by itself when what you ask for matches.

## What to know

- Pictures, text and linework of the sheets Claude looks at are sent to Anthropic under your
  own account. Don't use it on drawings you may not share.
- Everything Claude changes in the takeoff appears in StubUp's window, is listed in its
  **Claude** panel, and is undone with Undo.
- The skills never make up prices, labour units or markups. Give them yours.
- Check the result. A takeoff is priced from these quantities.

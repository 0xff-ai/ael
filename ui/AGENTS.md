# UI design and layout rules

Rules for all work under `ui/`. They add to the workspace rules in `../AGENTS.md`.

## Copy and chrome

1. **No explanatory text in UI chrome.** Do not add helper subtitles, onboarding prose, a description of what a panel does, CLI command hints, or keyboard hint captions. A line such as "What an agent is told before it edits a file" does not belong. Show the domain data, short structural labels, and controls.
2. **No inventory counts in UI chrome.** Do not show entity totals, per-kind or per-layer counts in the navigator, or counts of folded fields: "33 entities", `Intent 12`, `CODE 4`, "3 more fields". Show a number only when it is a measurement or a verdict, such as a token budget, a coverage ratio, or a count of check findings above zero.

## Narrow viewports

3. **No two-column label and value tables in a narrow container.** `Row`, `NamedRows` and `Lane` put the label above the value when their container is narrower than 480px. Give any new label and value layout the same behavior, so that a fixed left gutter never takes reading width.
4. **Keep wrapped chip rows tight on touch devices.** Use `gap-y-1.5` to `gap-y-2` between wrapped rows of chips, and do not widen it for coarse pointers. The rows should read as one block.
5. **Respect narrow-screen geometry.** The document must not scroll horizontally at 360px. Wrap long paths and symbols at segment boundaries (`::`, `/`, `_`). Hide the pointer-only minimap inside touch drawers. Give every modal and drawer a visible close control.

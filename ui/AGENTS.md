# UI rules

Rules for all work under `ui/`. They add to the workspace rules in `../AGENTS.md`.

## Copy and chrome

1. **No explanatory text in UI chrome.** Do not add helper subtitles, onboarding prose, a description of what a panel does, CLI command hints, or keyboard hint captions. A line such as "What an agent is told before it edits a file" does not belong. Show the domain data, short structural labels, and controls.
2. **No inventory counts in UI chrome.** Do not show entity totals, per-kind or per-layer counts in the navigator, or counts of folded fields: "33 entities", `Intent 12`, `CODE 4`, "3 more fields". Show a number only when it is a measurement or a verdict, such as a token budget, a coverage ratio, or a count of check findings above zero.

## Narrow viewports

3. **No two-column label and value tables in a narrow container.** `Row`, `NamedRows` and `Lane` put the label above the value when their container is narrower than 480px. Give any new label and value layout the same behavior, so that a fixed left gutter never takes reading width.
4. **Keep wrapped chip rows tight on touch devices.** Use `gap-y-1.5` to `gap-y-2` between wrapped rows of chips, and do not widen it for coarse pointers. The rows should read as one block.
5. **Respect narrow-screen geometry.** The document must not scroll horizontally at 360px. Wrap long paths and symbols at segment boundaries (`::`, `/`, `_`). Hide the pointer-only minimap inside touch drawers. Give every modal and drawer a visible close control.

## Code

6. **Name a variable after what it holds.** `edge` and `componentKey`, not `e` and `k`, except in a one-line callback.
7. **Choose the branching form by what decides the result.** One value: a lookup table. Several conditions or a tagged union: `match` from `ts-pattern`. Missing data: an early return. Do not write a chain of `if` statements that each return a value, or a nested ternary.
8. **Keep `useMemo` and `memo` for values computed over the graph.** React Compiler memoizes most components, but it silently stops caching a value when a hook call sits between it and a value it depends on.

## Tests

9. **Test behavior, not copy or styling.** Rewording a label or changing a class must not fail a test. Find an element by role and accessible name, or by test ID, and assert its state. `scripts/check-test-copy.ts` rejects a test that expects text found in the UI source.
10. **Put a test in the cheapest project that can run it.** Pure functions: `*.test.ts`. Code that needs reports from the engine: `*.live.test.ts`. One component: `*.browser.test.tsx`, with `renderInWorkspace`. A journey across pages: `e2e/`.
11. **Make a failure name the cause.** Narrow with `expect.assert(value !== undefined, 'what should exist')`, use `expect(set).toContain(key)`, and compare the items that break a rule with `[]` instead of asserting `every(...)` or a boolean in a loop. In a browser test, `toHaveTextContent` compares the whole text and `toMatchTextContent` a part of it.

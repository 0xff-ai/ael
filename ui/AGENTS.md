# UI rules

Rules for all work under `ui/`. They add to the workspace rules in `../AGENTS.md`.

## Copy and chrome

1. **No explanatory text in UI chrome.** Do not add helper subtitles, onboarding prose, a description of what a panel does, CLI command hints, or keyboard hint captions. A line such as "What an agent is told before it edits a file" does not belong. Show the domain data, short structural labels, and controls.
2. **No inventory counts in UI chrome.** Do not show entity totals, per-kind or per-layer counts in the navigator, or counts of folded fields: "33 entities", `Intent 12`, `CODE 4`, "3 more fields". Show a number only when it is a measurement or a verdict, such as a token budget, a coverage ratio, or a count of check findings above zero.

## Type

3. **Set type with a role.** Every size, face, line height and tracking comes from a `t-*` role in `src/theme/type.css`. Do not write `text-[13px]`, `font-mono`, `leading-5` or an inline `fontSize`: `scripts/lint/type-roles.grit` rejects them, without exceptions. Add `tabular-nums` where numbers line up or change in place.

   | Role | Use |
   |---|---|
   | `t-title`, `t-subtitle`, `t-item` | The title of a page, of a section or pane, of a document entry |
   | `t-title-mono`, `t-subtitle-mono`, `t-item-mono` | The same titles when they hold a path, a symbol or a command |
   | `t-body`, `t-strong` | Running text, including an entity's statement; a name or emphasis in it |
   | `t-label`, `t-section`, `t-note` | A field label or control; a section or panel label; a kind, count or key hint |
   | `t-mono`, `t-mono-s`, `t-code` | Code and identifiers; line numbers, paths and stamps; code inside a sentence |
   | `t-wordmark`, `t-input` | The product's name; a text field |

   `row-code` and `row-map` set only a line height, for text on a fixed row.
4. **Use serif for titles, mono for text someone would copy exactly, and sans for the rest.**
5. **Do not add a role to fix one screen.** Use the nearest one. A new role needs a use that recurs, and review by the owner of `src/theme/`.

## Narrow viewports

6. **No two-column label and value tables in a narrow container.** `Row`, `NamedRows` and `Lane` put the label above the value when their container is narrower than 480px. Give any new label and value layout the same behavior, so that a fixed left gutter never takes reading width.
7. **Keep wrapped chip rows tight on touch devices.** Use `gap-y-1.5` to `gap-y-2` between wrapped rows of chips, and do not widen it for coarse pointers. The rows should read as one block.
8. **Respect narrow-screen geometry.** The document must not scroll horizontally at 360px. Wrap long paths and symbols at segment boundaries (`::`, `/`, `_`). Hide the pointer-only minimap inside touch drawers. Give every modal and drawer a visible close control.

## Code

9. **Name a variable after what it holds.** `edge` and `componentKey`, not `e` and `k`, except in a one-line callback.
10. **Choose the branching form by what decides the result.** One value: a lookup table. Several conditions or a tagged union: `match` from `ts-pattern`. Missing data: an early return. Do not write a chain of `if` statements that each return a value, or a nested ternary.
11. **Keep `useMemo` and `memo` for values computed over the graph.** React Compiler memoizes most components, but it silently stops caching a value when a hook call sits between it and a value it depends on.

## Tests

12. **Test behavior, not copy or styling.** Rewording a label or changing a class must not fail a test. Find an element by role and accessible name, or by test ID, and assert its state. `scripts/check-test-copy.ts` rejects a test that expects text found in the UI source.
13. **Put a test in the cheapest project that can run it.** Pure functions: `*.test.ts`. Code that needs reports from the engine: `*.live.test.ts`. One component: `*.browser.test.tsx`, with `renderInWorkspace`. A journey across pages: `e2e/`.
14. **Make a failure name the cause.** Narrow with `expect.assert(value !== undefined, 'what should exist')`, use `expect(set).toContain(key)`, and compare the items that break a rule with `[]` instead of asserting `every(...)` or a boolean in a loop. In a browser test, `toHaveTextContent` compares the whole text and `toMatchTextContent` a part of it.

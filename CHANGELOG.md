<!--
Editor notes — how to write in this file (invisible when rendered):

- Format: Keep a Changelog + Semantic Versioning. Newest release first;
  work in progress under [Unreleased] at the top. On release, rename
  [Unreleased] to [<version>] - <date>, leave an empty [Unreleased] above
  it, and update the compare links at the bottom. The version must match
  Cargo.toml's workspace version (the release workflow rejects a mismatch).
- User-facing: say what changed for the reader — what they can now do, or
  what now works — not how it was built. Name the command or surface
  (ael check, ael diff, the Workbench) when it helps; leave out crate and
  library names, type refactors, and layout internals, unless the point
  is the visible effect (e.g. "starts faster").
- Concise: one bullet per change, one or two lines. Fold related commits
  and PRs into a single entry. Omit internal churn (test refactors, CI
  upkeep, docs wording) unless it changes what users can do. Group under
  Added / Changed / Fixed, omitting empty groups.
- Linked: link the PR an entry comes from; where there is no PR, link the
  commit instead (short hash as link text). Link issues fixed.
- Credit reporters: end the file with a footnote thanking the GitHub users
  who reported the issues behind the release's fixes, by linked username
  with a link to each issue. Verify the reporter from the issue itself,
  not from the fixing PR.
-->

# Changelog

Notable changes to AEL, following [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- Rust callers of `ael-engine` now consume typed reports directly. The CLI and daemon
  format those reports as text and Markdown, including pull request comments.
- **Breaking** — Removed `--max-tokens`, the HTTP `max_tokens` parameter and Rust `TokenBudget`.
  `ael inspect` defaults to full context. Use `--scope essential` for roots, direct invariants,
  constraints and root decisions. Workbench offers the same two scopes in Agent Spotlight.
- Moved the four guides into [handbook/](handbook/) and unified `ael doc` inside the CLI.
- Use `ael skill` to list, read, install, or remove `ael-init`, `ael-edit`, and `ael-code`.
  `ael hook` leaves skills alone. Use `ael skill show init|edit|code` in place of `ael doc skill`.

## [0.2.0] - 2026-12-11

### Added

- Go and Python projects are now first-class: their imports, symbols, and
  tests are understood by `ael check` and `ael scan`
  ([#11](https://github.com/0xff-ai/ael/pull/11)).
- Repositories using SHA-256 Git hashes can be opened and checked like any
  other repository ([#22](https://github.com/0xff-ai/ael/pull/22)).
- `ael diff` warns you when a change weakens coverage — new `[ael] ignore`
  patterns or narrower `impl.owns` globs — instead of letting it pass
  silently ([#14](https://github.com/0xff-ai/ael/pull/14)).
- Release downloads now include `ael-wasm.wasm`, so the hosted Workbench
  runs the same compiler build as your CLI ([cf19e2e](https://github.com/0xff-ai/ael/commit/cf19e2e235624cf08da90563371f0573a70ea654)).
- The Workbench opens straight onto the System Map, the fastest way to get
  your bearings in a repository ([201f971](https://github.com/0xff-ai/ael/commit/201f9718a866a92ba76ae2380556eb32cddd74c8)).

### Changed

- CLI and Workbench now share one consistent model of your repository, so
  the map, reports, and checks agree with each other
  ([#15](https://github.com/0xff-ai/ael/pull/15)).
- The Workbench starts faster and draws the System Map sooner
  ([048547a](https://github.com/0xff-ai/ael/commit/048547a289bd51fa956267ead20c9cd92b95477a),
  [86c0f74](https://github.com/0xff-ai/ael/commit/86c0f74581d06d8ad4ff9c87ca65ff9c9744daa7)).

### Fixed

- In TypeScript monorepos, imports between your own packages now resolve
  even before dependencies are installed
  ([#14](https://github.com/0xff-ai/ael/pull/14)).
- Workbench maps now show cyclic and self-referencing components correctly
  instead of dropping or clipping them
  ([#18](https://github.com/0xff-ai/ael/pull/18)).

## [0.1.0] - 2026-12-10

### Added

- First release of AEL: check that your code still matches your
  repository's intent, architecture, behaviour, and reasoning, and browse
  it all in the Workbench.

---

*Thanks to [@Nitewriter](https://github.com/Nitewriter) for reporting
[#12](https://github.com/0xff-ai/ael/issues/12) and
[#13](https://github.com/0xff-ai/ael/issues/13), and to
[@ikyyyhashmap](https://github.com/ikyyyhashmap) for reporting
[#20](https://github.com/0xff-ai/ael/issues/20) — the issues behind this
release's fixes.*

[Unreleased]: https://github.com/0xff-ai/ael/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/0xff-ai/ael/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/0xff-ai/ael/compare/v0.1.0-rc.1...v0.1.0

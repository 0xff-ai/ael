---
name: ael
description: Use when working in a repository with an `.ael/` spec, authoring one for an existing codebase, or starting a spec-first project.
---

- **Steady state (`.ael/` is committed):** Orient with `ael map`. Before editing a file, run `ael contract <file>` and obey its boundaries, locked symbols, and verifiers (`ael inspect <id>`, `ael history <id>`). Run `ael check` after editing. If the user asks you to change a committed `.ael/` and hooks block with `model/readonly-spec`, stop and ask them to restart the session with `AEL_ARCHITECT=1` (or to accept the change with `git -c ael.architect=true commit`). Never pass `ael check --yes` yourself.
- **Existing code:** Read `ael doc onboarding authoring`. Check intent with bounded `ael scan`, run `ael init` if needed, draft ownership and iterate with `ael reconcile`. Require evidence of intent for `forbids`.
- **New project:** Run `ael init` if needed. Follow `ael doc authoring`, declare boundaries before code and add `impl.Bind` as code lands.

**Drafting:** State each risky guarantee once. Check postconditions against settings, failures and early returns. If the assertion could pass while the claim fails, omit `verified_by` and report the gap. Limit test `purpose` to directly asserted observations.

Address all `ael check --depth` advisories (`.depth` in `--json`). Never expand ignores to silence coverage gaps. Review `ael contract <file>`, lock reviewed bindings with `ael lock`, then run `ael check --strict --depth`. Resolved anchors do not prove tests passed.

Use `ael doc` for the offline reference.

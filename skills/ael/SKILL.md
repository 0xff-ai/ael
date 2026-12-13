---
name: ael
description: Use when working in a repository with an `.ael/` spec, authoring one for an existing codebase, or starting a spec-first project.
---

- **Steady state (`.ael/` is committed):** Orient with `ael map`. Before editing a file, run `ael contract <file>` and obey its boundaries, locked symbols, and verifiers (`ael inspect <id>`, `ael history <id>`). Run `ael check` after editing. If the user asks you to change a committed `.ael/` and hooks block with `model/readonly-spec`, stop and ask them to restart the session with `AEL_ARCHITECT=1` (or to accept the change with `git -c ael.architect=true commit`). Never pass `ael check --yes` yourself.
- **Existing code:** Read `ael doc onboarding authoring`. Form a hypothesis from intent, check it with bounded `ael scan`, run `ael init` if needed, draft ownership and iterate with `ael reconcile`. Require evidence of intent for `forbids`.
- **New project:** Run `ael init` if needed. Follow `ael doc authoring`, declare boundaries before code and add `impl.Bind` as code lands.

**While drafting**, choose a costly failure. State the observable guarantee once. Look for settings, exceptions and failure paths that break it. Omit redundant fields. Read the assertion that would fail before binding a test. Report gaps honestly.

Run `ael check --depth` during drafting. Review risky files with `ael contract <file>`, lock reviewed bindings with `ael lock`, then run `ael check --strict --depth`. Resolved anchors do not prove tests passed.

Use `ael doc` for the offline reference.

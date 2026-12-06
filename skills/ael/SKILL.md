---
name: ael
description: Load in any repository that has an `.ael/` directory, before reading, editing, or reviewing its code or its spec. Routes each job to the `ael` command that prints the facts.
---

This repository declares its architecture in `.ael/`. The `ael` commands print what applies; this skill only says which one to run.

- To orient, run `ael map`.
- Before editing a file, run `ael contract <file>` and follow it.
- After editing, run `ael check` and fix what it reports.
- To set up or change the spec, read `ael doc authoring` and `ael doc workflow`.
- For anything else, run `ael doc`.

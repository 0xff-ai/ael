# Workbench

`ael serve` runs the local AEL Workbench web UI to inspect the system map, forbidden boundaries, health checks, diffs, and `.ael/` source files side by side.

## Starting the Workbench

```sh
ael serve
```

Pass `--port <PORT>` to pick a port or `--host <HOST>` to bind an address. By default `ael serve` binds localhost only and rejects untrusted `Host` headers (`invariant.read_only_http`).

## Read-only guarantee

Workbench HTTP endpoints are strictly read-only. They never invoke local control operations, mutate `.ael/`, or read files outside the active workspace.

## Headless equivalents for agents

Coding agents do not need the browser UI. Every view has a fast CLI and `--json` equivalent:

- System map: `ael map` / `ael map --json`
- Entity details and anchors: `ael inspect <id>` / `ael inspect --all --json`
- File edit contract: `ael contract <file>` / `ael contract <file> --json`
- Revision diff: `ael diff --base <rev>` / `ael diff --json`
- Audit and health signals: `ael vet` / `ael vet --json`
- JSON Schemas for all `--json` and HTTP API responses: `ael dev json-schema --list`

# KCL and syntax

AEL specifications live under `.ael/` as typed KCL files. Every `.k` file compiles offline via the embedded KCL compiler with zero network access.

## Module layering

Layers import strictly downward:

- `ael.base`: shared fields (`Documented`, `Entity`), typed refs, `ConfigGate`, `Bound`.
- `ael`: the 13 core kinds across Intent, Architecture, Behavior, and Reasoning (`import ael`).
- `ael.ref`: typed reference builders (`import ael.ref`).
- `ael.impl`: code, file, label, and verifier bindings (`import ael.impl`).
- `ael.change`: active migrations and scoped waivers (`import ael.change`).
- `packs.*`: opt-in domain packs enabled in `.ael/kcl.mod` (for example `import packs.security as security`).
- `ext`: repo-local schema extensions in `.ael/ext/*.k` (`import ext`).

## Constructors and references

Top-level kinds take a positional slug: `ael.Component("ledger") { ... }`. Component-owned kinds (`State`, `Operation`, `Config`) take the owning component ref and a slug: `ael.Operation(ref.component("ledger"), "post_entry") { ... }`.

Build references with `ael.ref` instead of raw strings:

```kcl
import ael.ref

ref.component("ledger")
ref.component("ledger").operation("post_entry")
ref.component("ledger").state("journal")
ref.component("ledger").config("sync_mode")
ref.decision("transport_independence")
ref.invariant("balanced_double_entry")
```

## Compile-time `check:` rules

Schema `check:` blocks run at compile time and fail with `spec/schema`. Use `expr if cond` without `else`:

```kcl
check:
    (idempotency_header and len(idempotency_header) > 0) if idempotent, "idempotent endpoints must declare idempotency_header"
```

## Directory layout

- `.ael/kcl.mod`: package manifest, `[ael] packs`, and `[ael] ignore`. See `ael doc kcl.mod`.
- `.ael/system.k`: top-level entities and cross-subsystem claims.
- `.ael/<subsystem>/*.k`: subsystem-local entities and bindings. Subsystem files cannot import other subsystem files, keeping directories independent across authors.
- `.ael/ext/*.k`: repo-local subclasses of core kinds. See `ael doc extensions`.
- `.ael/changes/<slug>.k`: active migrations and waivers. See `ael doc changes`.
- `.ael/ael.pins`: deterministic pin file written by `ael pin`.
- `.ael/.gen/`: generated schemas, gitignored and materialized by `ael init` and `ael check`.

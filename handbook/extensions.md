# Repo-local extensions

Use `.ael/ext/*.k` to define repository-specific entity subtypes and compile-time `check:` rules without forking AEL.

## Defining an extension schema

Subclass a core kind from `ael`, add typed fields, and constrain them in a `check:` block:

- A top-level subclass takes `[slug: str]` and sets `id = slug`.
- A component-owned subclass (`State`, `Operation`, `Config`) takes `[comp: ael.ComponentRef, slug: str]` and sets both `id` and `component`.

```kcl
import ael

schema Endpoint[comp: ael.ComponentRef, slug: str](ael.Operation):
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    component: ael.ComponentRef = comp
    subtype = "endpoint"
    idempotent: bool = False
    idempotency_header?: str
    check:
        (idempotency_header and len(idempotency_header) > 0) if idempotent, "idempotent endpoints must declare idempotency_header"
```

In a `check:` block, write `expr if cond` without `else`.

## Using an extension

Import `ext` in any `.ael/*.k` file and instantiate the subtype like a core kind:

```kcl
import ael.ref
import ext

ext.Endpoint(ref.component("api"), "put") {
    title = "Put"
    statement = "Accepts a client write and identifies retries by their key."
    idempotent = True
    idempotency_header = "Idempotency-Key"
}
```

## What AEL checks

- Compile-time `check:` rules validate declarations of the extension schema and fail with `spec/schema`.
- Bind the entity with `impl.Bind` so `ael contract <file>` surfaces the extension fields when an agent edits the implementation.
- `check:` validates specification fields only; review source code and bound tests to confirm runtime behavior matches the fields.

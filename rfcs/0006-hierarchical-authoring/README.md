# RFC-0006 · Hierarchical KCL authoring

## Optimize for the diff

A reviewer often sees only three lines around an edit. An anonymous record in an operations map requires the reviewer to unfold the collection to identify its type. Put a concrete type and local identity on the opening line of each declaration. Group children in named lists. Limit indentation to actual ownership.

## Redis example

This sketch uses proposed catalog and constructor APIs.

```kcl
import catalog as refs
import ael
import ael.rel as rel
import ael.impl as impl
import redis
import redis.rel as rrel

ael.Component("aof") {
    title = "Append-only persistence"
    states = [
        ael.State("buffer") {title = "Pending writes"}
    ]
    operations = [
        redis.Operation("flush") {
            title = "Flush pending writes"
            relationships = [
                rel.Read(refs.aof.buffer)
                rrel.Handoff(refs.bio.submit_job) {
                    channel = "BIO_AOF_FSYNC"
                }
            ]
            bindings = [
                impl.Bind {code = [impl.symbol("flushAppendOnlyFile")]}
            ]
        }
    ]
}
```

Derive the operation's identity from the component and local slug. Preserve the existing component-qualified identity in canonical output. Resolve references through typed handles. A developer can declare a short local alias for a long imported handle. Bare entity values and unchecked strings are invalid relationship targets. Regenerate the catalog deterministically and reject stale handles at build time. Language-server navigation to the catalog is useful, but a second jump may be needed to reach authored source.

An independent binding in another file can target the same operation explicitly. Merge bindings under the same rules as inline declarations. Moving the binding alone must leave the canonical graph unchanged. Moving a declaration across owners changes identity and requires an explicit migration.

## Alternatives and evaluation

A map can repeat identity in its key and constructor. A variadic mixed body removes list names but costs filtering and invites anonymous records or unpacking syntax. Standalone typed edges keep indentation low and repeat the source. Keep that option for a comparative review.

Use a full Redis AOF fixture. Compare identifiers, bindings, parallel edges, locations and subtype-specific fields after normalization. Review a new read and a changed worker in a narrow diff. Require actionable diagnostics for duplicate children and incorrect target kinds. The [overlay](overlay.k) models a frontend sharing the normalization boundary with [RFC-0005](../0005-authoring-forms/).

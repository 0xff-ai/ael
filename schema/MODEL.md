# AEL document model

AEL describes a repository as a **typed graph**. Entities identify the things the repository describes. Relationships express how those things interact. Bindings connect the graph to implementation and evidence.

The **authoring schema** defines how declarations compose, how names resolve and which information the enclosing context supplies. The **canonical schema** defines the data shared by verifiers, editors, SDKs and the Workbench. An **authoring form** is one way to express that data. Two forms are equivalent when they produce the same canonical document.

## Public namespaces

A public type name describes the role of the declaration. Its schema file groups related definitions for maintainers. A file can contribute types to several namespaces.

| Namespace | Exports | Authoring example |
| --- | --- | --- |
| `ael` | Entities and foundational types | `ael.Operation`, `ael.Relationship` |
| `ael.rel` | Relationships between entities | `rel.Read`, `rel.Call`, `rel.Preserve` |
| `ael.value` | Structured values | `value.EffectSpec`, `value.ConfigGate` |
| `ael.impl` | Implementation bindings and anchors | `impl.Bind`, `impl.symbol` |
| `ael.change` | Changes and waivers | `change.Change` |

An import introduces its last path segment as the local qualifier. An explicit `as` selects another name. Importing `ael.rel` and `redis.rel as rrel` makes `rel.Call` and `rrel.Handoff` available together. Two imports cannot claim the same qualifier. The `refs` map names entity instances independently of these schema imports.

The canonical document and introspection API use fully qualified public names. Changing `rrel` to another local qualifier or moving the schema file preserves the type identity `redis.rel.Handoff`. The two operation types `redis.Operation` and `ael.Operation` share a short name. Their inheritance is explicit.

[Runnable Redis namespace example](../examples/redis/namespaces/README.md)

## Reading a document

Redis appends commands to an in-memory buffer. A flush reads that buffer, writes the active file and clears the bytes it has persisted. Under the `everysec` policy it delegates synchronization to a background worker.

The following excerpts describe that path. Code blocks use AEL declaration syntax. Referenced declarations outside the excerpts belong to the same repository.

### `aof/component.k`

```kcl
import ael
import ael.impl
import ael.rel
import ael.value
import redis
import redis.rel as rrel

refs {
    bio = components.bio
    submit_job = components.bio.operations.submit_job
    job_queue = interfaces.bio_job_queue_api
    durable_before_reply = invariants.aof_durable_before_reply_always
}

ael.Component("aof") {
    title = "Append-only file persistence"
    statement = "Redis records mutations in an append-only log for recovery at startup."

    rel.Use(bio) {
        via = [job_queue]
        purpose = "Delegate background synchronization to the BIO worker."
    }

    ael.Config("appendfsync") {
        title = "AOF synchronization policy"
        statement = "The policy selects when Redis synchronizes the log with durable storage."
        set_at = "dynamic"
        values = ["always", "everysec", "no"]
        default = "everysec"
    }

    ael.State("aof_write_buffer") {
        title = "Pending writes"
        statement = "The buffer holds serialized commands until Redis writes them to the log."
        form = "log"
        persistence = "memory"
        access = "owner_only"
        concurrency = "single_owner"
        phases = ["empty", "buffered", "postponed", "write_error"]

        rel.Transition(feed_aof) {
            from = "empty"
            to = "buffered"
            condition = "The first command enters an empty buffer."
        }
    }

    ael.State("aof_files") {
        title = "Append-only files"
        statement = "The active incremental file records commands after the latest base snapshot."
        form = "log"
        persistence = "disk"
        concurrency = "append_only"
    }

    redis.Operation("feed_aof") {
        title = "Serialize a command"
        statement = "Redis appends RESP bytes to the buffer without touching the disk."
        exec_context = "main_thread"
        durability_stage = "memory_buffer"

        rel.Write(aof_write_buffer)
        value.EffectSpec {
            has = ["allocates"]
            forbids = ["io", "blocking"]
        }
    }

    redis.Operation("flush_aof") {
        title = "Flush pending writes"
        statement = "Redis writes buffered commands to the active file before sending replies."
        exec_context = "main_thread"
        durability_stage = "fsynced"
        commits = "Under always, synchronize before replying unless rewrite policy suppresses it."
        rollback_on_error = "Try to truncate a short write. Exit on write failure under always."

        rel.Read(aof_write_buffer)
        rel.Write(aof_write_buffer) {
            purpose = "Remove successfully persisted bytes."
        }
        rel.Write(aof_files) {
            purpose = "Append commands to the active incremental file."
        }
        rrel.Handoff(submit_job) {
            channel = "BIO_AOF_FSYNC"
            executor = "bio_worker"
            delivery = "asynchronous"
            when = [value.ConfigGate { config = appendfsync, any_of = ["everysec"] }]
        }
        rel.Preserve(durable_before_reply)

        impl.Bind {
            code = [impl.symbol("flushAppendOnlyFile", file = "src/aof.c")]
        }
    }
}
```

The buffer is declared once. The two relationships from `flush_aof` to that buffer have different meanings. The two writes from `flush_aof` have different purposes. The handoff channel describes one particular call. Each fact lives on the declaration whose meaning it qualifies.

### `aof/bindings.k`

```kcl
import ael.impl

refs {
    flush = components.aof.operations.flush_aof
}

impl.Bind(flush) {
    verified_by = [
        impl.file("tests/integration/aof.tcl", purpose = "Exercise AOF flush durability.")
    ]
}
```

The inline code anchor and the separate verifier contribute to the same implementation binding. The standalone declaration also works in `component.k`. Moving either contribution between these forms preserves its meaning.

### `aof/flows.k`

```kcl
import ael
import ael.rel

refs {
    feed = components.aof.operations.feed_aof
    flush = components.aof.operations.flush_aof
    sync = components.bio.operations.submit_job
}

ael.Flow("aof_command_durability_pipeline") {
    title = "Write-command durability pipeline"
    statement = "Redis serializes each mutation and applies the configured synchronization policy."
    mode = "pipeline"

    rel.Trigger(feed)
    rel.Step(feed) { action = "Append the serialized command to the buffer." }
    rel.Step(flush) { action = "Write buffered commands before replying." }
    rel.Step(sync) { action = "Under everysec, enqueue background synchronization." }
}
```

The trigger and first step refer to the same operation. Their distinct types preserve both roles. Step order belongs to the flow.

## Types and composition

| Declaration | Identity and context | Examples |
| --- | --- | --- |
| Entity | Independently addressable by core kind and canonical ID | `Component`, `State`, `Operation`, `redis.Operation` |
| Relationship | Typed occurrence connecting a source entity to a target entity | `Read`, `Write`, `Call`, `Handoff`, `Step` |
| Value | Structured data local to its containing declaration | `EffectSpec`, `ConfigGate` |
| Binding | Typed attachment to an entity, interpreted by the binding's schema | `impl.Bind`, `security.Label` |

An entity body contains fields and a sequence of typed declarations. The schema determines which children are legal, their cardinality and whether order matters. Each child retains its concrete type.

- A nested entity declares ownership. Each owned entity has one owner. Ownership is acyclic.
- A relationship takes its source from the enclosing entity and its target from the argument. Its body supplies attributes specific to that occurrence.
- A value occupies the compatible field on the enclosing declaration. A named field disambiguates multiple compatible slots.
- An inline binding takes its target from the enclosing entity. A standalone binding names its target explicitly.

Ownership is a structural relationship. The canonical graph records it once, directed from owner to child. A component's parent and a child's owner are inverse lookups. File ownership expressed by `impl.Bind.owns` is a separate association with repository paths.

## Names, references and identity

`import` makes schema names available. A file's `refs` map gives local names to typed entity references. An alias introduces no entity, ownership or relationship by itself. A relationship exists when a declaration uses the reference in that role.

AEL indexes declarations before resolving references. Siblings are visible by their local names throughout the owning scope, including in earlier declarations. This lets a state name the operation that changes it while the operation names the state it writes. Such cycles are valid in the relationship graph.

Paths in `refs` follow the logical hierarchy. The path `components.aof.operations.flush_aof` resolves to the key `operation.aof::flush_aof`. The core kind distinguishes an operation from a state with the same slug. Specializing the operation as `redis.Operation` preserves its key.

Moving a declaration between files preserves its identity. Renaming a file-local reference changes only the spelling used in that file. Renaming an entity or moving it to another owner changes its canonical ID.

Unresolved names, ambiguous names, duplicate identities and incompatible endpoints are errors. Diagnostics identify the use site and the relevant declarations. Source locations remain available for navigation even when several declarations contribute to one canonical record.

## Relationship schemas

Every entity type derives from `Entity`. Every entity-to-entity edge type derives from `Relationship`. The base contract defines the endpoints. Each specialization narrows their permitted types and declares the attributes that give the relationship its meaning.

```kcl
# ael
schema Relationship:
    source: EntityRef
    target: EntityRef
    purpose?: str

# ael.rel
import ael
import ael.value

schema Call(ael.Relationship):
    source: ael.OperationRef
    target: ael.OperationRef
    when?: [value.ConfigGate]

# redis.rel
import ael.rel

schema Handoff(rel.Call):
    channel: str
    executor: Executor
    delivery: Delivery
```

A subtype satisfies the constraints of every ancestor. A call traversal includes `redis.rel.Handoff` exactly once. An exact-type query for `ael.rel.Call` excludes it. The same rule allows a `redis.Operation` wherever a relationship accepts an operation.

| Relationship | Source | Target | Context carried by the edge |
| --- | --- | --- | --- |
| `Use` | Component | Component | Purpose, interfaces crossed, parts used |
| `Forbid` | Component | Component | Reason and governing decisions or constraints |
| `Read`, `Write` | Operation | State | Purpose of this access |
| `Call` | Operation | Operation | Configuration gates |
| `Handoff` | Operation | Operation | Inherited gates, channel, executor and delivery |
| `Transition` | State | Operation | Origin phase, destination phase and condition |
| `Step` | Flow | Operation, Flow or Component | Position, action and error recovery |
| `Satisfy` | Component, Operation or Flow | Requirement | Contribution to the requirement |
| `Preserve` | Component, Interface, State, Operation or Flow | Invariant | Scope of the guarantee |

A relationship can carry further typed references. For example, `Use.via` identifies the interfaces crossed by one dependency. These references remain attached to that occurrence, so a consumer can distinguish the dependency target from the interfaces involved.

## Canonical document

The versioned document contains entities, relationships and bindings. It identifies the schema version and extension types needed to interpret the records. The following JSON projection shows selected records from the example. It omits unrelated entities, attributes and schema metadata.

```json
{
  "entities": [
    {
      "key": "operation.aof::flush_aof",
      "type": "redis.Operation",
      "exec_context": "main_thread"
    }
  ],
  "relationships": [
    {
      "type": "ael.rel.Own",
      "source": "component.aof",
      "target": "operation.aof::flush_aof"
    },
    {
      "type": "ael.rel.Read",
      "source": "operation.aof::flush_aof",
      "target": "state.aof::aof_write_buffer"
    },
    {
      "type": "ael.rel.Write",
      "source": "operation.aof::flush_aof",
      "target": "state.aof::aof_write_buffer",
      "purpose": "Remove successfully persisted bytes."
    },
    {
      "type": "redis.rel.Handoff",
      "source": "operation.aof::flush_aof",
      "target": "operation.bio::submit_job",
      "channel": "BIO_AOF_FSYNC",
      "executor": "bio_worker",
      "delivery": "asynchronous",
      "when": [{"config": "config.aof::appendfsync", "any_of": ["everysec"]}]
    }
  ],
  "bindings": [
    {
      "type": "ael.impl.Bind",
      "target": "operation.aof::flush_aof",
      "code": [{"kind": "symbol", "name": "flushAppendOnlyFile", "file": "src/aof.c"}],
      "verified_by": [
        {"kind": "file", "path": "tests/integration/aof.tcl", "purpose": "Exercise AOF flush durability."}
      ]
    }
  ]
}
```

Normalization resolves aliases, supplies contextual endpoints and emits concrete types. It preserves parallel relationships, repeated ordered steps and extension attributes. A pair of endpoint keys alone cannot identify an edge. A semantic diff distinguishes changing a handoff channel from changing the target, and reordering steps from moving their source file.

Binding contributions merge by binding type and target according to the binding schema. Implementation anchors combine deterministically and identical entries appear once. Conflicting single-valued attributes produce a diagnostic. Verifier anchors identify evidence. Resolving an anchor and executing its test are separate operations.

## Schema organization

The source entity's file defines its outgoing relationship types and local value types. A shared module defines each relationship with multiple source kinds once. Extensions follow the same convention.

For example, `behavior/operation.k` supplies `ael.Operation`, `ael.rel.Read`, `ael.rel.Write`, `ael.rel.Call` and `ael.value.EffectSpec`. The public package index maps each qualified name to one declaration. The logical source layout below is independent of the package directories used during evaluation.

```text
schema/ael/
  base.k                     Entity, Relationship, typed references
  relationships.k            Own, Satisfy, Preserve
  architecture/
    component.k              Component, Use, Forbid, Implement, Consume
    interface.k              Interface
    state.k                  State, Transition
  behavior/
    operation.k              Operation, Read, Write, Call, EffectSpec
    flow.k                   Flow, Trigger, Step
    config.k                 Config, ConfigGate
  intent/
    requirement.k            Requirement
    constraint.k             Constraint
    invariant.k              Invariant
    measure.k                Measure
  reasoning/
    decision.k               Decision
    tradeoff.k               Tradeoff
    assumption.k             Assumption
  impl/
    bind.k                   Implementation bindings and anchors

.ael/ext/redis/
  operation.k                Operation, Handoff
```

## Introspection and verification

The schema exposes qualified type names, inheritance, endpoint constraints, fields, cardinality, ordering and documentation. These facts are queryable without loading a repository instance. The instance supplies the actual entities, edge occurrences, bindings and source locations.

For example, an editor listing valid relationships from `redis.Operation` to `State` matches the inherited source type `Operation` and finds `Read` and `Write`. A graph query for calls from `flush_aof` finds the background handoff. A Workbench view follows its type to display the channel and execution context.

Consumers preserve unfamiliar extension fields and use the declared ancestry to interpret known semantics. The schema supplies structural validation and traversal rules. Domain verifiers apply rules such as forbidden dependency checks and transitive effect propagation to that graph. The versioned model and its schema metadata support offline verification across Rust and WASI and a common contract for SDKs.

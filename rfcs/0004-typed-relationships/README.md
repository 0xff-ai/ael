# RFC-0004 · Typed entities and relationships

## Why make the relationship explicit?

Redis flushes the AOF buffer and hands work to a background worker. Two call sites may submit work to the same operation on different channels. Attaching the channel to the target conflates those contexts. Repeating the target definition makes it easy for two copies to disagree. The channel belongs on the handoff.

## Proposed model

Entities have stable typed identities. Each relationship has a source, a target and a concrete type inheriting from Relationship. The base type declares the endpoint constraints. A specialization narrows them and can add attributes. A query for calls must include Redis handoffs derived from Call. Preserve the concrete type when serializing, traversing and diffing.

Illustrative KCL for two edges on one source follows. The catalog and relationship types are proposed interfaces.

```kcl
rel.Read(refs.aof.flush, refs.aof.buffer)
rrel.Handoff(refs.aof.flush, refs.bio.submit_job) {
    channel = "BIO_AOF_FSYNC"
    executor = "bio_worker"
}
```

Define outgoing relationship types alongside their source schema where practical. Export entities through ael, edges through ael.rel, structured values through ael.value and bindings through ael.impl. Domain packs provide their own namespaces. This keeps the root completion list short. Multi-source relationships can share a module.

## Identity and migration

Keep parallel edges distinct. A named edge can use a stable source-local key. Anonymous repeated edges still need multiplicity. Flow steps retain their declared order. An overlay selecting one ambiguous edge must fail until a stable selector exists.

Today a component can use a direct reference or an enriched Use record. Lower both to the same relationship with optional context. Preserve implementation bindings as independent typed records, including those authored in other files. Defining each edge as an arbitrary map would make wrong-kind targets harder to catch.

Migrate a single relationship family first. Compare incoming and outgoing queries, forbidden dependency diagnostics, subtype queries and semantic diffs before moving the next family. The [overlay](overlay.k) shows the proposed model boundary. It does not install these types.

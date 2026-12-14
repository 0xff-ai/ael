# RFC-0007 · Experimental section notation

## A small syntax experiment

A change to a worker handoff can sit several levels below its owner. On a narrow screen, indentation consumes space needed for the type and target. Explore section headers that keep ownership explicit while placing each relationship near the left margin.

## Proposed input

```text
[redis.Operation aof.flush]
title = "Flush pending writes"
exec_context = "main_thread"

-> rel.Read @aof.buffer
-> rel.Write @aof.files
-> rrel.Handoff @bio.submit_job {
    channel = "BIO_AOF_FSYNC"
    executor = "bio_worker"
}

@impl.Bind {
    code = [symbol("flushAppendOnlyFile")]
}

[impl.Bind @aof.flush]
verify = [file("tests/integration/aof.tcl")]
```

Each header begins a declaration and ends the previous one. A qualified reference starts with @ in value position. An arrow introduces a typed relationship with the current entity as source. In declaration position @ introduces an attached record. A binding header gives an explicit target and can live in another file. Local ordering remains significant only for ordered relationships.

Resolve all names after collecting declarations across files. Emit the same canonical identities and typed bindings as the [KCL form](../0006-hierarchical-authoring/). Reject unknown sections and targets at their original spans. An ambiguous bare name must produce an error. This example is a language sketch. It is neither executable KCL nor valid TOML.

## What would justify another parser?

Keep an experimental frontend under x until evidence supports maintenance. A parser brings diagnostics, formatting, completion and migration costs. Evaluate a phone review, a terminal edit and an agent-generated change against flat KCL declarations and named lists. Include a diff where the header scrolls out of view. If reviewers cannot identify the source, explore semantic diff headers before enlarging the grammar.

The [overlay](overlay.k) adds a hypothetical sibling frontend. Its dependency on the canonical form makes it possible to explore the section and hierarchy proposals together without making either one mandatory for the other.

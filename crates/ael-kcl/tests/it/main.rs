//! Consolidated integration test binary for `ael-kcl`.
//!
//! Grouping all integration test modules into one binary avoids linking KCL four separate times
//! while preserving the module-qualified test symbol names anchored in `.ael/system.k`.

mod binds;
mod compile_cache;
mod compiler_pipeline;
mod context;
mod edge_arguments;
mod extern_refs;
mod fixture_specs;
mod ontology_parity;
mod owner;
mod phases;
mod schema_doc;

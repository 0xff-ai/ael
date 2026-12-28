use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use rstest::rstest;
use serde_json::{Map, Value, json};

use crate::entity::{FiniteF64, ModelParseError, UsePart};
use crate::rules::RuleRunner;
use crate::rules::taint::{FlowState, Taint, TaintSolver};
use crate::*;

use Confidentiality as Conf;
use DataIntegrity as Int;
use EntityKind as K;
use Privilege as Priv;

fn r(kind: K, id: &str) -> Value {
    json!({ "kind": kind.as_str(), "id": id })
}
fn rc(id: &str) -> Value {
    r(K::Component, id)
}
fn ri(id: &str) -> Value {
    r(K::Interface, id)
}
fn rs(id: &str) -> Value {
    r(K::State, id)
}
fn ro(id: &str) -> Value {
    r(K::Operation, id)
}
fn rf(id: &str) -> Value {
    r(K::Flow, id)
}
fn rinv(id: &str) -> Value {
    r(K::Invariant, id)
}
fn rreq(id: &str) -> Value {
    r(K::Requirement, id)
}
fn rmsr(id: &str) -> Value {
    r(K::Measure, id)
}
fn rtrd(id: &str) -> Value {
    r(K::Tradeoff, id)
}
fn rasm(id: &str) -> Value {
    r(K::Assumption, id)
}

fn key(kind: K, id: &str) -> EntityKey {
    EntityKey::new(kind, id)
}
fn step(target: Value) -> Value {
    target
}
fn step_err(target: Value, on_error: Value) -> Value {
    json!({ "target": target, "on_error": on_error })
}

pub(crate) fn make_entity(kind: K, id: &str, raw: Value) -> Entity {
    let mut map = raw.as_object().cloned().unwrap_or_default();
    map.insert("kind".to_string(), json!(kind.as_str()));
    map.insert("id".to_string(), json!(id));
    map.entry("title").or_insert_with(|| json!("Fixture"));
    Entity::from_raw_map(map)
        .unwrap_or_else(|e| panic!("failed to build {}.{id}: {e}", kind.as_str()))
}

fn code_sym(s: &str) -> CodeRef {
    CodeRef::Symbol(SymbolRef::new(s))
}
fn code_file(s: &str) -> CodeRef {
    CodeRef::File(FileRef::new(s))
}
fn verifier_sym(s: &str) -> VerifierRef {
    VerifierRef::Symbol(SymbolRef::new(s))
}
fn verifier_lbl(s: &str) -> VerifierRef {
    VerifierRef::Label(LabelRef::new(s))
}

fn code_glob(s: &str) -> CodeRef {
    CodeRef::Glob(GlobRef::new(s))
}
fn code_label(s: &str) -> CodeRef {
    CodeRef::Label(LabelRef::new(s))
}
fn code_package(s: &str) -> CodeRef {
    CodeRef::Package(PackageRef::new(s))
}

fn ibind(
    kind: K,
    id: &str,
    globs: &[&str],
    mut code: Vec<CodeRef>,
    verifiers: Vec<VerifierRef>,
) -> ImplBinding {
    let mut all_code: Vec<CodeRef> = globs.iter().map(|g| code_glob(g)).collect();
    all_code.append(&mut code);
    ImplBinding {
        target: key(kind, id),
        code: all_code,
        verifiers,
        gaps: Vec::new(),
        loc: None,
    }
}

fn sbind(
    kind: K,
    id: &str,
    privilege: Option<Priv>,
    integrity: Option<Int>,
    confidentiality: Option<Conf>,
    sanitizes: &[&str],
) -> SecurityBinding {
    SecurityBinding {
        target: key(kind, id),
        privilege,
        integrity,
        confidentiality,
        sanitizes: sanitizes
            .iter()
            .map(|s| InvariantRef::new(*s).unwrap())
            .collect(),
        loc: None,
    }
}

fn make_change(id: &str) -> Change {
    Change {
        id: id.to_string(),
        title: id.to_string(),
        statement: id.to_string(),
        description: None,
        rationale: "test".to_string(),
        base: "main".to_string(),
        motivated_by: vec![],
        deprecates: vec![],
        waivers: vec![],
        source_file: None,
    }
}

fn waiver(rule: WaiverRule, scope: Vec<EntityKey>) -> Waiver {
    Waiver {
        rule,
        scope,
        reason: "test".to_string(),
    }
}

#[derive(Clone, Default)]
struct Scn {
    entities: Vec<Entity>,
    impl_binds: Vec<ImplBinding>,
    sec_binds: Vec<SecurityBinding>,
    packs: BTreeSet<PackId>,
}

impl Scn {
    fn new() -> Self {
        Self::default()
    }
    fn entity(mut self, kind: K, id: &str, raw: Value) -> Self {
        self.entities.push(make_entity(kind, id, raw));
        self
    }
    fn merge(self, kind: K, id: &str, base: Value, extra: Value) -> Self {
        let mut map = base.as_object().cloned().unwrap_or_default();
        if let Value::Object(ext) = extra {
            map.extend(ext);
        }
        self.entity(kind, id, Value::Object(map))
    }
    fn cmp(self, id: &str) -> Self {
        self.entity(K::Component, id, json!({}))
    }
    fn cmp_with(self, id: &str, raw: Value) -> Self {
        self.entity(K::Component, id, raw)
    }
    fn cmp_child(self, id: &str, parent: &str, vis: &str) -> Self {
        self.cmp_with(id, json!({ "parent": rc(parent), "visibility": vis }))
    }
    fn iface(self, id: &str, mechanism: &str) -> Self {
        self.entity(K::Interface, id, json!({ "mechanism": mechanism }))
    }
    fn state(self, id: &str, cmp: &str, form: &str) -> Self {
        self.state_with(id, cmp, form, json!({}))
    }
    fn state_with(self, id: &str, cmp: &str, form: &str, raw: Value) -> Self {
        self.merge(
            K::State,
            id,
            json!({ "component": rc(cmp), "form": form }),
            raw,
        )
    }
    fn op(self, id: &str, cmp: &str) -> Self {
        self.op_with(id, cmp, json!({}))
    }
    fn op_with(self, id: &str, cmp: &str, raw: Value) -> Self {
        self.merge(K::Operation, id, json!({ "component": rc(cmp) }), raw)
    }
    fn flow(self, id: &str, steps: &[Value]) -> Self {
        self.flow_with(id, json!({ "steps": steps }))
    }
    fn flow_with(self, id: &str, raw: Value) -> Self {
        self.merge(K::Flow, id, json!({ "mode": "pipeline" }), raw)
    }
    fn inv(self, id: &str, category: &str, scope: &[&str]) -> Self {
        let mut obj = json!({ "category": category, "statement": format!("{id} invariant") });
        if !scope.is_empty() {
            obj["scope"] = Value::Array(scope.iter().map(|c| rc(c)).collect());
        }
        self.entity(K::Invariant, id, obj)
    }
    fn req(self, id: &str, raw: Value) -> Self {
        self.entity(K::Requirement, id, raw)
    }
    fn measure(self, id: &str, scope_cmp: &str, unit: &str) -> Self {
        self.entity(
            K::Measure,
            id,
            json!({ "statement": id, "scope": [rc(scope_cmp)], "unit": unit }),
        )
    }
    fn decision(self, id: &str, raw: Value) -> Self {
        self.entity(K::Decision, id, raw)
    }
    fn tradeoff(self, id: &str, raw: Value) -> Self {
        self.entity(K::Tradeoff, id, raw)
    }
    fn assumption(self, id: &str, status: &str) -> Self {
        self.entity(
            K::Assumption,
            id,
            json!({ "statement": id, "if_broken": "broken", "status": status }),
        )
    }
    fn impl_bind(mut self, bind: ImplBinding) -> Self {
        self.impl_binds.push(bind);
        self
    }
    fn sec_bind(mut self, bind: SecurityBinding) -> Self {
        self.sec_binds.push(bind);
        self
    }
    fn priv_of(self, cmp: &str, p: Priv) -> Self {
        self.sec_bind(sbind(K::Component, cmp, Some(p), None, None, &[]))
    }
    fn integrity_of(self, kind: K, id: &str, i: Int) -> Self {
        self.sec_bind(sbind(kind, id, None, Some(i), None, &[]))
    }
    fn conf_of(self, kind: K, id: &str, c: Conf) -> Self {
        self.sec_bind(sbind(kind, id, None, None, Some(c), &[]))
    }
    fn data_sec(self, kind: K, id: &str, i: Int, c: Conf) -> Self {
        self.sec_bind(sbind(kind, id, None, Some(i), Some(c), &[]))
    }
    fn sanitizes(self, op: &str, invs: &[&str]) -> Self {
        self.sec_bind(sbind(K::Operation, op, None, None, None, invs))
    }
    fn sec_packs(mut self) -> Self {
        self.packs.insert(PackId::Security);
        self
    }
    fn without_packs(mut self) -> Self {
        self.packs.clear();
        self
    }
    fn build(&self) -> Graph {
        Graph::build_with_overlays(
            self.entities.clone(),
            self.impl_binds.clone(),
            self.sec_binds.clone(),
            self.packs.clone(),
            Vec::new(),
        )
    }
}

trait GraphExt {
    fn rules(&self) -> BTreeSet<Rule>;
    fn has_rule(&self, rule: Rule) -> bool;
    fn entities_with(&self, rule: Rule) -> Vec<String>;
    fn msgs_with(&self, rule: Rule) -> Vec<&str>;
    fn has_sanitizes(&self, src: &EntityKey, dst: &EntityKey) -> bool;
}

impl GraphExt for Graph {
    fn rules(&self) -> BTreeSet<Rule> {
        self.diagnostics.iter().map(|d| d.rule).collect()
    }
    fn has_rule(&self, rule: Rule) -> bool {
        self.diagnostics.iter().any(|d| d.rule == rule)
    }
    fn entities_with(&self, rule: Rule) -> Vec<String> {
        let mut out: Vec<String> = self
            .diagnostics
            .iter()
            .filter(|d| d.rule == rule)
            .filter_map(|d| d.entity.as_ref().map(ToString::to_string))
            .collect();
        out.sort();
        out
    }
    fn msgs_with(&self, rule: Rule) -> Vec<&str> {
        self.diagnostics
            .iter()
            .filter(|d| d.rule == rule)
            .map(|d| d.message.as_str())
            .collect()
    }
    fn has_sanitizes(&self, src: &EntityKey, dst: &EntityKey) -> bool {
        self.outgoing(src)
            .iter()
            .any(|e| e.rel == EdgeRel::Sanitizes)
            || self
                .incoming(dst)
                .iter()
                .any(|e| e.rel == EdgeRel::Sanitizes)
    }
}

fn assert_msgs_contain(msgs: &[&str], needles: &[&str], ctx: &str) {
    for needle in needles {
        assert!(
            msgs.iter().any(|m| m.contains(needle)),
            "{ctx}: missing `{needle}` in {msgs:?}"
        );
    }
}

fn breaking_field_set(diff: &GraphDiff) -> BTreeSet<(String, String)> {
    diff.breaking_changes
        .iter()
        .filter_map(|b| match b {
            BreakingChange::FieldChanged { key, field } => Some((key.to_string(), field.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn rule_registry_parsing_waivability_severity_and_guidance() {
    for slug in [
        "index/manifest-rejected",
        "index/source-decoded",
        "config/source-root-missing",
    ] {
        let rule = Rule::from_str(slug).unwrap();
        assert!(rule.is_waivable());
        assert_eq!(rule.default_severity(), Severity::Warning);
    }
    let mut seen_slugs = BTreeSet::new();
    for rule in Rule::ALL {
        let slug = rule.as_str();
        assert!(seen_slugs.insert(slug), "duplicate slug {slug}");
        assert_eq!(Rule::from_str(slug).unwrap(), rule);
        let prefix = format!("{}/", rule.category());
        assert!(
            slug.starts_with(&prefix),
            "{slug} should start with {prefix}"
        );
        let (fix, escalate) = rule.guidance();
        assert!(
            !fix.is_empty() && !escalate.is_empty(),
            "empty guidance for {slug}"
        );
    }
    assert_eq!(Rule::VerifyRerunRequired.as_str(), "verify/rerun-required");
    assert_eq!(Rule::VerifyRerunRequired.category(), RuleCategory::Verify);
    assert_eq!(
        Rule::VerifyRerunRequired.default_severity(),
        Severity::Warning
    );
    assert!(Rule::VerifyRerunRequired.is_waivable());
    assert!(Rule::from_str("VIS-001").is_err());
    assert!(Rule::from_str("unknown/rule").is_err());
}

fn sample_entities() -> BTreeMap<K, Entity> {
    let examples: BTreeMap<_, _> = [
        (K::Requirement, "req_durability", json!({
            "statement": "Committed writes survive crash", "description": "Durable writes", "rationale": "Customer SLA",
            "bounds": [{ "measure": rmsr("p99_write"), "op": "<=", "limit": 10.5, "workload": "steady" }],
            "custom_tier": "gold"
        })),
        (K::Constraint, "con_linux", json!({
            "category": "platform", "statement": "Runs on Linux 6+", "scope": [rc("storage")],
            "holds_in": [{ "mode": ["safe"] }],
            "bounds": [{ "measure": rmsr("p99_write"), "op": "<", "limit": 20.0 }]
        })),
        (K::Invariant, "inv_wal", json!({
            "category": "safety", "statement": "WAL flushed before ack", "scope": [rc("storage")],
            "holds_in": [{ "mode": ["safe"] }],
            "bounds": [{ "measure": rmsr("p99_write"), "op": "<=", "limit": 15.0 }], "assumes": [rasm("asm_fsync")]
        })),
        (K::Measure, "p99_write", json!({ "statement": "99th percentile write latency", "scope": [rc("storage")], "unit": "ms" })),
        (K::Component, "storage", json!({
            "parent": null, "external": false, "visibility": "public", "runtime": "tokio",
            "uses": [rc("fs")], "forbids": [rc("net")], "implements": [ri("kv_api")],
            "consumes": [ri("disk_io")], "satisfies": [rreq("req_durability")], "preserves": [rinv("inv_wal")]
        })),
        (K::Interface, "kv_api", json!({ "mechanism": "api", "compatibility": "semver", "delivery": "at_least_once", "preserves": [rinv("inv_wal")] })),
        (K::State, "wal_log", json!({
            "component": rc("storage"), "form": "log", "persistence": "disk", "access": "owner_only",
            "concurrency": "append_only", "derived_from": null, "consistency": "linearizable",
            "phases": ["open", "sealed"], "preserves": [rinv("inv_wal")],
            "transitions": [{ "from": "open", "to": "sealed", "via": [ro("seal")], "condition": "size >= max" }]
        })),
        (K::Operation, "append", json!({
            "subtype": "redis_command", "component": rc("storage"), "interface": ri("kv_api"),
            "calls": [ro("seal")], "effects": ["blocking", "allocates", "io"], "reads": [rs("wal_log")], "writes": [rs("wal_log")],
            "pre": ["key non-empty"], "post": ["lsn monotonic"], "errors": { "IoError": "disk full" },
            "satisfies": [rreq("req_durability")], "preserves": [rinv("inv_wal")],
            "arity": -3, "flags": ["write", "fast"], "ext_ref": { "id": "fs", "kind": "component" }
        })),
        (K::Flow, "write_path", json!({
            "mode": "pipeline", "trigger": ro("append"), "watches": [rs("wal_log")], "recovers": [rs("wal_log")],
            "steps": [step_err(ro("append"), ro("seal")), step(rc("storage")), step(json!("emit metrics"))],
            "effects": { "forbids": ["unsafe"] },
            "satisfies": [rreq("req_durability")], "preserves": [rinv("inv_wal")]
        })),
        (K::Decision, "use_wal", json!({
            "statement": "Append-only WAL", "rationale": "Predictable fsync latency",
            "rejected_alternatives": { "b_tree_cow": "High write amplification" },
            "motivated_by": [rtrd("durability_vs_latency")], "affects": [rc("storage")], "assumes": [rasm("asm_fsync")]
        })),
        (K::Tradeoff, "durability_vs_latency", json!({
            "statement": "Stronger fsync per write", "rationale": "Group commit batching", "via": [rc("storage")],
            "sides": [
                { "item": rinv("inv_wal"), "direction": "improves", "explanation": "Zero committed write loss", "measures": [rmsr("p99_write")] },
                { "item": rreq("req_durability"), "direction": "degrades", "explanation": "Higher tail latency under burst" }
            ],
            "assumes": [rasm("asm_fsync")]
        })),
        (K::Assumption, "asm_fsync", json!({ "statement": "Kernel honors fsync barriers", "if_broken": "Committed writes may disappear on power loss", "status": "active" })),
    ]
    .into_iter()
    .map(|(k, id, raw)| (k, make_entity(k, id, raw)))
    .collect();
    assert_eq!(
        examples.keys().copied().collect::<BTreeSet<_>>(),
        BTreeSet::from(K::ALL)
    );
    examples
}

#[test]
fn raw_maps_round_trip_every_kind_and_extension() {
    let samples = sample_entities();
    for entity in samples.values() {
        let rt = Entity::from_raw_map(entity.to_raw_map()).expect("round-trip decode");
        assert_eq!(&rt, entity, "round-trip mismatch for {}", entity.key);
    }

    let op = &samples[&K::Operation];
    assert_eq!(op.subtype.as_deref(), Some("redis_command"));
    assert_eq!(op.extra.get("arity"), Some(&json!(-3)));
    assert_eq!(op.extra.get("flags"), Some(&json!(["write", "fast"])));
    assert_eq!(
        op.as_operation().unwrap().effects.has,
        BTreeSet::from([Effect::Blocking, Effect::Allocates, Effect::Io])
    );
    assert!(op.outgoing_refs().contains(&(
        EdgeRel::Extra("ext_ref".to_string()),
        key(K::Component, "fs")
    )));
    assert_eq!(
        samples[&K::Requirement].headline(),
        Some("Committed writes survive crash")
    );
    assert_eq!(samples[&K::Requirement].bounds().len(), 1);
    for kind in K::ALL {
        let conditional = matches!(kind, K::Constraint | K::Invariant);
        assert_eq!(samples[&kind].holds_in().len(), usize::from(conditional));
    }
    assert_eq!(
        samples[&K::Flow].as_flow().unwrap().effects.forbids,
        BTreeSet::from([Effect::Unsafe])
    );
}

fn assert_json_bytes(value: impl serde::Serialize, expected: &str) {
    assert_eq!(serde_json::to_string(&value).unwrap(), expected);
}

fn wire(value: impl serde::Serialize) -> Value {
    serde_json::to_value(value).expect("serialize")
}

#[test]
fn entity_wire_shape_preserves_keys_and_tagged_bodies() {
    let entities = sample_entities();

    // `key` is an inline `{kind,id}` object, `body` is externally tagged by the capitalized
    // variant name, unknown fields gather under `extra`, and empty optionals are omitted.
    for entity in entities.values() {
        let json = wire(entity);
        let obj = json.as_object().expect("entity object");
        assert_eq!(
            obj["key"],
            json!({ "kind": entity.key.kind.as_str(), "id": entity.key.id }),
            "{}",
            entity.key
        );
        assert_eq!(obj["title"], json!(entity.title));
        let body = obj["body"].as_object().expect("body object");
        assert_eq!(body.len(), 1, "{}", entity.key);
        let variant = body.keys().next().unwrap();
        assert_eq!(variant, &format!("{:?}", entity.key.kind));
        if entity.extra.is_empty() {
            assert!(!obj.contains_key("extra"), "empty `extra` must be omitted");
        } else {
            assert_eq!(obj["extra"], serde_json::to_value(&entity.extra).unwrap());
        }
        assert!(
            !body[variant.as_str()]
                .as_object()
                .is_some_and(|inner| inner.values().any(Value::is_null)),
            "empty body optionals must be omitted for {}",
            entity.key
        );
    }

    // Effects split into `has`/`forbids`, and flow steps stay untagged (refs, prose, or
    // annotated targets).
    let operation = wire(&entities[&K::Operation]);
    assert_eq!(
        operation["body"]["Operation"]["effects"],
        json!({ "has": ["blocking", "allocates", "io"] })
    );
    let flow = wire(&entities[&K::Flow]);
    assert_eq!(
        flow["body"]["Flow"]["steps"],
        json!([
            { "target": ro("append"), "on_error": ro("seal") },
            rc("storage"),
            "emit metrics",
        ])
    );
}

#[test]
fn annotated_refs_anchors_and_scalars_keep_their_wire_form() {
    fn round_trip<T>(raw: Value) -> Value
    where
        T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    {
        let parsed: T =
            serde_json::from_value(raw.clone()).unwrap_or_else(|e| panic!("{raw}: {e}"));
        let encoded = wire(&parsed);
        assert_eq!(
            serde_json::from_value::<T>(encoded.clone()).unwrap(),
            parsed
        );
        encoded
    }
    fn decode_error<T: serde::de::DeserializeOwned>(raw: Value) -> String {
        match serde_json::from_value::<T>(raw) {
            Ok(_) => panic!("expected a decode error"),
            Err(err) => err.to_string(),
        }
    }

    // Annotated dependency forms require `target` plus at least one context field, and keep every
    // other context field optional.
    for forbid in [
        json!({ "target": rc("network"), "reason": "Run offline" }),
        json!({
            "target": rc("network"),
            "per": [r(K::Constraint, "offline"), rinv("isolated"), r(K::Decision, "no_network")],
            "reason": "Run offline"
        }),
    ] {
        assert_eq!(round_trip::<ComponentForbid>(forbid.clone()), forbid);
    }

    let rich_use = json!({
        "target": rc("storage"),
        "purpose": "Persist data",
        "via": [ri("kv_api")],
        "parts": [ro("write"), rs("data")]
    });
    assert_eq!(round_trip::<ComponentUse>(rich_use.clone()), rich_use);
    assert!(
        serde_json::from_value::<ComponentUse>(rich_use)
            .unwrap()
            .has_context()
    );
    assert!(
        !serde_json::from_value::<ComponentUse>(rc("storage"))
            .unwrap()
            .has_context()
    );

    // Untagged decoding must surface the inner validation error, not a blanket variant mismatch.
    for (needle, err) in [
        (
            "Forbid.per",
            decode_error::<ComponentForbid>(
                json!({ "target": rc("kcl_runtime"), "per": [rc("other")] }),
            ),
        ),
        (
            "Forbid must declare",
            decode_error::<ComponentForbid>(json!({ "target": rc("kcl_runtime") })),
        ),
        (
            "Forbid reason must be non-empty",
            decode_error::<ComponentForbid>(
                json!({ "target": rc("kcl_runtime"), "reason": "   " }),
            ),
        ),
        (
            "Use.parts",
            decode_error::<ComponentUse>(
                json!({ "target": rc("rdb"), "parts": [ri("rdb_format")] }),
            ),
        ),
        (
            "Use must declare",
            decode_error::<ComponentUse>(json!({ "target": rc("rdb") })),
        ),
        (
            "Use purpose must be non-empty",
            decode_error::<ComponentUse>(json!({ "target": rc("rdb"), "purpose": "   " })),
        ),
        ("Use.parts", decode_error::<UsePart>(ri("rdb_format"))),
        (
            "Step must declare",
            decode_error::<Step>(json!({ "target": rc("card_vault") })),
        ),
        (
            "Step target",
            decode_error::<Step>(json!({ "target": "Already prose", "action": "Duplicate prose" })),
        ),
    ] {
        assert!(err.contains(needle), "missing `{needle}` in {err}");
    }

    // Steps decode from bare refs, bare prose, and annotated targets alike.
    for step in [
        ro("storage::scan"),
        json!("Flush WAL buffer."),
        json!({ "target": rc("card_vault"), "action": "Detokenize PAN." }),
    ] {
        assert_eq!(round_trip::<Step>(step.clone()), step);
    }

    // Verification anchors and code refs share one tagged `{kind,..}` shape.
    for anchor in [
        json!({ "kind": "symbol", "name": "write" }),
        json!({ "kind": "symbol", "name": "write", "file": "src/storage.rs" }),
        json!({ "kind": "label", "tag": "append" }),
        json!({ "kind": "file", "path": "src/storage.rs" }),
    ] {
        assert_eq!(round_trip::<VerifierRef>(anchor.clone()), anchor);
        assert_eq!(round_trip::<CodeRef>(anchor.clone()), anchor);
    }

    // `-0.0` normalizes to `0.0`.
    assert_json_bytes(FiniteF64::new(0.125).unwrap(), "0.125");
    assert_json_bytes(FiniteF64::new(-0.0).unwrap(), "0.0");

    // Key maps serialize as `kind.id` strings.
    #[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    struct ByEntity {
        #[serde(with = "entity_key_map")]
        entries: std::collections::BTreeMap<EntityKey, u8>,
    }
    let value = ByEntity {
        entries: [
            (key(K::Operation, "write"), 2),
            (key(K::Component, "storage"), 1),
        ]
        .into(),
    };
    let expected = r#"{"entries":{"component.storage":1,"operation.write":2}}"#;
    assert_json_bytes(&value, expected);
    assert_eq!(serde_json::from_str::<ByEntity>(expected).unwrap(), value);
}

#[test]
fn null_defaults_for_change_base_and_effect_spec() {
    let eff: EffectSpec = serde_json::from_value(json!({ "has": null, "forbids": null })).unwrap();
    assert!(eff.is_empty());
    assert_eq!(serde_json::to_value(&eff).unwrap(), json!({}));

    let change: Change = serde_json::from_value(json!({
        "id": "mig-1", "title": "Migration", "statement": null, "rationale": null, "base": null,
        "motivated_by": null, "deprecates": null,
        "waivers": [{ "rule": "arch/visibility", "scope": null, "reason": null }]
    }))
    .unwrap();
    assert_eq!(change.base, "main");
    assert_eq!(change.statement, "");
    assert_eq!(
        change.waivers[0].rule,
        WaiverRule::Rule(Rule::ArchVisibility)
    );
    assert!(change.waivers[0].scope.is_empty());
    assert_eq!(change.waivers[0].reason, "");
}

#[test]
fn ael_pin_json_round_trip() {
    let mut grounding = PinnedEntity::default();
    grounding.signatures.insert(
        "core::run".to_string(),
        PinnedSignature {
            header_hash: None,
            file: "src/core.rs".to_string(),
            signature_hash: Some("0123456789abcdef".to_string()),
            signature_text: None,
        },
    );
    grounding.verifier_files.insert(
        "docs/contract.md".to_string(),
        PinnedFile {
            content_hash: "0123456789abcdef".to_string(),
        },
    );
    grounding.verifier_symbols.insert(
        "tests::spec::test_run".to_string(),
        PinnedSymbol {
            file: "tests/spec.rs".to_string(),
            signature_hash: Some("dddddddddddddddd".to_string()),
            body_hash: Some("eeeeeeeeeeeeeeee".to_string()),
        },
    );

    let mut pin = Pinfile::new();
    pin.entities
        .insert(key(K::Operation, "core::run"), grounding);

    let json = serde_json::to_value(&pin).expect("serialize Pinfile");
    assert!(json["entities"]["operation.core::run"].is_object());
    assert_eq!(
        json["entities"]["operation.core::run"]["signatures"]["core::run"],
        json!({ "file": "src/core.rs", "signature_hash": "0123456789abcdef" }),
        "a signature entry holds no body hash"
    );
    assert_eq!(serde_json::from_value::<Pinfile>(json).unwrap(), pin);
}

#[test]
fn domain_types_reject_invalid_values() {
    let bad_op = json!({ "kind": "operation", "id": "bad_ref", "title": "Bad reference", "component": rs("not_a_component") });
    assert!(Entity::from_raw_map(bad_op.as_object().unwrap().clone()).is_err());

    assert!(EntityId::new("").is_err());
    assert!(FiniteF64::new(f64::NAN).is_err());
    assert!(FiniteF64::new(f64::INFINITY).is_err());
    assert_eq!(FiniteF64::new(-0.0).unwrap(), FiniteF64::new(0.0).unwrap());

    assert!(Visibility::Internal.is_narrower_than(Visibility::Public));
    assert!(!Visibility::Public.is_narrower_than(Visibility::Internal));
    assert!(!Visibility::Internal.is_narrower_than(Visibility::Internal));

    // `kind.id` and `kind:id` both parse, and an id may itself contain `::`.
    for (input, want) in [
        (
            "operation.payment_intents::confirm",
            Some(key(K::Operation, "payment_intents::confirm")),
        ),
        (
            "operation:payment_intents::confirm",
            Some(key(K::Operation, "payment_intents::confirm")),
        ),
        (
            "component:persistence.wal",
            Some(key(K::Component, "persistence.wal")),
        ),
        ("payment_intents::confirm", None),
    ] {
        assert_eq!(EntityKey::from_str(input).ok(), want, "{input}");
    }

    assert!(
        serde_json::from_value::<EffectSpec>(
            json!({ "has": ["blocking"], "forbids": ["blocking"] })
        )
        .is_err()
    );
}

#[test]
fn reverse_indices_and_exact_resolution() {
    let g = Scn::new()
        .cmp("storage")
        .cfg(
            "mode",
            "storage",
            json!({ "set_at": "boot", "values": ["fast", "safe"], "default": "safe" }),
        )
        .op_with(
            "flush",
            "storage",
            json!({ "when": [{ "config": rcfg("mode"), "any_of": ["fast"] }] }),
        )
        .decision(
            "use_wal",
            json!({
                "statement": "WAL", "rationale": "Crash safety",
                "rejected_alternatives": { "rollback_journal": "Slow fsync" },
                "affects": [rc("storage")]
            }),
        )
        .cmp_with("worker", json!({ "statement": "Background job executor" }))
        .req(
            "migrate_req",
            json!({ "statement": "Replace old_worker with worker pool" }),
        )
        .cmp("shared_slug")
        .cmp("legacy_name")
        .iface("legacy_name", "wire")
        .build();

    assert_eq!(
        g.config_dependents_of(&key(K::Config, "mode")),
        vec![key(K::Operation, "flush")]
    );
    assert_eq!(
        g.decisions_for(&key(K::Component, "storage"))
            .into_iter()
            .map(|d| d.key)
            .collect::<Vec<_>>(),
        vec![key(K::Decision, "use_wal")]
    );
    let gates = g.entity_config_gates(&key(K::Operation, "flush"));
    assert_eq!(gates.len(), 1);
    assert_eq!(gates[0].default_value.as_deref(), Some("safe"));
    assert_eq!(gates[0].set_at, Some(ConfigTiming::Boot));

    for (q, want) in [
        ("component.storage", Some(key(K::Component, "storage"))),
        ("worker", Some(key(K::Component, "worker"))),
        (
            "interface.legacy_name",
            Some(key(K::Interface, "legacy_name")),
        ),
        ("shared_slug", Some(key(K::Component, "shared_slug"))),
        ("legacy_name", None),
    ] {
        assert_eq!(
            g.resolve_exact(q).map(|e| e.key.clone()),
            want,
            "query: {q}"
        );
    }
    assert_eq!(
        g.resolve_unique("worker").map(|e| &e.key),
        Ok(&key(K::Component, "worker"))
    );
    assert!(matches!(
        g.resolve_unique("legacy_name"),
        Err(ResolveEntityError::Ambiguous { .. })
    ));
}

#[test]
fn transitive_closure_handles_diamonds_and_cycles() {
    let g = Scn::new()
        .cmp("core")
        .state("s1", "core", "store")
        .state("s2", "core", "store")
        .op_with(
            "d",
            "core",
            json!({ "writes": [rs("s2")], "effects": ["allocates"] }),
        )
        .op_with("b", "core", json!({ "calls": [ro("d")] }))
        .op_with("c", "core", json!({ "calls": [ro("d")] }))
        .op_with(
            "a",
            "core",
            json!({ "reads": [rs("s1")], "calls": [ro("b"), ro("c")] }),
        )
        .op_with("m", "core", json!({ "calls": [ro("n")] }))
        .op_with("n", "core", json!({ "calls": [ro("m")] }))
        .op_with("self_op", "core", json!({ "calls": [ro("self_op")] }))
        .build();

    let diamond = g.transitive_closure_for_op(&key(K::Operation, "a"));
    assert!(!diamond.has_cycle);
    assert_eq!(diamond.direct_reads, BTreeSet::from([key(K::State, "s1")]));
    assert_eq!(diamond.writes, BTreeSet::from([key(K::State, "s2")]));
    assert_eq!(diamond.effects, BTreeSet::from([Effect::Allocates]));

    let mutual = g.transitive_closure_for_op(&key(K::Operation, "m"));
    assert!(mutual.has_cycle);
    assert_eq!(
        mutual.called_ops,
        BTreeSet::from([key(K::Operation, "m"), key(K::Operation, "n")])
    );

    let self_c = g.transitive_closure_for_op(&key(K::Operation, "self_op"));
    assert!(self_c.has_cycle);
    assert_eq!(
        self_c.called_ops,
        BTreeSet::from([key(K::Operation, "self_op")])
    );
}

#[test]
fn bounds_tradeoffs_and_graph_queries() {
    let g = Scn::new()
        .cmp("engine")
        .cmp_with("worker", json!({ "parent": rc("engine") }))
        .cmp_with("postgres", json!({ "external": true }))
        .measure("p99", "engine", "ms")
        .req("low_latency", json!({ "statement": "Fast responses", "bounds": [{ "measure": rmsr("p99"), "op": "<=", "limit": 5.0 }] }))
        .inv("strict_durability", "consistency", &["engine"])
        .tradeoff("lat_vs_dur", json!({
            "statement": "Batch fsync", "rationale": "Group commit", "via": [rc("engine")],
            "sides": [
                { "item": rreq("low_latency"), "direction": "improves", "explanation": "Amortizes disk sync", "measures": [rmsr("p99")] },
                { "item": rinv("strict_durability"), "direction": "degrades", "explanation": "Window before sync" }
            ]
        }))
        .decision("dec_batch", json!({
            "statement": "5ms group commit", "rationale": "Meets p99 target",
            "motivated_by": [rtrd("lat_vs_dur")], "affects": [rc("engine")]
        }))
        .build();

    assert_eq!(
        g.root_components()
            .iter()
            .map(|e| e.key.id.as_str())
            .collect::<Vec<_>>(),
        vec!["engine"]
    );
    assert_eq!(g.bounds_for_measure(&key(K::Measure, "p99")).len(), 1);
    let trd = g
        .tradeoff(&key(K::Tradeoff, "lat_vs_dur"))
        .expect("parsed tradeoff");
    assert_eq!(trd.citing_decisions, vec![key(K::Decision, "dec_batch")]);
    assert_eq!(trd.statement, "Batch fsync");
    assert_eq!(trd.rationale.as_deref(), Some("Group commit"));
    assert_eq!(g.tradeoffs_involving(&key(K::Measure, "p99")).len(), 1);
    let worker_decs = g.decisions_for(&key(K::Component, "worker"));
    assert_eq!(worker_decs.len(), 1);
    assert_eq!(worker_decs[0].key, key(K::Decision, "dec_batch"));
}

#[test]
fn static_checks_and_agent_diagnostics_fire_accurately() {
    let g = Scn::new()
        .sec_packs()
        .cmp("parent")
        .cmp_child("child", "parent", "internal")
        .cmp_with(
            "outsider",
            json!({ "uses": [rc("child")], "forbids": [rc("child")] }),
        )
        .cmp("priv")
        .iface("ext_in", "wire")
        .cfg("cfg", "parent", json!({ "values": ["on", "off"] }))
        .op_with(
            "bad",
            "priv",
            json!({
                "interface": ri("ext_in"), "effects": ["blocking"],
                "when": [{ "config": rcfg("cfg"), "any_of": ["missing"] }]
            }),
        )
        .flow_with(
            "fast_path",
            json!({ "effects": { "forbids": ["blocking"] }, "steps": [step(ro("bad"))] }),
        )
        .inv("scoped_inv", "security", &["priv"])
        .decision(
            "priv_dec",
            json!({
                "statement": "Validate at edge", "rationale": "Zero trust",
                "rejected_alternatives": { "trust_raw": "Unsafe" }, "affects": [rc("priv")]
            }),
        )
        .priv_of("priv", Priv::Privileged)
        .integrity_of(K::Interface, "ext_in", Int::Untrusted)
        .build();

    assert_eq!(
        g.rules(),
        BTreeSet::from([
            Rule::ArchVisibility,
            Rule::ArchForbiddenDep,
            Rule::SpecConfigGate,
            Rule::SecurityTaint,
            Rule::ArchForbiddenEffect,
            Rule::ArchInvariantCoverage,
            Rule::LintUnverifiedInvariant,
        ])
    );

    let enriched = g.enrich_diagnostics(&g.diagnostics);
    let taint = enriched
        .iter()
        .find(|d| d.rule == Rule::SecurityTaint)
        .expect("enriched security/taint");
    assert_eq!(taint.governing_decisions.len(), 1);
    assert!(taint.escalate_hint.contains("trust_raw"));
    assert_eq!(taint.doc, "ael doc security/taint");
}

#[test]
fn call_state_access_and_lint_checks() {
    let g = Scn::new()
        .sec_packs()
        .cmp("a")
        .cmp("b")
        .state_with(
            "secret_store",
            "b",
            "store",
            json!({ "access": "owner_only" }),
        )
        .op("op_b", "b")
        .op_with(
            "op_a",
            "a",
            json!({ "calls": [ro("op_b")], "reads": [rs("secret_store")] }),
        )
        .req("orphan_req", json!({ "statement": "Must be fast" }))
        .assumption("asm_broken", "challenged")
        .priv_of("a", Priv::Untrusted)
        .conf_of(K::State, "secret_store", Conf::Secret)
        .build();

    assert!(g.has_errors());
    assert!(!g.has_rule(Rule::LintChallengedAssumption));
    let ws = Workspace::new(WorkspaceContext::default(), g, Vec::new());
    assert_eq!(
        ws.graph.rules(),
        BTreeSet::from([
            Rule::ArchUndeclaredCall,
            Rule::ArchStateAccess,
            Rule::SecurityTaint,
            Rule::LintOrphanRequirement,
            Rule::LintChallengedAssumption,
        ])
    );
    assert!(
        ws.graph
            .diagnostics
            .iter()
            .filter(|d| d.rule.category() == RuleCategory::Lint)
            .all(|d| d.severity == Severity::Warning)
    );
}

#[test]
fn lint_unverified_measure_flags_only_bounded_measures_without_verifiers() {
    let g = Scn::new()
        .cmp("api")
        .cmp_with("gateway", json!({ "satisfies": [rreq("slo")] }))
        .measure("obs_count", "api", "count")
        .measure("p99_ms", "api", "ms")
        .measure("qps", "api", "req/s")
        .req(
            "slo",
            json!({
                "bounds": [
                    { "measure": rmsr("p99_ms"), "op": "<=", "limit": 200 },
                    { "measure": rmsr("qps"), "op": ">=", "limit": 1000 }
                ]
            }),
        )
        .impl_bind(ibind(
            K::Measure,
            "qps",
            &[],
            vec![],
            vec![VerifierRef::Symbol(SymbolRef::new("bench_qps"))],
        ))
        .build();

    assert_eq!(
        g.entities_with(Rule::LintUnverifiedMeasure),
        vec!["measure.p99_ms"]
    );
}

#[test]
fn unresolved_refs_and_extra_refs_are_validated() {
    let g = Scn::new()
        .cmp_with(
            "a",
            json!({ "uses": [rc("missing_cmp")], "ext_link": rc("missing_ext") }),
        )
        .cmp("a")
        .cmp("b")
        .impl_bind(ibind(
            K::Component,
            "ghost",
            &["src/ghost/**"],
            vec![],
            vec![],
        ))
        .build();

    let dup_msgs = g.msgs_with(Rule::SpecDuplicateId);
    assert_eq!(dup_msgs.len(), 1, "{dup_msgs:?}");
    assert_msgs_contain(&dup_msgs, &["duplicate entity component.a"], "duplicate id");

    let unresolved = g.msgs_with(Rule::SpecUnresolvedRef);
    assert_eq!(unresolved.len(), 3, "{unresolved:?}");
    assert_msgs_contain(
        &unresolved,
        &["missing_cmp", "missing_ext", "ghost"],
        "unresolved ref",
    );
}

#[test]
fn visibility_propagation_cases() {
    let cases: Vec<(&str, Scn, &[&str])> = vec![
        (
            "descendant_of_internal",
            Scn::new()
                .cmp("root")
                .cmp_child("sub", "root", "internal")
                .cmp_child("leaf", "sub", "public")
                .op("leaf::work", "leaf")
                .state_with("leaf::buf", "leaf", "store", json!({ "access": "shared_read" }))
                .cmp_with("sibling", json!({ "parent": rc("root"), "uses": [rc("leaf")] }))
                .op_with("sibling::call_leaf", "sibling", json!({ "calls": [ro("leaf::work")], "reads": [rs("leaf::buf")] }))
                .cmp_with("outsider", json!({ "uses": [rc("leaf")] }))
                .op_with("outsider::call_leaf", "outsider", json!({ "calls": [ro("leaf::work")], "reads": [rs("leaf::buf")] })),
            &["component.outsider", "operation.outsider::call_leaf", "operation.outsider::call_leaf"],
        ),
        (
            "nested_internal",
            Scn::new()
                .cmp("root")
                .cmp_child("sub", "root", "internal")
                .cmp_child("nested_int", "sub", "internal")
                .cmp_child("deep_leaf", "nested_int", "public")
                .cmp_with("root_sibling_bad", json!({ "parent": rc("root"), "uses": [rc("deep_leaf")] }))
                .cmp_with("sub_child_ok", json!({ "parent": rc("sub"), "uses": [rc("deep_leaf")] })),
            &["component.root_sibling_bad"],
        ),
        (
            "orphan_internal_fallback",
            Scn::new()
                .cmp_with("orphan_int", json!({ "parent": rc("missing_parent"), "visibility": "internal", "uses": [rc("orphan_child")] }))
                .cmp_child("orphan_child", "orphan_int", "public")
                .cmp_with("outside_orphan", json!({ "uses": [rc("orphan_child")] })),
            &["component.outside_orphan"],
        ),
    ];

    for (name, scn, want) in cases {
        assert_eq!(
            scn.build().entities_with(Rule::ArchVisibility),
            want,
            "{name}"
        );
    }
}

#[test]
fn hierarchy_helpers_guard_missing_keys_and_prevent_spurious_arch_cascades() {
    let g = Scn::new()
        .cmp_with("real_cmp", json!({ "visibility": "internal" }))
        .op("real_cmp::serve", "real_cmp")
        .state_with(
            "real_cmp::secret",
            "real_cmp",
            "store",
            json!({ "access": "owner_only" }),
        )
        .op_with(
            "ghost::call",
            "ghost",
            json!({ "calls": [ro("real_cmp::serve")], "reads": [rs("real_cmp::secret")] }),
        )
        .cmp_with("orphan_child", json!({ "parent": rc("ghost_parent") }))
        .build();

    let orphan_child = key(K::Component, "orphan_child");
    let ghost_parent = key(K::Component, "ghost_parent");
    assert_eq!(g.owning_component(&key(K::Operation, "ghost::call")), None);
    assert_eq!(g.component_ancestors(&orphan_child), vec![orphan_child]);
    assert!(g.component_ancestors(&ghost_parent).is_empty());
    assert!(g.component_subtree(&ghost_parent).is_empty());
    assert_eq!(g.rules(), BTreeSet::from([Rule::SpecUnresolvedRef]));
}

#[test]
fn arch_forbids_effects_and_invariant_coverage_cases() {
    let g_forbid = Scn::new()
        .cmp_with("parent_a", json!({ "forbids": [rc("parent_b")] }))
        .cmp_with(
            "child_a",
            json!({ "parent": rc("parent_a"), "uses": [rc("child_b")] }),
        )
        .cmp("parent_b")
        .cmp_with("child_b", json!({ "parent": rc("parent_b") }))
        .build();
    assert_eq!(
        g_forbid.entities_with(Rule::ArchForbiddenDep),
        vec!["component.child_a"]
    );

    let g_inv = Scn::new()
        .cmp("storage")
        .inv("sec_inv", "security", &["storage"])
        .flow_with(
            "flow_inv",
            json!({ "preserves": [rinv("sec_inv")], "steps": [step(rc("storage"))] }),
        )
        .build();
    assert!(g_inv.entities_with(Rule::ArchInvariantCoverage).is_empty());

    let effect_cases: Vec<(&str, Scn, &[&str], &[&str])> = vec![
        (
            "component_step_does_not_inherit_owned_op_effects",
            Scn::new()
                .cmp("storage")
                .op_with("flush", "storage", json!({ "effects": ["blocking"] }))
                .flow_with("flow_eff", json!({ "effects": { "forbids": ["blocking"] }, "steps": [step(rc("storage"))] })),
            &[],
            &[],
        ),
        (
            "flow_on_error_forbidden_effect",
            Scn::new()
                .cmp("a")
                .cmp("b")
                .op_with("launder", "a", json!({ "effects": ["unsafe"] }))
                .flow_with("on_err_flow", json!({
                    "effects": { "forbids": ["unsafe"] },
                    "steps": [step_err(rc("a"), ro("launder")), step(rc("b")), step(json!("prose step"))]
                })),
            &["flow.on_err_flow"],
            &["operation.launder"],
        ),
        (
            "op_callee_and_nested_flow_forbidden_effects",
            Scn::new()
                .cmp("core")
                .op_with("disk_sync", "core", json!({ "effects": ["io", "blocking"] }))
                .op_with("hot_loop", "core", json!({ "calls": [ro("disk_sync")], "effects": { "has": ["allocates"], "forbids": ["blocking", "io"] } }))
                .flow_with("inner_io", json!({ "effects": ["io"], "steps": [step(json!("write bytes"))] }))
                .flow_with("outer_pure", json!({ "effects": { "forbids": ["io"] }, "steps": [step(rf("inner_io"))] })),
            &["flow.outer_pure", "operation.hot_loop"],
            &["operation.disk_sync", "flow.inner_io"],
        ),
    ];

    for (name, scn, want, needles) in effect_cases {
        let g = scn.build();
        assert_eq!(g.entities_with(Rule::ArchForbiddenEffect), want, "{name}");
        assert_msgs_contain(&g.msgs_with(Rule::ArchForbiddenEffect), needles, name);
    }
}

#[test]
fn security_taint_cases() {
    let base_flow = Scn::new()
        .sec_packs()
        .cmp("edge")
        .cmp("mid")
        .cmp("priv")
        .cmp("storage")
        .iface("ext_in", "wire")
        .op_with("ingest", "storage", json!({ "interface": ri("ext_in") }))
        .op("clean", "storage")
        .op("sanitize", "mid")
        .op("priv_op", "priv")
        .state("secure_st", "priv", "store")
        .op_with("priv_write", "priv", json!({ "writes": [rs("secure_st")] }))
        .inv("sec_inv", "security", &["storage"])
        .inv("mid_inv", "security", &["mid"])
        .priv_of("edge", Priv::Untrusted)
        .priv_of("priv", Priv::Privileged)
        .integrity_of(K::Interface, "ext_in", Int::Untrusted)
        .conf_of(K::State, "secure_st", Conf::Secret)
        .sanitizes("clean", &["sec_inv"])
        .sanitizes("sanitize", &["mid_inv"]);

    let pack_gate = Scn::new()
        .sec_packs()
        .cmp("priv")
        .iface("ext_in", "wire")
        .op_with("sink", "priv", json!({ "interface": ri("ext_in") }))
        .priv_of("priv", Priv::Privileged)
        .integrity_of(K::Interface, "ext_in", Int::Untrusted);

    let base_orth = Scn::new()
        .sec_packs()
        .cmp("edge")
        .cmp("vault")
        .state_with(
            "vault::raw_secret",
            "vault",
            "store",
            json!({ "access": "shared_read" }),
        )
        .inv("redact_secrets", "security", &["edge"])
        .op_with(
            "edge::read_secret",
            "edge",
            json!({ "reads": [rs("vault::raw_secret")] }),
        )
        .priv_of("edge", Priv::Untrusted)
        .data_sec(K::State, "vault::raw_secret", Int::Untrusted, Conf::Secret);

    let cases: Vec<(&str, Scn, &[&str], &[&str])> = vec![
        ("pack_disabled_suppresses_taint", pack_gate.clone().without_packs(), &[], &[]),
        ("pack_enabled_fires_taint", pack_gate, &["operation.sink"], &[]),
        ("flow_untrusted_op_to_priv_cmp", base_flow.clone().flow("f", &[step(ro("ingest")), step(rc("priv"))]), &["flow.f"], &[]),
        ("flow_untrusted_cmp_to_priv_cmp", base_flow.clone().flow("f", &[step(rc("edge")), step(rc("priv"))]), &["flow.f"], &[]),
        ("flow_untrusted_via_mid_to_priv_write", base_flow.clone().flow("f", &[step(ro("ingest")), step(rc("mid")), step(ro("priv_write"))]), &["flow.f"], &[]),
        ("flow_sanitized_before_priv_clean", base_flow.clone().flow("f", &[step(ro("ingest")), step(ro("clean")), step(rc("priv"))]), &[], &[]),
        ("pipeline_priv_before_untrusted_clean", base_flow.clone().flow("f", &[step(rc("priv")), step(rc("edge"))]), &[], &[]),
        (
            "pipeline_repeated_subflow_after_untrusted",
            base_flow.clone().flow("sub_priv", &[step(rc("priv"))]).flow("pipe_repeat", &[step(rf("sub_priv")), step(rc("edge")), step(rf("sub_priv"))]),
            &["flow.pipe_repeat"],
            &[],
        ),
        ("pipeline_untrusted_with_priv_on_error", base_flow.clone().flow("pipe_err", &[step_err(rc("edge"), ro("priv_op"))]), &["flow.pipe_err"], &[]),
        (
            "pipeline_on_error_subflow_via_identity_to_priv",
            base_flow
                .clone()
                .flow("id_sub", &[step(rc("mid"))])
                .flow("rec_handler", &[step(rf("id_sub")), step(rc("priv"))])
                .flow("caller_rec", &[step_err(rc("edge"), rf("rec_handler"))]),
            &["flow.caller_rec"],
            &[],
        ),
        ("recursive_priv_edge_self", base_flow.clone().flow("rec", &[step(rc("priv")), step(rc("edge")), step(rf("rec"))]), &["flow.rec"], &[]),
        ("recursive_self_edge_priv", base_flow.clone().flow("rec", &[step(rf("rec")), step(rc("edge")), step(rc("priv"))]), &["flow.rec"], &[]),
        ("recursive_edge_self_priv", base_flow.clone().flow("rec", &[step(rc("edge")), step(rf("rec")), step(rc("priv"))]), &["flow.rec"], &[]),
        (
            "on_error_retry_over_sanitizer_clean",
            base_flow
                .clone()
                .flow("retry_san", &[step_err(ro("sanitize"), rf("retry_san"))])
                .flow("retry_outer", &[step(rc("edge")), step(rf("retry_san")), step(rc("priv"))]),
            &[],
            &[],
        ),
        (
            "direct_trust_laundering",
            Scn::new()
                .sec_packs()
                .cmp("a")
                .iface("http_in", "wire")
                .state("clean_db", "a", "store")
                .op_with("launder", "a", json!({ "interface": ri("http_in"), "writes": [rs("clean_db")] }))
                .integrity_of(K::Interface, "http_in", Int::Untrusted)
                .integrity_of(K::State, "clean_db", Int::Validated),
            &["operation.launder"],
            &["launders untrusted input"],
        ),
        ("orthogonal_secret_read_by_untrusted_edge", base_orth.clone(), &["operation.edge::read_secret"], &["reads `secret` state"]),
        ("orthogonal_secret_read_cleared_by_sanitizer", base_orth.sanitizes("edge::read_secret", &["redact_secrets"]), &[], &[]),
        // H9: untrusted-component operations are taint sources.
        (
            "h9_untrusted_component_ops",
            Scn::new()
                .sec_packs()
                .cmp_with("edge", json!({ "uses": [rc("priv"), rc("mid")] }))
                .cmp_with("mid", json!({ "uses": [rc("priv")] }))
                .cmp("priv")
                .op("priv::sign", "priv")
                .op_with("edge::direct_call", "edge", json!({ "calls": [ro("priv::sign")] }))
                .op("edge::handle", "edge")
                .op("mid::verify", "mid")
                .inv("verify_edge", "security", &["mid"])
                .flow("refined_flow", &[step(ro("edge::handle")), step(rc("priv"))])
                .flow("sanitized_flow", &[step(ro("edge::handle")), step(ro("mid::verify")), step(rc("priv"))])
                .priv_of("edge", Priv::Untrusted)
                .priv_of("priv", Priv::Privileged)
                .sanitizes("mid::verify", &["verify_edge"]),
            &["flow.refined_flow", "operation.edge::direct_call"],
            &[],
        ),
        // H7: privileged op pulling untrusted input through non-sanitizer callees.
        (
            "h7_privileged_op_pulling_untrusted",
            Scn::new()
                .sec_packs()
                .cmp_with("priv", json!({ "uses": [rc("mid")] }))
                .cmp("mid")
                .iface("ext_in", "wire")
                .op_with("mid::fetch_raw", "mid", json!({ "interface": ri("ext_in") }))
                .op_with("mid::fetch_sanitized", "mid", json!({ "calls": [ro("mid::fetch_raw")] }))
                .op_with("priv::pull_raw", "priv", json!({ "calls": [ro("mid::fetch_raw")] }))
                .op_with("priv::pull_clean", "priv", json!({ "calls": [ro("mid::fetch_sanitized")] }))
                .inv("clean_input", "security", &["mid"])
                .priv_of("priv", Priv::Privileged)
                .integrity_of(K::Interface, "ext_in", Int::Untrusted)
                .sanitizes("mid::fetch_sanitized", &["clean_input"]),
            &["operation.priv::pull_raw"],
            &[],
        ),
        // H8: transitive & flow integrity laundering fires on explicit binds only.
        (
            "h8_transitive_and_flow_integrity_laundering",
            Scn::new()
                .sec_packs()
                .cmp("app")
                .iface("ext_in", "wire")
                .state("app::auth_table", "app", "store")
                .state("app::scratch_log", "app", "log")
                .inv("validate_writes", "safety", &["app"])
                .op_with("app::write_auth", "app", json!({ "writes": [rs("app::auth_table")] }))
                .op_with("app::write_scratch", "app", json!({ "writes": [rs("app::scratch_log")] }))
                .op_with("app::sanitized_write", "app", json!({ "calls": [ro("app::write_auth")] }))
                .op_with("app::ingest_scratch", "app", json!({ "interface": ri("ext_in"), "writes": [rs("app::scratch_log")], "calls": [ro("app::write_scratch")] }))
                .op_with("app::ingest_launder_callee", "app", json!({ "interface": ri("ext_in"), "calls": [ro("app::write_auth")] }))
                .op_with("app::ingest_sanitized_callee", "app", json!({ "interface": ri("ext_in"), "calls": [ro("app::sanitized_write")] }))
                .op_with("app::ingest_only", "app", json!({ "interface": ri("ext_in") }))
                .op_with("app::persist_wrapper", "app", json!({ "calls": [ro("app::write_auth")] }))
                .flow("flow_launder_step", &[step(ro("app::ingest_only")), step(ro("app::persist_wrapper"))])
                .flow("flow_launder_on_error", &[step_err(ro("app::ingest_only"), ro("app::write_auth"))])
                .flow("flow_unbound_ok", &[step(ro("app::ingest_only")), step(ro("app::write_scratch"))])
                .flow("flow_sanitized_ok", &[step(ro("app::ingest_only")), step(ro("app::sanitized_write")), step(ro("app::write_auth"))])
                .integrity_of(K::Interface, "ext_in", Int::Untrusted)
                .integrity_of(K::State, "app::auth_table", Int::Trusted)
                .sanitizes("app::sanitized_write", &["validate_writes"]),
            &["flow.flow_launder_on_error", "flow.flow_launder_step", "operation.app::ingest_launder_callee"],
            &[],
        ),
        // M5: untrusted secret interface & transitive callee secret exposure.
        (
            "m5_untrusted_secret_iface_and_transitive_exposure",
            Scn::new()
                .sec_packs()
                .cmp_with("edge", json!({ "uses": [rc("mid")] }))
                .cmp("mid")
                .iface("kms_rpc", "wire")
                .state("mid::api_keys", "mid", "store")
                .inv("redact_out", "security", &["mid"])
                .op_with("edge::direct_kms", "edge", json!({ "interface": ri("kms_rpc") }))
                .op_with("mid::load_keys", "mid", json!({ "reads": [rs("mid::api_keys")] }))
                .op_with("mid::call_kms", "mid", json!({ "interface": ri("kms_rpc") }))
                .op_with("mid::load_redacted", "mid", json!({ "calls": [ro("mid::load_keys")] }))
                .op_with("edge::leak_state", "edge", json!({ "calls": [ro("mid::load_keys")] }))
                .op_with("edge::leak_iface", "edge", json!({ "calls": [ro("mid::call_kms")] }))
                .op_with("edge::safe_call", "edge", json!({ "calls": [ro("mid::load_redacted")] }))
                .priv_of("edge", Priv::Untrusted)
                .conf_of(K::Interface, "kms_rpc", Conf::Secret)
                .conf_of(K::State, "mid::api_keys", Conf::Secret)
                .sanitizes("mid::load_redacted", &["redact_out"]),
            &["operation.edge::direct_kms", "operation.edge::leak_iface", "operation.edge::leak_state"],
            &[],
        ),
        // M6: flow trigger seeds root taint only; subflow invocations start clean.
        (
            "m6_flow_trigger_seeds_root_taint_only",
            Scn::new()
                .sec_packs()
                .cmp("app")
                .cmp("priv")
                .iface("ext_in", "wire")
                .inv("guard_trigger", "security", &["app"])
                .op_with("app::on_webhook", "app", json!({ "interface": ri("ext_in") }))
                .op("app::verify", "app")
                .op("priv::execute", "priv")
                .flow_with("triggered_bad", json!({ "trigger": ro("app::on_webhook"), "steps": [step(ro("priv::execute"))] }))
                .flow_with("triggered_sanitized", json!({ "trigger": ro("app::on_webhook"), "steps": [step(ro("app::verify")), step(ro("priv::execute"))] }))
                .flow("clean_caller", &[step(rf("triggered_bad"))])
                .integrity_of(K::Interface, "ext_in", Int::Untrusted)
                .priv_of("priv", Priv::Privileged)
                .sanitizes("app::verify", &["guard_trigger"]),
            &["flow.triggered_bad"],
            &[],
        ),
    ];

    for (name, scn, want, needles) in cases {
        let g = scn.build();
        assert_eq!(g.entities_with(Rule::SecurityTaint), want, "{name}");
        assert_msgs_contain(&g.msgs_with(Rule::SecurityTaint), needles, name);
        if name == "orthogonal_secret_read_by_untrusted_edge" {
            let st_key = key(K::State, "vault::raw_secret");
            assert_eq!(g.data_integrity(&st_key), Int::Untrusted);
            assert_eq!(g.data_confidentiality(&st_key), Conf::Secret);
        }
    }
}

#[test]
fn flow_taint_memoization_bounds_for_acyclic_and_cyclic_diamonds() {
    let levels = 16usize;
    let mut acyclic = Scn::new()
        .sec_packs()
        .cmp("leaf")
        .flow("lvl_0", &[step(rc("leaf"))]);
    for lvl in 1..=levels {
        let child = format!("lvl_{}", lvl - 1);
        acyclic = acyclic.flow(&format!("lvl_{lvl}"), &[step(rf(&child)), step(rf(&child))]);
    }
    let g_acyclic = acyclic.build();
    let top_acyclic = key(K::Flow, &format!("lvl_{levels}"));
    let (sinks, eval_count) =
        TaintSolver::new(&g_acyclic).solve([FlowState::new(top_acyclic.clone(), Taint::Clean)]);
    assert!(!sinks.contains_key(&FlowState::new(top_acyclic, Taint::Clean)));
    assert_eq!(
        eval_count,
        levels + 1,
        "acyclic diamond took {eval_count} evaluations"
    );

    let cyc_levels = 32usize;
    let top_name = format!("cyc_{cyc_levels}");
    let build_cyclic = |taint_leaf: bool| {
        let leaf = if taint_leaf { "edge" } else { "mid" };
        let mut s = Scn::new()
            .sec_packs()
            .cmp("edge")
            .cmp("mid")
            .cmp("priv")
            .priv_of("edge", Priv::Untrusted)
            .priv_of("priv", Priv::Privileged)
            .flow("cyc_0", &[step(rc(leaf)), step(rf(&top_name))]);
        for lvl in 1..=cyc_levels {
            let child = format!("cyc_{}", lvl - 1);
            let mut steps = vec![step(rf(&child)), step(rf(&child))];
            if taint_leaf && lvl == cyc_levels {
                steps.push(step(rc("priv")));
            }
            s = s.flow(&format!("cyc_{lvl}"), &steps);
        }
        s.build()
    };

    let top_cyc = key(K::Flow, &top_name);
    let g_clean = build_cyclic(false);
    assert!(!g_clean.has_rule(Rule::SecurityTaint));
    let (w_clean, eval_clean) =
        TaintSolver::new(&g_clean).solve([FlowState::new(top_cyc.clone(), Taint::Clean)]);
    assert!(!w_clean.contains_key(&FlowState::new(top_cyc.clone(), Taint::Clean)));
    assert!(
        eval_clean <= 4 * (cyc_levels + 1),
        "clean cyclic took {eval_clean}"
    );

    let g_tainted = build_cyclic(true);
    assert!(
        g_tainted.has_rule(Rule::SecurityTaint),
        "{:#?}",
        g_tainted.diagnostics
    );
    let (w_tainted, eval_tainted) =
        TaintSolver::new(&g_tainted).solve([FlowState::new(top_cyc.clone(), Taint::Clean)]);
    assert!(w_tainted.contains_key(&FlowState::new(top_cyc, Taint::Clean)));
    assert!(
        eval_tainted > cyc_levels + 1 && eval_tainted <= 6 * (cyc_levels + 1),
        "tainted cyclic took {eval_tainted}"
    );
}

#[test]
fn impl_binding_deserializes_unified_slots_kcl_json() {
    // `code`/`verifiers`/`gaps` are the three uniform slots; refs are deduplicated and
    // sorted per slot before they reach the graph.
    let binding: ImplBinding = serde_json::from_value(json!({
        "target": rc("payments"),
        "code": [
            { "kind": "glob", "pattern": "src/payments/**" },
            { "kind": "file", "path": "src/payments/mod.rs" },
            { "kind": "file", "path": "src/payments/confirm.rs" },
            { "kind": "symbol", "name": "A" },
            { "kind": "symbol", "name": "B", "file": "src/b.rs" },
        ],
        "verifiers": [
            { "kind": "symbol", "name": "t1" },
            { "kind": "symbol", "name": "bench_confirm", "file": "benches/confirm.rs" },
            { "kind": "label", "tag": "g1" },
            { "kind": "label", "tag": "g2" },
            { "kind": "file", "path": "fuzz/f.rs" },
            { "kind": "file", "path": "clippy.toml" },
        ],
    }))
    .unwrap();
    let op_binding: ImplBinding = serde_json::from_value(json!({
        "target": ro("payments::confirm"),
        "code": [
            { "kind": "symbol", "name": "confirm_payment" },
            { "kind": "file", "path": "src/payments/confirm.rs" },
            { "kind": "label", "tag": "l1" },
            { "kind": "label", "tag": "l2" },
        ],
    }))
    .unwrap();
    let pkg_binding: ImplBinding = serde_json::from_value(json!({
        "target": rc("tanstack_query"),
        "code": [
            { "kind": "package", "name": "@tanstack/react-query", "purpose": "Client data cache" },
        ],
    }))
    .unwrap();

    let g = Scn::new()
        .cmp("payments")
        .op("payments::confirm", "payments")
        .cmp_with("tanstack_query", json!({ "external": true }))
        .impl_bind(binding)
        .impl_bind(op_binding)
        .impl_bind(pkg_binding)
        .build();
    assert!(!g.has_errors(), "got {:?}", g.diagnostics);
    let k = key(K::Component, "payments");
    assert_eq!(g.owned_globs(&k), vec!["src/payments/**"]);
    assert_eq!(
        g.file_refs(&k),
        vec![
            &FileRef::new("src/payments/confirm.rs"),
            &FileRef::new("src/payments/mod.rs")
        ]
    );
    assert_eq!(
        g.symbol_refs(&k),
        vec![&SymbolRef::new("A"), &SymbolRef::in_file("B", "src/b.rs")]
    );
    assert_eq!(
        g.label_refs(&k),
        ["g1", "g2"].map(LabelRef::new).iter().collect::<Vec<_>>()
    );
    assert_eq!(
        g.verifiers_for(&k)
            .iter()
            .map(|c| c.kind)
            .collect::<Vec<_>>(),
        [
            VerifierKind::Symbol,
            VerifierKind::Symbol,
            VerifierKind::Label,
            VerifierKind::Label,
            VerifierKind::File,
            VerifierKind::File
        ]
    );
    let op_k = key(K::Operation, "payments::confirm");
    assert_eq!(
        g.code_label_refs(&op_k),
        ["l1", "l2"].map(LabelRef::new).iter().collect::<Vec<_>>()
    );
    let pkg_k = key(K::Component, "tanstack_query");
    let packages = g.packages(&pkg_k);
    assert_eq!(packages.len(), 1);
    assert_eq!(packages[0].name, "@tanstack/react-query");
    assert_eq!(
        g.package_purpose(&pkg_k, "@tanstack/react-query"),
        Some("Client data cache")
    );
    assert!(g.owned_globs(&pkg_k).is_empty());
}

#[test]
fn code_variants_are_validated_per_target_kind() {
    let g = Scn::new()
        .cmp("core")
        .cmp_with("ext", json!({ "external": true }))
        .op("core::run", "core")
        .impl_bind(ibind(
            K::Component,
            "core",
            &["src/core/**"],
            vec![
                code_file("src/core/mod.rs"),
                code_sym("Core"),
                code_label("bad-label"),
                code_package("bad-pkg"),
            ],
            vec![],
        ))
        .impl_bind(ibind(
            K::Component,
            "ext",
            &[],
            vec![code_package("@ext/lib"), code_file("src/ext.rs")],
            vec![],
        ))
        .impl_bind(ibind(
            K::Operation,
            "core::run",
            &[],
            vec![
                code_sym("run"),
                code_file("src/core/run.rs"),
                code_label("run-entry"),
                code_glob("src/core/**"),
                code_package("bad-op-pkg"),
            ],
            vec![],
        ))
        .build();

    let invalid_entities: BTreeSet<String> =
        g.entities_with(Rule::SpecInvalidBind).into_iter().collect();
    assert_eq!(
        invalid_entities,
        BTreeSet::from([
            "component.core".to_string(),
            "component.ext".to_string(),
            "operation.core::run".to_string()
        ])
    );
    assert_msgs_contain(
        &g.msgs_with(Rule::SpecInvalidBind),
        &[
            "entry `label` is not valid for an internal component",
            "entry `package` is not valid for an internal component",
            "entry `file` is not valid for an external component",
            "entry `glob` is not valid for an operation",
            "entry `package` is not valid for an operation",
        ],
        "code variant validation",
    );

    let core_k = key(K::Component, "core");
    assert_eq!(g.owned_globs(&core_k), vec!["src/core/**"]);
    assert_eq!(g.file_refs(&core_k), vec![&FileRef::new("src/core/mod.rs")]);
    assert_eq!(g.symbol_refs(&core_k), vec![&SymbolRef::new("Core")]);
    assert!(g.code_label_refs(&core_k).is_empty());
    assert!(g.packages(&core_k).is_empty());

    let ext_k = key(K::Component, "ext");
    assert_eq!(g.packages(&ext_k).len(), 1);
    assert_eq!(g.packages(&ext_k)[0].name, "@ext/lib");
    assert_eq!(g.code_refs(&ext_k).len(), 1);

    let op_k = key(K::Operation, "core::run");
    assert!(g.owned_globs(&op_k).is_empty());
    assert!(g.packages(&op_k).is_empty());
    assert_eq!(g.code_refs(&op_k).len(), 3);
    assert_eq!(g.code_label_refs(&op_k), vec![&LabelRef::new("run-entry")]);
}

#[test]
fn multi_bind_merge_and_scalar_conflict_detection() {
    let g_ok = Scn::new()
        .sec_packs()
        .cmp("storage")
        .impl_bind(ibind(
            K::Component,
            "storage",
            &["src/storage/**"],
            vec![code_sym("StorageEngine")],
            vec![verifier_sym("t1")],
        ))
        .impl_bind(ibind(
            K::Component,
            "storage",
            &["src/storage/**", "src/wal/**"],
            vec![code_sym("Wal")],
            vec![verifier_lbl("g1")],
        ))
        .priv_of("storage", Priv::Privileged)
        .priv_of("storage", Priv::Privileged)
        .build();
    assert!(!g_ok.has_errors(), "got {:?}", g_ok.diagnostics);
    let storage = key(K::Component, "storage");
    assert_eq!(
        g_ok.owned_globs(&storage),
        vec!["src/storage/**", "src/wal/**"]
    );
    assert_eq!(
        g_ok.symbol_refs(&storage),
        vec![&SymbolRef::new("StorageEngine"), &SymbolRef::new("Wal")]
    );
    assert_eq!(g_ok.verifiers_for(&storage).len(), 2);
    assert_eq!(g_ok.component_privilege(&storage), Priv::Privileged);

    for (name, scn, want, needles) in [
        (
            "conflicting_privilege",
            Scn::new()
                .sec_packs()
                .cmp("storage")
                .priv_of("storage", Priv::Privileged)
                .priv_of("storage", Priv::Untrusted),
            &["component.storage"][..],
            &["conflicting `security.Label.privilege`"][..],
        ),
        (
            "conflicting_integrity_and_confidentiality",
            Scn::new()
                .sec_packs()
                .cmp("vault")
                .state("vault::s", "vault", "store")
                .data_sec(K::State, "vault::s", Int::Untrusted, Conf::Public)
                .data_sec(K::State, "vault::s", Int::Validated, Conf::Secret),
            &["state.vault::s", "state.vault::s"],
            &[
                "conflicting `security.Label.integrity`",
                "conflicting `security.Label.confidentiality`",
            ],
        ),
    ] {
        let g = scn.build();
        assert_eq!(g.entities_with(Rule::SpecInvalidBind), want, "{name}");
        assert_msgs_contain(&g.msgs_with(Rule::SpecInvalidBind), needles, name);
    }
}

#[test]
fn invalid_and_unresolved_binds_do_not_mutate_graph() {
    // Invalid `code` variants for the target kind report `spec/invalid-bind` without mutating
    // graph state, while valid sibling entries still merge.
    let g = Scn::new()
        .sec_packs()
        .cmp_with("ext_lib", json!({ "external": true }))
        .cmp("core")
        .iface("api", "wire")
        .op("core::run", "core")
        .inv("safe_inv", "security", &[])
        .impl_bind(ibind(
            K::Invariant,
            "safe_inv",
            &[],
            vec![code_sym("bad_anchor")],
            vec![verifier_sym("test_safe")],
        ))
        .impl_bind(ibind(
            K::Component,
            "ext_lib",
            &["src/ext/**"],
            vec![code_package("@ext/lib")],
            vec![],
        ))
        .impl_bind(ibind(
            K::Operation,
            "core::run",
            &["src/core/**"],
            vec![code_sym("core::run")],
            vec![],
        ))
        .sec_bind(sbind(
            K::Component,
            "core",
            Some(Priv::Privileged),
            Some(Int::Untrusted),
            Some(Conf::Secret),
            &["safe_inv"],
        ))
        .sec_bind(sbind(
            K::Interface,
            "api",
            Some(Priv::Untrusted),
            Some(Int::Untrusted),
            Some(Conf::Public),
            &[],
        ))
        .build();

    assert_eq!(
        g.entities_with(Rule::SpecInvalidBind),
        vec![
            "component.ext_lib",
            "invariant.safe_inv",
            "operation.core::run"
        ]
    );
    assert_msgs_contain(
        &g.msgs_with(Rule::SpecInvalidBind),
        &[
            "`impl.Bind.code` entry `symbol` is not valid for this target",
            "`impl.Bind.code` entry `glob` is not valid for an external component",
            "`impl.Bind.code` entry `glob` is not valid for an operation",
        ],
        "invalid code variants",
    );
    let (inv_k, ext_k, op_k, core_k, iface_k) = (
        key(K::Invariant, "safe_inv"),
        key(K::Component, "ext_lib"),
        key(K::Operation, "core::run"),
        key(K::Component, "core"),
        key(K::Interface, "api"),
    );
    assert!(g.owned_globs(&ext_k).is_empty());
    assert_eq!(g.code_refs(&ext_k).len(), 1);
    assert_eq!(g.packages(&ext_k).len(), 1);
    assert_eq!(g.packages(&ext_k)[0].name, "@ext/lib");
    assert!(g.owned_globs(&op_k).is_empty());
    assert_eq!(g.code_refs(&op_k).len(), 1);
    assert_eq!(g.symbol_refs(&op_k), vec![&SymbolRef::new("core::run")]);
    assert!(g.code_refs(&inv_k).is_empty());
    assert_eq!(g.verifier_refs(&inv_k).len(), 1);
    assert_eq!(g.component_privilege(&core_k), Priv::Privileged);
    assert_eq!(g.data_integrity(&core_k), Int::Trusted);
    assert_eq!(g.data_confidentiality(&core_k), Conf::Internal);
    assert!(g.sanitizes(&core_k).is_empty());
    assert!(!g.has_sanitizes(&core_k, &inv_k));
    assert_eq!(g.data_integrity(&iface_k), Int::Untrusted);
    assert_eq!(g.data_confidentiality(&iface_k), Conf::Public);
    assert_eq!(g.component_privilege(&iface_k), Priv::Internal);

    // An unresolved `security.Label.sanitizes` reports `spec/unresolved-ref` and mutates nothing.
    let g_unres = Scn::new()
        .sec_packs()
        .cmp("auth")
        .op("auth::check", "auth")
        .sanitizes("auth::check", &["does_not_exist"])
        .build();
    let auth_op = key(K::Operation, "auth::check");
    let missing_inv = key(K::Invariant, "does_not_exist");
    assert_eq!(
        g_unres.entities_with(Rule::SpecUnresolvedRef),
        vec!["operation.auth::check"]
    );
    assert!(!g_unres.has_sanitizes(&auth_op, &missing_inv));
    assert!(g_unres.incoming(&missing_inv).is_empty());
    assert!(!g_unres.security_bindings.contains_key(&auth_op));

    // `sanitizes` only accepts security/safety invariants: rejecting one must neither bind it nor
    // mark the invariant covered, even if a `Sanitizes` edge is injected manually.
    let mut g_m8 = Scn::new()
        .sec_packs()
        .cmp("core")
        .op("core::bad_san", "core")
        .op("core::ok_san", "core")
        .inv("eventual_sync", "consistency", &["core"])
        .inv("no_corruption", "safety", &["core"])
        .sanitizes("core::bad_san", &["eventual_sync"])
        .sanitizes("core::ok_san", &["no_corruption"])
        .build();
    let bad_op = key(K::Operation, "core::bad_san");
    let ok_op = key(K::Operation, "core::ok_san");
    let cons_inv = key(K::Invariant, "eventual_sync");
    assert_eq!(
        g_m8.entities_with(Rule::SpecInvalidBind),
        vec!["operation.core::bad_san"]
    );
    assert!(g_m8.msgs_with(Rule::SpecInvalidBind)[0].contains("consistency"));
    assert!(!g_m8.security_bindings.contains_key(&bad_op));
    assert!(!g_m8.has_sanitizes(&bad_op, &cons_inv));
    assert_eq!(g_m8.sanitizes(&ok_op).len(), 1);
    assert_eq!(
        g_m8.entities_with(Rule::ArchInvariantCoverage),
        vec!["invariant.eventual_sync"]
    );

    let fake_edge = Edge {
        src: bad_op.clone(),
        rel: EdgeRel::Sanitizes,
        dst: cons_inv.clone(),
    };
    g_m8.forward
        .entry(bad_op)
        .or_default()
        .push(fake_edge.clone());
    g_m8.reverse
        .entry(cons_inv.clone())
        .or_default()
        .push(fake_edge);
    let mut manual_diags = Vec::new();
    RuleRunner::new(&g_m8, &mut manual_diags).run_all();
    assert!(
        manual_diags
            .iter()
            .any(|d| d.rule == Rule::ArchInvariantCoverage && d.entity.as_ref() == Some(&cons_inv)),
        "{manual_diags:#?}"
    );
}

#[test]
fn diff_renames_deprecations_and_security_axis_breaking_cases() {
    let before = Scn::new()
        .cmp_with(
            "core",
            json!({ "statement": "Core service.", "visibility": "public" }),
        )
        .cmp("legacy")
        .build();
    let after = Scn::new()
        .cmp_with(
            "core_v2",
            json!({ "statement": "Core service.", "visibility": "internal", "uses": [rc("legacy")] }),
        )
        .cmp("legacy")
        .build();

    let diff = before.diff(&after, &[]);
    assert!(matches!(
        diff.changes.first(),
        Some(EntityChange::RenamedEntity { key: k, from_key, .. })
            if k == &key(K::Component, "core_v2") && from_key == &key(K::Component, "core")
    ));
    assert_eq!(
        breaking_field_set(&diff),
        BTreeSet::from([("component.core_v2".to_string(), "visibility".to_string())])
    );

    let e_before = before.entities.get(&key(K::Component, "core")).unwrap();
    let e_after = after.entities.get(&key(K::Component, "core_v2")).unwrap();
    let field_diffs = e_before.diff_fields(e_after);
    assert!(field_diffs.iter().any(|fc| fc.field == "visibility"));

    let mut dep = make_change("change.deprecate_legacy");
    dep.deprecates.push(key(K::Component, "legacy"));
    let dep_diags = dep.evaluate_deprecations(&after, &before);
    assert_eq!(dep_diags.len(), 1);
    assert_eq!(dep_diags[0].rule, Rule::ArchDeprecatedCaller);

    // Security axes, State.phases removal, and M7 default security.Label normalization.
    let sec_base = Scn::new()
        .sec_packs()
        .cmp("svc")
        .iface("rpc", "api")
        .state_with(
            "svc::store",
            "svc",
            "store",
            json!({ "phases": ["draft", "active"] }),
        );
    let sec_defaults = sec_base
        .clone()
        .priv_of("svc", Priv::Internal)
        .data_sec(K::Interface, "rpc", Int::Trusted, Conf::Internal)
        .data_sec(K::State, "svc::store", Int::Trusted, Conf::Internal);
    let sec_non_defaults = sec_base
        .clone()
        .priv_of("svc", Priv::Privileged)
        .data_sec(K::Interface, "rpc", Int::Untrusted, Conf::Secret)
        .data_sec(K::State, "svc::store", Int::Validated, Conf::Public);
    let sec_phase_removed = Scn::new()
        .sec_packs()
        .cmp("svc")
        .iface("rpc", "api")
        .state_with(
            "svc::store",
            "svc",
            "store",
            json!({ "phases": ["active"] }),
        )
        .priv_of("svc", Priv::Privileged)
        .data_sec(K::Interface, "rpc", Int::Validated, Conf::Internal)
        .data_sec(K::State, "svc::store", Int::Trusted, Conf::Internal);

    let five: &[(&str, &str)] = &[
        ("component.svc", "security.privilege"),
        ("interface.rpc", "security.confidentiality"),
        ("interface.rpc", "security.integrity"),
        ("state.svc::store", "security.confidentiality"),
        ("state.svc::store", "security.integrity"),
    ];
    let mut six = five.to_vec();
    six.push(("state.svc::store", "phases"));

    let (g_base, g_def, g_non) = (
        sec_base.build(),
        sec_defaults.build(),
        sec_non_defaults.build(),
    );
    let g_axes_before = sec_base
        .priv_of("svc", Priv::Untrusted)
        .data_sec(K::Interface, "rpc", Int::Untrusted, Conf::Public)
        .data_sec(K::State, "svc::store", Int::Validated, Conf::Secret)
        .build();
    let g_axes_after = sec_phase_removed.build();

    for (name, g_b, g_a, want) in [
        ("m7_add_defaults", &g_base, &g_def, &[][..]),
        ("m7_remove_defaults", &g_def, &g_base, &[]),
        ("m7_absent_to_non_defaults", &g_base, &g_non, five),
        ("m7_non_defaults_to_absent", &g_non, &g_base, five),
        (
            "security_axes_and_phases",
            &g_axes_before,
            &g_axes_after,
            &six,
        ),
    ] {
        let diff = g_b.diff(g_a, &[]);
        let want_set: BTreeSet<_> = want
            .iter()
            .map(|(k, f)| ((*k).to_string(), (*f).to_string()))
            .collect();
        assert_eq!(breaking_field_set(&diff), want_set, "{name}");
    }
}

#[test]
fn diff_bounds_loosening_and_tightening() {
    let build_bounds = |specs: &[&str]| {
        let bounds: Vec<Value> = specs
            .iter()
            .map(|spec| {
                let (expr, workload) = spec
                    .split_once('@')
                    .map_or((*spec, None), |(e, w)| (e, Some(w)));
                let (op, limit) = expr.split_once(' ').unwrap();
                let mut obj = Map::new();
                obj.insert("measure".to_string(), rmsr("p99_latency"));
                obj.insert("op".to_string(), json!(op));
                obj.insert("limit".to_string(), json!(limit.parse::<f64>().unwrap()));
                if let Some(w) = workload {
                    obj.insert("workload".to_string(), json!(w));
                }
                Value::Object(obj)
            })
            .collect();
        Scn::new()
            .cmp("api")
            .measure("p99_latency", "api", "ms")
            .req(
                "latency_sla",
                json!({ "statement": "SLA", "bounds": bounds }),
            )
            .build()
    };

    for (name, before, after, want_breaking) in [
        ("remove_bound", &["<= 300"][..], &[][..], true),
        ("add_bound", &[], &["<= 300"], false),
        (
            "add_second",
            &["<= 300"],
            &["<= 300", ">= 99.9@steady"],
            false,
        ),
        ("upper_loosen", &["<= 300"], &["<= 3000"], true),
        ("upper_tighten", &["<= 300"], &["<= 200"], false),
        ("upper_op_relax", &["< 300"], &["<= 300"], true),
        ("upper_op_tighten", &["<= 300"], &["< 300"], false),
        ("lower_loosen", &[">= 99.9"], &[">= 99.0"], true),
        ("lower_tighten", &[">= 99.9"], &[">= 99.99"], false),
        ("lower_op_relax", &["> 100"], &[">= 100"], true),
        ("eq_op_relax", &["== 1"], &["<= 1"], true),
        ("workload_narrow", &["<= 300"], &["<= 300@peak"], true),
        ("workload_widen", &["<= 300@peak"], &["<= 300"], false),
    ] {
        let diff = build_bounds(before).diff(&build_bounds(after), &[]);
        let want = if want_breaking {
            BTreeSet::from([("requirement.latency_sla".to_string(), "bounds".to_string())])
        } else {
            BTreeSet::new()
        };
        assert_eq!(breaking_field_set(&diff), want, "{name}");
    }
}

#[rstest]
#[case::no_fields(json!({}), ModelParseError::EmptyRegime)]
#[case::only_unset_fields(json!({ "mode": null }), ModelParseError::EmptyRegime)]
#[case::no_values(json!({ "mode": [] }), ModelParseError::EmptyRegimeField("mode".into()))]
fn regime_rejects_conditions_that_match_nothing_or_everything(
    #[case] raw: Value,
    #[case] want: ModelParseError,
) {
    let error = serde_json::from_value::<Regime>(raw).unwrap_err();
    assert_eq!(error.to_string(), want.to_string());
}

#[test]
fn regime_order_does_not_depend_on_source_order() {
    let invariant = |holds_in: Value| {
        make_entity(
            K::Invariant,
            "durable",
            json!({ "scope": [rc("wal")], "holds_in": holds_in }),
        )
    };
    let written = invariant(json!([
        { "sync": ["full", "extra"], "mode": ["wal"], "unset": null },
        { "mode": ["delete"] },
        { "mode": ["wal"], "sync": ["extra", "full"] }
    ]));
    assert_eq!(
        serde_json::to_value(written.holds_in()).unwrap(),
        json!([{ "mode": ["delete"] }, { "mode": ["wal"], "sync": ["extra", "full"] }])
    );
    assert_eq!(
        written,
        invariant(json!([{ "mode": ["delete"] }, { "sync": ["extra", "full"], "mode": ["wal"] }]))
    );
}

#[rstest]
#[case::condition_added(json!(null), json!([{ "mode": ["wal"] }]), true)]
#[case::condition_removed(json!([{ "mode": ["wal"] }]), json!(null), false)]
#[case::value_removed(json!([{ "sync": ["full", "extra"] }]), json!([{ "sync": ["extra"] }]), true)]
#[case::value_added(json!([{ "sync": ["extra"] }]), json!([{ "sync": ["full", "extra"] }]), false)]
#[case::field_added(json!([{ "mode": ["wal"] }]), json!([{ "mode": ["wal"], "sync": ["full"] }]), true)]
#[case::field_removed(json!([{ "mode": ["wal"], "sync": ["full"] }]), json!([{ "mode": ["wal"] }]), false)]
#[case::regime_removed(json!([{ "mode": ["wal"] }, { "mode": ["delete"] }]), json!([{ "mode": ["wal"] }]), true)]
#[case::regime_added(json!([{ "mode": ["wal"] }]), json!([{ "mode": ["wal"] }, { "mode": ["delete"] }]), false)]
#[case::regimes_merged(json!([{ "mode": ["wal"] }, { "mode": ["delete"] }]), json!([{ "mode": ["wal", "delete"] }]), false)]
#[case::regime_replaced(json!([{ "mode": ["wal"] }]), json!([{ "mode": ["delete"] }]), true)]
fn diff_breaks_only_when_a_guarantee_covers_less(
    #[case] before: Value,
    #[case] after: Value,
    #[case] breaking: bool,
    #[values((K::Invariant, "safety"), (K::Constraint, "policy"))] target: (K, &str),
) {
    let (kind, category) = target;
    let graph = |holds_in: Value| {
        Scn::new()
            .cmp("core")
            .entity(
                kind,
                "rule",
                json!({ "category": category, "scope": [rc("core")], "holds_in": holds_in }),
            )
            .build()
    };
    let diff = graph(before).diff(&graph(after), &[]);
    assert_eq!(diff.changes.len(), 1, "the change is always listed");
    let field = (key(kind, "rule").to_string(), "holds_in".to_string());
    assert_eq!(breaking_field_set(&diff).contains(&field), breaking);
}

#[test]
fn diff_ignores_reordered_regimes_and_values() {
    let graph = |holds_in: Value| {
        Scn::new()
            .cmp("core")
            .entity(
                K::Invariant,
                "rule",
                json!({ "scope": [rc("core")], "holds_in": holds_in }),
            )
            .build()
    };
    let diff = graph(json!([{ "mode": ["a", "b"] }, { "mode": ["c"] }])).diff(
        &graph(json!([{ "mode": ["c"] }, { "mode": ["b", "a"] }])),
        &[],
    );
    assert!(diff.changes.is_empty());
}

#[test]
fn waiver_rule_is_strict_explicit_slug_only() {
    use WaiverRule as WR;
    let g = Scn::new().cmp("core").build();
    let core_k = key(K::Component, "core");

    let valid: WR = serde_json::from_value(json!("arch/visibility")).unwrap();
    assert_eq!(valid, WR::Rule(Rule::ArchVisibility));
    assert_eq!(
        serde_json::to_value(&valid).unwrap(),
        json!("arch/visibility")
    );
    assert!(valid.validate("change.ok", None).is_none());

    for (raw, expect_unknown) in [
        ("arch", true),
        ("drift/*", true),
        ("*", true),
        ("bogus/not-a-rule", true),
        ("lint/unused-regime-field", false),
        ("spec/invalid-waiver", false),
        ("arch/deprecated-caller", false),
        ("bind/unbound-file", false),
        ("bind/unbound-symbol", false),
    ] {
        let parsed: WR = serde_json::from_value(json!(raw)).unwrap();
        if expect_unknown {
            assert_eq!(parsed, WR::Unknown(raw.to_string()));
        } else {
            assert!(matches!(parsed, WR::Rule(r) if !r.is_waivable()));
        }
        let d = parsed.validate("change.bad", None).unwrap();
        assert_eq!(d.rule, Rule::SpecInvalidWaiver, "{raw}");
    }

    assert!(serde_json::from_value::<WR>(json!({ "kind": "invariant", "id": "safe" })).is_err());

    let mut chg = make_change("change.strict_waivers");
    chg.waivers = vec![
        waiver(WR::Rule(Rule::ArchVisibility), vec![core_k.clone()]),
        waiver(WR::Unknown("lint/*".to_string()), vec![core_k.clone()]),
        waiver(WR::Rule(Rule::ArchDeprecatedCaller), vec![core_k]),
        waiver(WR::Rule(Rule::ArchForbiddenDep), vec![]),
    ];
    let ws = Workspace {
        graph: g,
        active_changes: vec![chg],
        ..Workspace::default()
    };
    let diags = ws.validate_changes();
    assert_eq!(diags, ws.active_changes[0].validate_against(&ws.graph));
    let invalid: Vec<&str> = diags
        .iter()
        .filter(|d| d.rule == Rule::SpecInvalidWaiver)
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(invalid.len(), 3, "{diags:#?}");
    assert_msgs_contain(&invalid, &["empty `scope`"], "empty scope waiver");
}

#[test]
fn challenged_assumptions_and_apply_waivers() {
    use WaiverRule as WR;
    let g = Scn::new()
        .cmp("caller")
        .assumption("old_asm", "challenged")
        .assumption("untracked_asm", "challenged")
        .build();
    let (asm_old, asm_untracked, caller) = (
        key(K::Assumption, "old_asm"),
        key(K::Assumption, "untracked_asm"),
        key(K::Component, "caller"),
    );

    let mut chg = make_change("change.migrate");
    chg.motivated_by = vec![asm_old];
    chg.waivers = vec![
        waiver(WR::Rule(Rule::ArchForbiddenDep), vec![caller.clone()]),
        waiver(WR::Rule(Rule::LintUnverifiedMeasure), vec![caller.clone()]),
        waiver(WR::Rule(Rule::SpecUnresolvedRef), vec![caller.clone()]),
    ];

    let mut ws = Workspace {
        graph: g,
        active_changes: vec![chg],
        ..Workspace::default()
    };

    let asm_diags = ws.evaluate_challenged_assumptions();
    assert_eq!(asm_diags.len(), 1);
    assert_eq!(asm_diags[0].rule, Rule::LintChallengedAssumption);
    assert_eq!(asm_diags[0].entity, Some(asm_untracked.clone()));

    ws.active_changes[0].motivated_by.push(asm_untracked);
    assert!(ws.evaluate_challenged_assumptions().is_empty());

    let mut diags = vec![
        Diagnostic::new(Rule::ArchForbiddenDep, "temp dep").with_entity(caller.clone()),
        Diagnostic::new(Rule::SpecUnresolvedRef, "unresolved").with_entity(caller),
    ];
    let report = ws.apply_waivers(&mut diags);
    assert_eq!(report.waived.len(), 1);
    assert_eq!(report.waived[0].diagnostic.rule, Rule::ArchForbiddenDep);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].rule, Rule::SpecUnresolvedRef);
    assert!(
        report
            .unused_waivers
            .iter()
            .any(|u| u.rule == WR::Rule(Rule::LintUnverifiedMeasure))
    );

    // Canonical `Workspace::new` static validation emits unaddressed challenged assumptions and
    // invalid waivers exactly once, and omits addressed challenged assumptions.
    let g2 = Scn::new()
        .cmp("core")
        .assumption("addressed", "challenged")
        .assumption("unaddressed", "challenged")
        .build();
    let mut migrate = make_change("change.migrate");
    migrate.motivated_by = vec![key(K::Assumption, "addressed")];
    migrate.waivers = vec![waiver(
        WR::Unknown("spec/*".to_string()),
        vec![key(K::Component, "core")],
    )];
    let validated = Workspace::new(WorkspaceContext::default(), g2, vec![migrate]);
    let challenged: Vec<_> = validated
        .graph
        .diagnostics
        .iter()
        .filter(|d| d.rule == Rule::LintChallengedAssumption)
        .collect();
    assert_eq!(challenged.len(), 1, "{challenged:#?}");
    assert_eq!(
        challenged[0].entity,
        Some(key(K::Assumption, "unaddressed"))
    );
    let invalid_waivers: Vec<_> = validated
        .graph
        .diagnostics
        .iter()
        .filter(|d| d.rule == Rule::SpecInvalidWaiver)
        .collect();
    assert_eq!(invalid_waivers.len(), 1, "{invalid_waivers:#?}");
}

#[test]
fn component_use_rules_and_target_keyed_diff() {
    // A bare ref stays a bare ref.
    let bare: ComponentUse = serde_json::from_value(rc("rdb")).unwrap();
    assert!(bare.is_bare());
    assert_eq!(wire(&bare), rc("rdb"));

    // A valid Use referencing a child-subtree interface and owned parts passes with zero errors.
    let ent = make_entity;
    let cmp_persistence = ent(K::Component, "persistence", json!({}));
    let cmp_rdb = ent(
        K::Component,
        "rdb",
        json!({ "parent": rc("persistence"), "implements": [ri("rdb_format")] }),
    );
    let cmp_secret_internal = ent(
        K::Component,
        "rdb_internal",
        json!({ "parent": rc("persistence"), "visibility": "internal" }),
    );
    let cmp_other = ent(
        K::Component,
        "other",
        json!({ "implements": [ri("other_api")] }),
    );
    let iface_rdb = ent(K::Interface, "rdb_format", json!({ "mechanism": "format" }));
    let iface_other = ent(K::Interface, "other_api", json!({ "mechanism": "api" }));
    let op_bgsave = ent(
        K::Operation,
        "rdb::bgsave",
        json!({ "component": rc("rdb") }),
    );
    let op_internal = ent(
        K::Operation,
        "rdb_internal::raw_fd",
        json!({ "component": rc("rdb_internal") }),
    );
    let op_other = ent(
        K::Operation,
        "other::ping",
        json!({ "component": rc("other") }),
    );
    let st_shared = ent(
        K::State,
        "rdb::snapshot_buf",
        json!({ "component": rc("rdb"), "form": "store", "access": "shared_read" }),
    );
    let st_private = ent(
        K::State,
        "rdb::private_lock",
        json!({ "component": rc("rdb"), "form": "model", "access": "owner_only" }),
    );
    let okay_use = json!({
        "target": rc("persistence"),
        "purpose": "Streams RDB snapshots from the persistence subtree.",
        "via": [ri("rdb_format")],
        "parts": [ro("rdb::bgsave"), rs("rdb::snapshot_buf")],
    });
    let cmp_repl_ok = ent(
        K::Component,
        "replication",
        json!({ "uses": [okay_use.clone()] }),
    );

    let base = vec![
        cmp_persistence.clone(),
        cmp_rdb.clone(),
        cmp_secret_internal.clone(),
        cmp_other.clone(),
        iface_rdb.clone(),
        iface_other.clone(),
        op_bgsave.clone(),
        op_internal.clone(),
        op_other.clone(),
        st_shared.clone(),
        st_private.clone(),
    ];
    let repl_key = EntityKey::new(K::Component, "replication");
    let g_ok = Graph::build(
        [base.clone(), vec![cmp_repl_ok.clone()]].concat(),
        Vec::new(),
    );
    assert!(
        !g_ok.has_errors(),
        "valid subtree Use should pass without errors: {:#?}",
        g_ok.diagnostics
    );
    let out_rels: BTreeSet<(EdgeRel, EntityKey)> = g_ok
        .outgoing(&repl_key)
        .iter()
        .map(|edge| (edge.rel.clone(), edge.dst.clone()))
        .collect();
    for expected in [
        (EdgeRel::Uses, EntityKey::new(K::Component, "persistence")),
        (
            EdgeRel::Consumes,
            EntityKey::new(K::Interface, "rdb_format"),
        ),
        (
            EdgeRel::UsesPart,
            EntityKey::new(K::Operation, "rdb::bgsave"),
        ),
        (
            EdgeRel::UsesPart,
            EntityKey::new(K::State, "rdb::snapshot_buf"),
        ),
    ] {
        assert!(out_rels.contains(&expected), "{expected:?} missing");
    }

    // Duplicate target, wrong via, wrong parts, hidden internal part, forbidden descendant part,
    // and owner_only state part each fire their own rule.
    let cmp_repl_bad = ent(
        K::Component,
        "replication",
        json!({
            "uses": [
                rc("persistence"),
                {
                    "target": rc("persistence"),
                    "purpose": "Duplicate target + invalid via/parts.",
                    "via": [ri("other_api")],
                    "parts": [ro("other::ping"), ro("rdb_internal::raw_fd"), rs("rdb::private_lock")]
                }
            ],
            "forbids": [rc("rdb_internal")]
        }),
    );
    let g_bad = Graph::build([base, vec![cmp_repl_bad]].concat(), Vec::new());
    for (rule, needle) in [
        (Rule::SpecInvalidDependency, "duplicate `uses`"),
        (Rule::SpecInvalidDependency, "not implemented"),
        (Rule::SpecInvalidDependency, "not owned"),
        (Rule::ArchVisibility, "rdb_internal::raw_fd"),
        (Rule::ArchForbiddenDep, "rdb_internal::raw_fd"),
        (Rule::ArchStateAccess, "rdb::private_lock"),
    ] {
        assert!(
            g_bad
                .diagnostics
                .iter()
                .any(|d| d.rule == rule && d.message.contains(needle)),
            "expected `{rule}` mentioning `{needle}`: {:#?}",
            g_bad.diagnostics
        );
    }
    assert!(!Rule::SpecInvalidDependency.is_waivable());

    // Target-keyed diffing: upgrading a bare ref to an annotated Use, and rewording its purpose,
    // are both non-breaking, and only the touched field is reported.
    let amended_fields = |diff: &GraphDiff| -> Vec<String> {
        diff.changes
            .iter()
            .filter_map(|change| match change {
                EntityChange::Amended { key, fields, .. } if key == &repl_key => Some(
                    fields
                        .iter()
                        .map(|field| field.field.clone())
                        .collect::<Vec<_>>(),
                ),
                _ => None,
            })
            .flatten()
            .collect()
    };
    let small = vec![
        cmp_persistence.clone(),
        cmp_rdb.clone(),
        iface_rdb.clone(),
        op_bgsave.clone(),
        st_shared.clone(),
    ];
    let g_bare = Graph::build(
        [
            small.clone(),
            vec![ent(
                K::Component,
                "replication",
                json!({ "uses": [rc("persistence")] }),
            )],
        ]
        .concat(),
        Vec::new(),
    );
    let g_rich_small = Graph::build([small.clone(), vec![cmp_repl_ok]].concat(), Vec::new());
    let diff_upgrade = g_bare.diff(&g_rich_small, &[]);
    assert!(
        diff_upgrade.breaking_changes.is_empty(),
        "upgrading bare ref to ael.Use must be non-breaking: {:#?}",
        diff_upgrade.breaking_changes
    );
    let upgraded = amended_fields(&diff_upgrade);
    for field in ["purpose", "via", "parts"] {
        assert!(
            upgraded.contains(&format!("uses[component.persistence].{field}")),
            "{upgraded:?}"
        );
    }

    let mut reworded = okay_use;
    reworded["purpose"] = json!("Updated purpose wording.");
    let g_edited = Graph::build(
        [
            small,
            vec![ent(
                K::Component,
                "replication",
                json!({ "uses": [reworded] }),
            )],
        ]
        .concat(),
        Vec::new(),
    );
    let diff_edit = g_rich_small.diff(&g_edited, &[]);
    assert!(diff_edit.breaking_changes.is_empty());
    assert_eq!(
        amended_fields(&diff_edit),
        vec!["uses[component.persistence].purpose"]
    );
}

#[test]
fn inherited_forbid_provenance_and_renamed_target_diff() {
    let ent = make_entity;
    let inv_layer = ent(
        K::Invariant,
        "layer_rule",
        json!({
            "statement": "Lower layers never depend on upper layers.",
            "scope": [rc("parent_a")]
        }),
    );
    let cmp_parent = ent(
        K::Component,
        "parent_a",
        json!({
            "forbids": [{
                "target": rc("upper"),
                "per": [rinv("layer_rule")],
                "reason": "Strict downward layering."
            }],
            "preserves": [rinv("layer_rule")]
        }),
    );
    let cmp_child = ent(
        K::Component,
        "child_a",
        json!({
            "parent": rc("parent_a"),
            "uses": [rc("upper_leaf")],
            "forbids": [rc("other"), { "target": rc("other"), "reason": "Duplicate target" }]
        }),
    );
    let g = Graph::build(
        vec![
            inv_layer,
            cmp_parent,
            cmp_child,
            ent(K::Component, "upper", json!({})),
            ent(K::Component, "upper_leaf", json!({ "parent": rc("upper") })),
            ent(K::Component, "other", json!({})),
        ],
        Vec::new(),
    );

    // An inherited forbid reports its origin, its `per` scope, and its reason.
    assert!(
        g.diagnostics.iter().any(|d| {
            d.rule == Rule::ArchForbiddenDep
                && d.message.contains("inherited from `component.parent_a`")
                && d.message.contains("[per: invariant.layer_rule]")
                && d.message.contains("Strict downward layering.")
        }),
        "{:#?}",
        g.diagnostics
    );
    assert!(
        g.diagnostics.iter().any(|d| {
            d.rule == Rule::SpecInvalidDependency && d.message.contains("duplicate `forbids`")
        }),
        "{:#?}",
        g.diagnostics
    );

    // Renaming a target leaves `uses`/`forbids` churn-free: only the newly added
    // forbid reason is reported, and nothing is breaking.
    let net_before = ent(
        K::Component,
        "net",
        json!({
            "uses": [{ "target": rc("rdb"), "purpose": "Reads snapshots." }],
            "forbids": [rc("rdb")]
        }),
    );
    let g_before = Graph::build(
        vec![
            ent(K::Component, "rdb", json!({"statement":"Snapshot store."})),
            net_before,
        ],
        Vec::new(),
    );
    let snapshotter = ent(
        K::Component,
        "snapshotter",
        json!({ "statement":"Snapshot store." }),
    );
    let net_after_rename = ent(
        K::Component,
        "net",
        json!({
            "uses": [{ "target": rc("snapshotter"), "purpose": "Reads snapshots." }],
            "forbids": [{ "target": rc("snapshotter"), "reason": "Documented why forbidden." }]
        }),
    );
    let g_after_rename = Graph::build(vec![snapshotter.clone(), net_after_rename], Vec::new());
    let diff_rename = g_before.diff(&g_after_rename, &[]);
    assert!(
        diff_rename.breaking_changes.is_empty(),
        "rename + adding a forbid reason must not be breaking: {:#?}",
        diff_rename.breaking_changes
    );
    let net_key = key(K::Component, "net");
    let net_fields: Vec<String> = diff_rename
        .changes
        .iter()
        .filter_map(|change| match change {
            EntityChange::Amended { key, fields, .. } if key == &net_key => Some(
                fields
                    .iter()
                    .map(|field| field.field.clone())
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(net_fields, vec!["forbids[component.snapshotter].reason"]);

    // Dropping the forbidden target altogether is still breaking.
    let net_removed = ent(
        K::Component,
        "net",
        json!({
            "uses": [{ "target": rc("snapshotter"), "purpose": "Reads snapshots." }]
        }),
    );
    let diff_removed = g_after_rename.diff(
        &Graph::build(vec![snapshotter, net_removed], Vec::new()),
        &[],
    );
    assert!(
        diff_removed
            .breaking_changes
            .contains(&BreakingChange::FieldChanged {
                key: net_key,
                field: "forbids[component.snapshotter]".to_string(),
            }),
        "{:#?}",
        diff_removed.breaking_changes
    );
}

#[test]
fn decisions_for_invariant_does_not_leak_scope_component_decisions() {
    let g = Scn::new()
        .cmp("ledger")
        .cmp_child("ledger_writer", "ledger", "internal")
        .op("append_entry", "ledger_writer")
        .inv("wal_before_balance", "safety", &["ledger"])
        .req(
            "durable_ledger",
            json!({ "statement": "Committed ledger entries survive crash." }),
        )
        .entity(
            K::Constraint,
            "single_disk",
            json!({
                "category": "platform",
                "statement": "Ledger runs on a single local NVMe volume.",
                "scope": [rc("ledger")]
            }),
        )
        // Affecting `component.ledger` alone must NOT leak onto its scoped invariant.
        .decision(
            "audit_log_format",
            json!({
                "statement": "Emit JSON audit log lines for ledger mutations.",
                "rationale": "Simplifies SIEM ingestion.",
                "rejected_alternatives": { "protobuf_audit": "Requires schema registry." },
                "affects": [rc("ledger")]
            }),
        )
        // Directly affecting the invariant MUST appear.
        .decision(
            "wal_direct_govern",
            json!({
                "statement": "Enforce WAL checksum verification before balance updates.",
                "rationale": "Prevents torn WAL records from mutating balances.",
                "affects": [rinv("wal_before_balance")]
            }),
        )
        // Motivated by the invariant MUST appear even though it affects `component.ledger`.
        .decision(
            "wal_fsync_policy",
            json!({
                "statement": "Fsync WAL segment before updating in-memory balances.",
                "rationale": "Guarantees crash recovery never observes uncommitted balances.",
                "motivated_by": [rinv("wal_before_balance")],
                "affects": [rc("ledger")]
            }),
        )
        .decision(
            "req_driven_wal",
            json!({
                "statement": "Use append-only WAL for ledger durability.",
                "rationale": "Satisfies crash survival requirement.",
                "motivated_by": [rreq("durable_ledger")],
                "affects": [rc("ledger")]
            }),
        )
        .decision(
            "con_driven_io",
            json!({
                "statement": "Avoid multi-disk RAID assumptions in ledger IO.",
                "rationale": "Respects single-volume deployment constraint.",
                "motivated_by": [r(K::Constraint, "single_disk")],
                "affects": [rc("ledger")]
            }),
        )
        .build();

    let deciding = |kind, id| -> Vec<EntityKey> {
        g.decisions_for(&key(kind, id))
            .into_iter()
            .map(|decision| decision.key)
            .collect()
    };
    let inv_key = key(K::Invariant, "wal_before_balance");
    let inv_decs = deciding(K::Invariant, "wal_before_balance");
    assert_eq!(
        inv_decs,
        vec![
            key(K::Decision, "wal_direct_govern"),
            key(K::Decision, "wal_fsync_policy"),
        ],
        "unrelated component.ledger decisions must not leak onto {inv_key}"
    );
    assert_eq!(
        deciding(K::Requirement, "durable_ledger"),
        vec![key(K::Decision, "req_driven_wal")]
    );
    assert_eq!(
        deciding(K::Constraint, "single_disk"),
        vec![key(K::Decision, "con_driven_io")]
    );

    // Component-owned operations still inherit decisions governing their ancestor components.
    let op_decs: BTreeSet<EntityKey> = deciding(K::Operation, "append_entry").into_iter().collect();
    assert!(op_decs.contains(&key(K::Decision, "audit_log_format")));
    assert!(op_decs.contains(&key(K::Decision, "wal_fsync_policy")));

    // The enriched diagnostic carries the doc pointer and exactly the invariant's decisions.
    let diag = Diagnostic::new(
        Rule::VerifyRerunRequired,
        "anchored code preserving wal_before_balance changed",
    )
    .with_entity(inv_key);
    let enriched = g.enrich_diagnostic(&diag);
    assert_eq!(enriched.doc, "ael doc verify/rerun-required");
    assert!(!enriched.escalate_hint.contains("protobuf_audit"));
    assert_eq!(
        enriched
            .governing_decisions
            .iter()
            .map(|decision| decision.key.clone())
            .collect::<Vec<_>>(),
        inv_decs
    );

    // Serde omits an empty `doc` and defaults a missing one cleanly.
    let mut empty_doc_diag = enriched.clone();
    empty_doc_diag.doc.clear();
    let serialized = serde_json::to_value(&empty_doc_diag).expect("serialize AgentDiagnostic");
    assert!(serialized.get("doc").is_none());
    let round_tripped: AgentDiagnostic =
        serde_json::from_value(serialized).expect("deserialize AgentDiagnostic without doc");
    assert_eq!(round_tripped.doc, "");
}

#[test]
fn diff_self_is_empty_and_taint_is_insertion_order_independent() {
    let base = Scn::new()
        .sec_packs()
        .cmp_with("edge", json!({ "uses": [rc("core")] }))
        .cmp("core")
        .inv("authz", "security", &["edge", "core"])
        .op_with("edge::recv", "edge", json!({ "calls": [ro("core::exec")] }))
        .op_with(
            "core::exec",
            "core",
            json!({ "preserves": [rinv("authz")] }),
        )
        .flow("req", &[step(ro("edge::recv")), step(ro("core::exec"))])
        .priv_of("edge", Priv::Untrusted)
        .priv_of("core", Priv::Privileged);

    let g_fwd = base.clone().build();
    let self_diff = g_fwd.diff(&g_fwd, &[]);
    assert!(
        self_diff.changes.is_empty() && self_diff.breaking_changes.is_empty(),
        "diff(G, G) must be empty: {self_diff:?}"
    );

    let mut rev = base;
    rev.entities.reverse();
    rev.sec_binds.reverse();
    let g_rev = rev.build();
    assert_eq!(
        g_fwd.diagnostics, g_rev.diagnostics,
        "diagnostics (including taint fixed point) must be independent of entity/bind insertion order"
    );
}

#[test]
fn deprecated_caller_ignores_forbids_and_affects_edges_but_flags_new_callers() {
    let base = Scn::new()
        .cmp_with("gateway", json!({ "uses": [rc("legacy")] }))
        .cmp("legacy")
        .op_with(
            "gateway::refund",
            "gateway",
            json!({ "calls": [ro("legacy::sign")] }),
        )
        .op("legacy::sign", "legacy")
        .build();

    let mut chg = make_change("change.retire_legacy");
    chg.deprecates = vec![
        key(K::Component, "legacy"),
        key(K::Operation, "legacy::sign"),
    ];

    // Adding `forbids` and an affecting `Decision` targeting the deprecated component must not
    // trigger `arch/deprecated-caller`.
    let live_guarded = Scn::new()
        .cmp_with(
            "gateway",
            json!({
                "uses": [rc("legacy")],
                "forbids": [{ "target": rc("legacy"), "reason": "Retire legacy signer." }]
            }),
        )
        .cmp("legacy")
        .op_with(
            "gateway::refund",
            "gateway",
            json!({ "calls": [ro("legacy::sign")] }),
        )
        .op("legacy::sign", "legacy")
        .decision(
            "retire_legacy_dec",
            json!({
                "statement": "Retire legacy signer.",
                "rationale": "Migrate to KMS.",
                "affects": [rc("legacy")]
            }),
        )
        .build();
    assert!(
        chg.evaluate_deprecations(&live_guarded, &base).is_empty(),
        "forbids/affects edges must not trip arch/deprecated-caller"
    );

    // Adding a genuinely new caller operation MUST still trip `arch/deprecated-caller`.
    let live_new_caller = Scn::new()
        .cmp_with("gateway", json!({ "uses": [rc("legacy")] }))
        .cmp("legacy")
        .op_with(
            "gateway::refund",
            "gateway",
            json!({ "calls": [ro("legacy::sign")] }),
        )
        .op_with(
            "gateway::retry",
            "gateway",
            json!({ "calls": [ro("legacy::sign")] }),
        )
        .op("legacy::sign", "legacy")
        .build();
    let diags = chg.evaluate_deprecations(&live_new_caller, &base);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].rule, Rule::ArchDeprecatedCaller);
    assert_eq!(diags[0].entity, Some(key(K::Operation, "gateway::retry")));
}

#[test]
fn pin_rules_have_fixed_severity_and_waivability() {
    for (rule, severity, waivable) in [
        (Rule::DriftSignatureChanged, Severity::Error, true),
        (Rule::DriftLabelModified, Severity::Error, false),
        (Rule::DriftVerifierModified, Severity::Error, false),
        (Rule::PinInvalid, Severity::Error, false),
        (Rule::PinNeedsUpdate, Severity::Warning, false),
        (Rule::VerifyRerunRequired, Severity::Warning, true),
    ] {
        assert_eq!(rule.default_severity(), severity, "{rule}");
        assert_eq!(rule.is_waivable(), waivable, "{rule}");
        if waivable {
            continue;
        }
        let escalate = rule.guidance().1.to_ascii_lowercase();
        assert!(
            !escalate.contains("add a scoped") && !escalate.contains("add a waiver"),
            "{rule} escalate hint must not suggest adding a waiver: {escalate}"
        );
        let parsed: WaiverRule = rule.as_str().parse().unwrap();
        let diag = parsed
            .validate("chg_bad", None)
            .expect("waiving a non-waivable pin rule must fail spec/invalid-waiver");
        assert_eq!(diag.rule, Rule::SpecInvalidWaiver);
    }
    assert!("drift/stale-anchor".parse::<Rule>().is_err());
}

#[test]
fn statement_edits_route_to_contract_text_changes_while_structural_weakening_breaks() {
    let base = Scn::new()
        .cmp("ledger")
        .inv("wal_flush", "safety", &["ledger"])
        .build();
    let reworded = Scn::new()
        .cmp("ledger")
        .entity(
            K::Invariant,
            "wal_flush",
            json!({
                "category": "safety",
                "statement": "WAL segment is fsynced before acknowledging any write.",
                "scope": [rc("ledger")]
            }),
        )
        .build();
    let diff_copy = base.diff(&reworded, &[]);
    assert!(
        diff_copy.breaking_changes.is_empty(),
        "statement-only edit must not block breaking_changes: {:#?}",
        diff_copy.breaking_changes
    );
    assert_eq!(diff_copy.contract_text_changes.len(), 1);
    assert_eq!(
        diff_copy.contract_text_changes[0].key,
        key(K::Invariant, "wal_flush")
    );
    assert_ne!(
        diff_copy.contract_text_changes[0].before,
        diff_copy.contract_text_changes[0].after
    );

    // Narrowing scope or changing category remains a structural breaking change.
    let weakened = Scn::new()
        .cmp("ledger")
        .entity(
            K::Invariant,
            "wal_flush",
            json!({
                "category": "liveness",
                "statement": "WAL segment is fsynced before acknowledging any write.",
                "scope": []
            }),
        )
        .build();
    let diff_weak = base.diff(&weakened, &[]);
    let breaking = breaking_field_set(&diff_weak);
    assert!(breaking.contains(&("invariant.wal_flush".to_string(), "category".to_string())));
    assert!(breaking.contains(&("invariant.wal_flush".to_string(), "scope".to_string())));
    assert_eq!(diff_weak.contract_text_changes.len(), 1);
}

#[test]
fn declared_gap_leaves_the_bounded_measure_and_verifier_count_independent() {
    let mut binding = ibind(K::Invariant, "latency", &[], vec![], vec![]);
    binding.gaps.push(crate::entity::Gap {
        reason: "No tail latency sample".into(),
    });
    let graph = Scn::new()
        .cmp("api")
        .measure("p99", "api", "ms")
        .entity(
            K::Invariant,
            "latency",
            json!({
                "category":"safety", "scope":[rc("api")],
                "bounds":[{"measure":rmsr("p99"),"op":"<=","limit":200}]
            }),
        )
        .impl_bind(binding)
        .build();
    let invariant = key(K::Invariant, "latency");
    assert!(graph.has_declared_gaps_for(&invariant));
    assert!(!graph.has_verifiers_for(&invariant));
    assert!(
        graph
            .entities_with(Rule::LintUnverifiedInvariant)
            .is_empty()
    );
    assert_eq!(
        graph.entities_with(Rule::LintUnverifiedMeasure),
        ["measure.p99"]
    );
}

#[rstest]
#[case::layered(vec![
    ("caller_root", json!({ "forbids": [
        { "target": rc("target_root"), "reason": "Parent broad" },
        { "target": rc("target_leaf"), "reason": "Parent specific" }
    ] })),
    ("caller_child", json!({ "parent": rc("caller_root"), "forbids": [
        { "target": rc("target_root"), "reason": "Child broad" }
    ] })),
    ("caller_grandchild", json!({ "parent": rc("caller_child") })),
    ("caller_sibling", json!({ "parent": rc("caller_root") })),
    ("caller_override", json!({ "parent": rc("caller_root"), "forbids": [
        { "target": rc("target_mid"), "reason": "Child mid" },
        { "target": rc("target_leaf"), "reason": "First exact" },
        { "target": rc("target_leaf"), "reason": "Duplicate exact" }
    ] })),
    ("self_root", json!({ "forbids": [rc("self_root")] })),
    ("self_child", json!({ "parent": rc("self_root") })),
    ("target_root", json!({})),
    ("target_mid", json!({ "parent": rc("target_root") })),
    ("target_leaf", json!({ "parent": rc("target_mid") })),
    ("unrelated", json!({})),
])]
#[case::cycles(vec![
    ("first", json!({ "parent": rc("second"), "forbids": [rc("target")] })),
    ("second", json!({ "parent": rc("first") })),
    ("target", json!({ "parent": rc("leaf") })),
    ("leaf", json!({ "parent": rc("target") })),
])]
#[case::unresolved(vec![
    ("orphan", json!({ "parent": rc("missing"), "forbids": [rc("missing")] })),
    ("target", json!({})),
])]
fn direct_forbidden_origin_matches_expansion(#[case] components: Vec<(&str, Value)>) {
    let graph = Graph::build(
        components
            .into_iter()
            .map(|(id, body)| make_entity(K::Component, id, body))
            .collect(),
        Vec::new(),
    );
    let expanded = graph.forbidden_component_origins();
    let mut keys: Vec<_> = graph.entities.keys().cloned().collect();
    keys.push(key(K::Component, "missing"));
    keys.push(key(K::Operation, "not_a_component"));
    for source in &keys {
        assert_eq!(
            graph.component_forbids(source).is_empty(),
            expanded
                .get(source)
                .is_none_or(std::collections::BTreeMap::is_empty),
            "{source}",
        );
        for target in &keys {
            assert_eq!(
                graph.forbidden_component_origin(source, target).as_ref(),
                expanded.get(source).and_then(|targets| targets.get(target)),
                "{source} -> {target}",
            );
        }
    }
}

#[test]
fn repository_paths_are_lossless_and_confined() {
    use crate::paths::RepoRelPath;
    for raw in [
        "", "/", "/tmp", "C:x", "c:/x", "a/C:x", r"a\b", "a\0b", "..", "a/../b", ".", "a/./b",
        "a//b", "a/",
    ] {
        assert!(RepoRelPath::try_new(raw).is_err(), "{raw:?}");
        assert!(serde_json::from_value::<RepoRelPath>(serde_json::json!(raw)).is_err());
    }
    let base = RepoRelPath::parse_normalized(r"./src\lib").unwrap();
    assert_eq!(base.as_ref(), "src/lib");
    assert_eq!(
        base.join_checked("mod.rs").unwrap().as_ref(),
        "src/lib/mod.rs"
    );
    assert!(base.join_checked("../secret").is_err());
    assert!(base.join_checked("/absolute").is_err());
    assert!(RepoRelPath::parse_normalized(r".\..\secret").is_err());
}

#[test]
fn pin_schemes_preserve_numeric_wire_and_reject_unknown_versions() {
    use crate::{PinScheme, Pinfile};
    for scheme in [PinScheme::V1, PinScheme::V2] {
        let version = scheme.as_u32();
        assert_eq!(PinScheme::try_from(version), Ok(scheme));
        assert_eq!(
            serde_json::to_value(Pinfile::with_scheme(version)).unwrap(),
            serde_json::json!({"scheme":version})
        );
    }
    assert!(PinScheme::try_from(3).is_err());
}

#[test]
fn pinned_signature_text_round_trips_without_affecting_equality() {
    let with_text = PinnedSignature {
        header_hash: None,
        file: "pkg/load.py".to_string(),
        signature_hash: Some("0123456789abcdef".to_string()),
        signature_text: Some("def load(config)".to_string()),
    };

    let decoded: PinnedSignature =
        serde_json::from_str(&serde_json::to_string(&with_text).unwrap()).unwrap();
    assert_eq!(decoded.signature_text.as_deref(), Some("def load(config)"));

    let without_text = PinnedSignature {
        signature_text: None,
        ..with_text.clone()
    };
    assert_eq!(with_text, without_text);
    assert!(
        !serde_json::to_string(&without_text)
            .unwrap()
            .contains("signature_text")
    );

    let legacy: PinnedSignature =
        serde_json::from_str(r#"{"file":"pkg/load.py","signature_hash":"0123456789abcdef"}"#)
            .unwrap();
    assert_eq!(legacy.signature_text, None);
}

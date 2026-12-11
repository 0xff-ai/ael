//! The system map: every component's boundaries and the rules that apply across them, read from
//! the compiled spec alone.

use ael_model::Workspace;
pub use ael_model::views::{CorpusStatus, MapComponent, MapEffectForbid, MapLockStatus, MapRule};
use askama::Template;
use itertools::Itertools as _;
use serde::{Deserialize, Serialize};

use crate::render::md_cell;

/// The system map: components with what they own and forbid, then the rules across them.
///
/// Wraps [`ael_model::views::MapReport`] transparently on the wire while adding Askama Markdown
/// rendering.
#[derive(
    Debug,
    Clone,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
    derive_more::Deref,
    derive_more::DerefMut,
)]
pub struct MapReport {
    #[serde(flatten)]
    #[deref]
    #[deref_mut]
    pub inner: ael_model::views::MapReport,
}

impl MapReport {
    /// Project the compiled spec, including the healthy entities of a partial workspace.
    #[must_use]
    pub fn from_workspace(ws: &Workspace, lock_status: MapLockStatus) -> Self {
        Self {
            inner: ael_model::views::MapReport::from_workspace(ws, lock_status),
        }
    }

    /// Render the map as Markdown. Its last lines tell an agent what to run next.
    #[must_use]
    pub fn render_markdown(&self) -> String {
        let mut markdown = MapTemplate {
            map: self,
            rule_sections: [
                ("Constraints", &self.constraints),
                ("Invariants", &self.invariants),
            ],
        }
        .render()
        .expect("system map template renders to a string");
        markdown.push('\n');
        markdown
    }
}

trait MapComponentMarkdown {
    fn owns_markdown(&self) -> String;
    fn forbids_markdown(&self) -> String;
}

impl MapComponentMarkdown for MapComponent {
    fn owns_markdown(&self) -> String {
        self.owns
            .iter()
            .format_with(", ", |glob, f| f(&format_args!("`{}`", md_cell(glob))))
            .to_string()
    }

    fn forbids_markdown(&self) -> String {
        self.forbids
            .iter()
            .format_with(", ", |target, f| f(&md_cell(target)))
            .to_string()
    }
}

#[derive(Template)]
#[template(path = "map.md", escape = "none")]
struct MapTemplate<'a> {
    map: &'a MapReport,
    rule_sections: [(&'static str, &'a [MapRule]); 2],
}

#[cfg(test)]
mod tests {
    use ael_model::{Diagnostic, Entity, GlobRef, Graph, ImplBinding, Rule};
    use serde_json::{Value, json};

    use super::*;
    use crate::TokenBudget;
    use crate::schema::{SCHEMA_DIALECT, json_schema_for};

    fn entity(value: Value) -> Entity {
        let mut fields = value.as_object().unwrap().clone();
        fields.entry("title").or_insert_with(|| json!("Fixture"));
        Entity::from_raw_map(fields).unwrap()
    }

    fn component_ref(id: &str) -> Value {
        json!({"kind": "component", "id": id})
    }

    fn hono_workspace() -> Workspace {
        let catalog = [
            ("hono", None, "src/hono.ts"),
            ("adapters", Some("hono"), "src/adapter/**"),
            ("aws_lambda", Some("adapters"), "src/adapter/aws-lambda/**"),
            (
                "cloudflare",
                Some("adapters"),
                "src/adapter/cloudflare-workers/**",
            ),
            ("bun", Some("adapters"), "src/adapter/bun/**"),
            ("client", Some("hono"), "src/client/**"),
            ("context", Some("hono"), "src/context.ts"),
            ("helper", Some("hono"), "src/helper/**"),
            ("jsx", Some("hono"), "src/jsx/**"),
            ("jsx_dom", Some("jsx"), "src/jsx/dom/**"),
            ("middleware", Some("hono"), "src/middleware/**"),
            (
                "auth_middleware",
                Some("middleware"),
                "src/middleware/basic-auth/**",
            ),
            ("cors", Some("middleware"), "src/middleware/cors/**"),
            ("etag", Some("middleware"), "src/middleware/etag/**"),
            ("logger", Some("middleware"), "src/middleware/logger/**"),
            (
                "pretty_json",
                Some("middleware"),
                "src/middleware/pretty-json/**",
            ),
            ("request", Some("hono"), "src/request.ts"),
            ("router", Some("hono"), "src/router/**"),
            ("reg_exp", Some("router"), "src/router/reg-exp-router/**"),
            ("smart", Some("router"), "src/router/smart-router/**"),
            ("trie", Some("router"), "src/router/trie-router/**"),
            ("utils", Some("hono"), "src/utils/**"),
            ("validator", Some("hono"), "src/validator/**"),
        ];
        let mut entities = Vec::new();
        let mut bindings = Vec::new();
        for (id, parent, glob) in catalog {
            let forbids = if id == "auth_middleware" {
                json!([{
                    "target": component_ref("jsx"),
                    "per": [{"kind": "constraint", "id": "web_api"}],
                    "reason": "Authentication runs independently of rendering."
                }])
            } else if parent.is_some() && !["jsx", "jsx_dom"].contains(&id) {
                json!([{
                    "target": component_ref("jsx"),
                    "reason": format!("{id} is available to applications that render responses outside the framework. Depending on rendering internals would couple request processing to an optional output format and pull renderer code into applications that never use it.")
                }])
            } else {
                json!([])
            };
            let component = entity(json!({
                "kind": "component",
                "id": id,
                "parent": parent.map(component_ref),
                "forbids": forbids,
                "statement": if id == "auth_middleware" { "Authenticate requests." } else { "" }
            }));
            bindings.push(ImplBinding {
                target: component.key.clone(),
                owns: vec![GlobRef::new(glob)],
                packages: None,
                code: vec![],
                verified_by: vec![],
                loc: None,
            });
            entities.push(component);
        }
        entities.extend([
            entity(json!({"kind": "component", "id": "react", "external": true})),
            entity(json!({
                "kind": "constraint",
                "id": "web_api",
                "category": "platform",
                "statement": "Use standard Web APIs.",
                "scope": [component_ref("hono")]
            })),
            entity(json!({
                "kind": "invariant",
                "id": "request_isolation",
                "statement": "Isolate request state."
            })),
            entity(json!({
                "kind": "invariant",
                "id": "app_dispatch",
                "scope": [component_ref("hono")],
                "statement": "Dispatch each request once."
            })),
            entity(json!({
                "kind": "operation",
                "id": "match_route",
                "component": component_ref("router"),
                "effects": {"forbids": ["io"]}
            })),
            entity(json!({
                "kind": "flow",
                "id": "dispatch",
                "mode": "pipeline",
                "effects": {"forbids": ["blocking"]}
            })),
            entity(json!({"kind": "requirement", "id": "routing"})),
            entity(json!({"kind": "decision", "id": "trie"})),
        ]);
        for (id, _, _) in catalog.iter().filter(|(_, parent, _)| parent.is_some()) {
            entities.push(entity(json!({
                "kind": "invariant",
                "id": id,
                "scope": [component_ref(id)],
                "statement": "Maintain the local contract."
            })));
        }

        Workspace {
            graph: Graph::build_with_overlays(
                entities,
                bindings,
                vec![],
                Default::default(),
                vec![],
            ),
            ..Workspace::default()
        }
    }

    #[test]
    fn map_schema_has_closed_objects() {
        let schema = json_schema_for::<MapReport>();
        assert_eq!(schema["$schema"], SCHEMA_DIALECT);
        assert_eq!(schema["type"], "object");
        assert_eq!(schema["additionalProperties"], false);
        for name in ["MapComponent", "MapRule", "MapEffectForbid"] {
            assert_eq!(schema["$defs"][name]["type"], "object", "{name}");
            assert_eq!(
                schema["$defs"][name]["additionalProperties"], false,
                "{name}"
            );
        }
    }

    #[test]
    fn map_keeps_child_forbids_and_constraints_in_both_formats() {
        let map = MapReport::from_workspace(&hono_workspace(), MapLockStatus::Present);
        let markdown = map.render_markdown();
        assert!(markdown.starts_with("# System map: hono\n"), "{markdown}");
        assert!(
            markdown.contains(
                "| auth_middleware | middleware | `src/middleware/basic-auth/**` | jsx | Authenticate requests. |"
            ),
            "{markdown}"
        );
        assert!(!markdown.contains("Authentication runs independently of rendering."));
        assert!(markdown.contains("## Constraints\n"));
        assert!(markdown.contains("- `constraint.web_api` (platform): Use standard Web APIs.\n"));
        assert!(markdown.contains("External components: react"));

        let wire = serde_json::to_value(&map).unwrap();
        let auth = wire["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|component| component["id"] == "auth_middleware")
            .unwrap();
        assert_eq!(
            auth,
            &json!({
                "id": "auth_middleware",
                "parent": "middleware",
                "owns": ["src/middleware/basic-auth/**"],
                "forbids": ["jsx"],
                "statement": "Authenticate requests."
            })
        );
        assert_eq!(
            wire["constraints"][0],
            json!({"entity": "constraint.web_api", "category": "platform", "statement": "Use standard Web APIs."})
        );
        assert_eq!(wire["lock_status"], "present");
        assert_eq!(wire["corpus_status"], "complete");
        assert!(wire.get("role").is_none());
        let decoded: MapReport = serde_json::from_value(wire).unwrap();
        assert_eq!(decoded.render_markdown(), markdown);
    }

    #[test]
    fn map_component_statement_is_one_line() {
        let mut ws = hono_workspace();
        let component = entity(json!({
            "kind": "component",
            "id": "multi",
            "parent": component_ref("hono"),
            "statement": "First line.\n  Second | line."
        }));
        ws.graph.entities.insert(component.key.clone(), component);
        let map = MapReport::from_workspace(&ws, MapLockStatus::Missing);
        let multi = map.components.iter().find(|c| c.id == "multi").unwrap();
        assert_eq!(multi.statement, "First line. Second | line.");
        assert!(
            map.render_markdown()
                .contains("| multi | hono |  |  | First line. Second \\| line. |")
        );
    }

    #[test]
    fn map_wire_omits_redundant_system_scope_and_empty_fields() {
        let mut ws = hono_workspace();
        let component =
            entity(json!({"kind": "component", "id": "unbound", "parent": component_ref("hono")}));
        ws.graph.entities.insert(component.key.clone(), component);
        let map = MapReport::from_workspace(&ws, MapLockStatus::Missing);
        let wire = serde_json::to_value(map).unwrap();
        let unbound = wire["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|component| component["id"] == "unbound")
            .unwrap();
        assert_eq!(
            unbound,
            &json!({"id": "unbound", "parent": "hono", "statement": ""})
        );
        let invariants = wire["invariants"].as_array().unwrap();
        assert_eq!(invariants.len(), 2);
        assert!(invariants.iter().all(|rule| rule.get("scope").is_none()));
    }

    #[test]
    fn map_marks_a_present_lock_as_unverified() {
        let map = MapReport::from_workspace(&Workspace::default(), MapLockStatus::Present);
        assert!(map.render_markdown().contains("lock: present (unverified)"));
        assert_eq!(
            serde_json::to_value(&map).unwrap()["lock_status"],
            "present"
        );
    }

    #[test]
    fn map_partial_compile_warns_and_keeps_available_facts() {
        let mut ws = hono_workspace();
        ws.graph
            .diagnostics
            .push(Diagnostic::new(Rule::ModelSchema, "failed to compile"));
        let map = MapReport::from_workspace(&ws, MapLockStatus::Missing);
        assert_eq!(map.corpus_status, CorpusStatus::Partial);
        let markdown = map.render_markdown();
        assert!(markdown.contains("> **Warning:**"));
        assert!(markdown.contains("auth_middleware"));
    }

    #[test]
    fn map_ends_with_what_an_agent_runs_next() {
        let markdown =
            MapReport::from_workspace(&hono_workspace(), MapLockStatus::Present).render_markdown();
        let tail = markdown.trim_end().lines().last().unwrap();
        assert!(tail.contains("`ael contract <file>`"), "{tail}");
        assert!(tail.contains("`ael inspect <id>`"), "{tail}");
        assert!(tail.contains("`ael check`"), "{tail}");
        for retired in ["--path", "--per-path", "Architecture Card", "brief"] {
            assert!(!markdown.contains(retired), "{retired} in:\n{markdown}");
        }
    }

    #[test]
    fn map_is_compact_at_hono_scale() {
        let ws = hono_workspace();
        let map = MapReport::from_workspace(&ws, MapLockStatus::Present);
        assert_eq!(map.total_entities, ws.graph.entities.len());
        assert_eq!(map.components.len(), 23);
        assert_eq!(map.external_components, ["react"]);
        let ids: Vec<_> = map.components.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            &ids[..6],
            [
                "hono",
                "adapters",
                "aws_lambda",
                "bun",
                "cloudflare",
                "client"
            ]
        );
        assert!(
            ids.windows(2)
                .any(|pair| pair == ["middleware", "auth_middleware"])
        );
        assert_eq!(
            map.invariants
                .iter()
                .map(|r| r.entity.as_str())
                .collect::<Vec<_>>(),
            ["invariant.app_dispatch", "invariant.request_isolation"]
        );
        assert_eq!(map.local_invariants, 22);
        assert_eq!(
            serde_json::to_value(&map.forbidden_effects).unwrap(),
            json!([
                {"entity": "operation.match_route", "effects": ["io"]},
                {"entity": "flow.dispatch", "effects": ["blocking"]}
            ])
        );
        let json_bytes = serde_json::to_vec(&map).unwrap().len();
        let markdown = map.render_markdown();
        let tokens = TokenBudget::estimate(&markdown);
        assert!(markdown.contains("## Forbidden effects\n"));
        assert!(markdown.contains("+22 component-local invariants"));
        assert!(!markdown.contains("scope:"));
        assert!(markdown.len() < 5_000, "{} Markdown bytes", markdown.len());
        assert!(json_bytes < 5_000, "{json_bytes} JSON bytes");
        assert!(tokens < 1_250, "{tokens} estimated tokens");
    }

    #[test]
    fn multi_root_component_local_invariants_stay_out_of_map() {
        let entities = vec![
            entity(json!({
                "kind": "component",
                "id": "server",
                "statement": "Main server"
            })),
            entity(json!({
                "kind": "component",
                "id": "acl",
                "statement": "Access control"
            })),
            entity(json!({
                "kind": "invariant",
                "id": "global_rule",
                "category": "safety",
                "statement": "Applies everywhere."
            })),
            entity(json!({
                "kind": "invariant",
                "id": "cross_cutting_rule",
                "category": "security",
                "scope": [component_ref("server"), component_ref("acl")],
                "statement": "Applies across server and ACL."
            })),
            entity(json!({
                "kind": "invariant",
                "id": "acl_only_rule",
                "category": "security",
                "scope": [component_ref("acl")],
                "statement": "Applies only to ACL."
            })),
        ];
        let ws = Workspace {
            graph: Graph::build_with_overlays(entities, vec![], vec![], Default::default(), vec![]),
            ..Workspace::default()
        };
        let map = MapReport::from_workspace(&ws, MapLockStatus::Present);
        let ids: Vec<&str> = map.invariants.iter().map(|r| r.entity.as_str()).collect();
        assert_eq!(
            ids,
            ["invariant.cross_cutting_rule", "invariant.global_rule"]
        );
        assert_eq!(map.local_invariants, 1);
        let md = map.render_markdown();
        assert!(md.contains("+1 component-local invariants"));
        assert!(md.contains("cross_cutting_rule"));
        assert!(!md.contains("acl_only_rule"));
    }
}

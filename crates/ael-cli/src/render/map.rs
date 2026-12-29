use crate::render::{code_list, md_cell};
use ael_model::Term;
use ael_model::views::{CorpusStatus, MapComponent, MapReport};
use askama::Template;

/// Render the map as Markdown. Its last lines tell an agent what to run next.
#[must_use]
pub fn map(report: &MapReport) -> String {
    let invariants_heading = if report.query.is_some() {
        "Invariants"
    } else {
        "System invariants"
    };
    super::render_with_newline(MapTemplate {
        map: report,
        invariants_heading,
    })
}

fn ownership(component: &MapComponent) -> String {
    code_list(component.owns.iter().map(|glob| md_cell(glob)))
}

fn avoid_list(term: &Term) -> String {
    term.avoid
        .iter()
        .map(|entry| md_cell(entry))
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Template)]
#[template(path = "map.md", escape = "none")]
struct MapTemplate<'a> {
    map: &'a MapReport,
    invariants_heading: &'static str,
}

#[cfg(test)]
mod tests {
    use ael_model::Workspace;
    use ael_model::views::MapPinStatus;
    use ael_model::{
        CodeRef, Diagnostic, Entity, GlobRef, Graph, ImplBinding, Rule, SourceLoc, Term,
        WorkspaceContext,
    };
    use serde_json::{Value, json};

    use super::*;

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
                    "kind": "component",
                    "id": "jsx",
                    "per": {"kind": "requirement", "id": "web_api"},
                    "reason": "Authentication runs independently of rendering."
                }])
            } else if parent.is_some() && !["jsx", "jsx_dom"].contains(&id) {
                json!([{
                    "kind": "component",
                    "id": "jsx",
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
                code: vec![CodeRef::Glob(GlobRef::new(glob))],
                verifiers: Vec::new(),
                gaps: Vec::new(),
                loc: None,
            });
            entities.push(component);
        }
        entities.extend([
            entity(json!({"kind": "component", "id": "react", "external": true})),
            entity(json!({
                "kind": "requirement",
                "id": "web_api",
                "statement": "Use standard Web APIs."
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
    fn map_filtered_template_renders_header_sections_and_zero_matches() {
        let mut ws = hono_workspace();
        let mut op = entity(json!({
            "kind": "operation",
            "id": "authenticate",
            "component": component_ref("auth_middleware"),
            "statement": "Authenticate incoming requests."
        }));
        op.loc = Some(SourceLoc {
            file: ".ael/behavior.k".into(),
            line: 42,
        });
        ws.graph.entities.insert(op.key.clone(), op);
        ws.context = WorkspaceContext {
            system: None,
            terms: vec![Term {
                title: "Auth".into(),
                statement: "Authenticate incoming requests.".into(),
                avoid: vec![],
                loc: None,
            }],
        };

        let filtered =
            MapReport::from_workspace_filtered(&ws, MapPinStatus::Present, Some("authenticate"));
        let md = super::map(&filtered);
        assert!(
            md.starts_with("# System map: hono (filter: authenticate)\n"),
            "{md}"
        );
        assert!(md.contains("## Context\n\n### Terms\n"), "{md}");
        assert!(md.contains("**Auth**"), "{md}");
        assert!(md.contains("## Components"), "{md}");
        assert!(!md.contains("## System invariants"), "{md}");
        assert!(!md.contains("Requirements:"), "{md}");
        assert!(
            md.contains(
                "## Matching entities\n- `operation.authenticate` (`.ael/behavior.k:42`) [auth_middleware] — Authenticate incoming requests."
            ),
            "{md}"
        );

        let zero =
            MapReport::from_workspace_filtered(&ws, MapPinStatus::Present, Some("nothingmatches"));
        let zero_md = super::map(&zero);
        assert!(
            zero_md.starts_with("# System map: hono (filter: nothingmatches)\n"),
            "{zero_md}"
        );
        assert!(
            zero_md.contains("No modeled entities matched `nothingmatches`."),
            "{zero_md}"
        );
        assert!(!zero_md.contains("## Components"), "{zero_md}");
        assert!(!zero_md.contains("## Matching entities"), "{zero_md}");
    }

    #[test]
    fn map_keeps_child_forbids_and_requirement_ids_in_both_formats() {
        let map = MapReport::from_workspace(&hono_workspace(), MapPinStatus::Present);
        let markdown = super::map(&map);
        assert!(markdown.starts_with("# System map: hono\n"), "{markdown}");
        assert!(
            markdown.contains("!jsx — Authenticate requests."),
            "{markdown}"
        );
        assert!(!markdown.contains("Authentication runs independently of rendering."));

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
            wire["facets"]["requirements"]["ids"],
            json!(["routing", "web_api"])
        );
        assert!(wire.get("role").is_none(), "{wire}");
        let decoded: MapReport = serde_json::from_value(wire).unwrap();
        assert_eq!(super::map(&decoded), markdown);
    }

    #[test]
    fn map_lists_every_requirement_decision_and_flow_in_both_formats() {
        let ids: Vec<String> = (0..30).map(|n| format!("entry_{n:02}")).collect();
        let entities = ids
            .iter()
            .flat_map(|id| {
                [
                    json!({"kind": "requirement", "id": id}),
                    json!({"kind": "decision", "id": id}),
                    json!({"kind": "flow", "id": id, "mode": "pipeline"}),
                ]
            })
            .map(entity)
            .collect();
        let ws = Workspace {
            graph: Graph::build_with_overlays(entities, vec![], vec![], Default::default(), vec![]),
            ..Workspace::default()
        };
        let map = MapReport::from_workspace(&ws, MapPinStatus::Present);
        let markdown = super::map(&map);
        let wire = serde_json::to_value(&map).unwrap();
        for (field, label) in [
            ("requirements", "Requirements"),
            ("decisions", "Decisions"),
            ("flows", "Flows"),
        ] {
            assert_eq!(wire["facets"][field], json!({"ids": ids}));
            let line = format!("{label}: {}", ids.join(", "));
            assert!(markdown.lines().any(|l| l == line), "{markdown}");
        }
    }

    #[test]
    fn map_normalizes_statements_and_omits_empty_fields() {
        let mut ws = hono_workspace();
        for component in [
            json!({"kind": "component", "id": "unbound", "parent": component_ref("hono")}),
            json!({
                "kind": "component",
                "id": "multi",
                "parent": component_ref("hono"),
                "statement": "First line.\n  Second | line."
            }),
        ] {
            let component = entity(component);
            ws.graph.entities.insert(component.key.clone(), component);
        }
        let map = MapReport::from_workspace(&ws, MapPinStatus::Missing);
        assert!(super::map(&map).contains("First line. Second \\| line."));
        let wire = serde_json::to_value(map).unwrap();
        let components = wire["components"].as_array().unwrap();
        for expected in [
            json!({"id": "unbound", "parent": "hono", "statement": ""}),
            json!({"id": "multi", "parent": "hono", "statement": "First line. Second | line."}),
        ] {
            assert!(components.contains(&expected), "{expected} in {wire}");
        }
        let invariants = wire["invariants"].as_array().unwrap();
        assert_eq!(invariants.len(), 2);
        assert!(invariants.iter().all(|rule| rule.get("scope").is_none()));
    }

    #[test]
    fn map_partial_compile_warns_and_keeps_available_facts() {
        let mut ws = hono_workspace();
        ws.graph
            .diagnostics
            .push(Diagnostic::new(Rule::SpecSchema, "failed to compile"));
        let map = MapReport::from_workspace(&ws, MapPinStatus::Missing);
        assert_eq!(map.corpus_status, CorpusStatus::Partial);
        let markdown = super::map(&map);
        assert!(markdown.contains("> **Warning:**"), "{markdown}");
        assert!(markdown.contains("auth_middleware"), "{markdown}");
    }

    #[test]
    fn map_reports_pin_presence_and_ends_with_what_an_agent_runs_next() {
        let map = MapReport::from_workspace(&hono_workspace(), MapPinStatus::Present);
        assert_eq!(serde_json::to_value(&map).unwrap()["pin_status"], "present");
        let markdown = super::map(&map);
        assert!(markdown.contains("pins: present |"), "{markdown}");
        let tail = markdown.trim_end().lines().last().unwrap();
        for command in [
            "`ael contract <file>`",
            "`ael inspect --kind <kind>`",
            "`ael inspect <id>`",
            "`ael check`",
        ] {
            assert!(tail.contains(command), "missing {command} in: {tail}");
        }
        for retired in ["--path", "--per-path", "Architecture Card", "brief"] {
            assert!(!markdown.contains(retired), "{retired} in:\n{markdown}");
        }
    }

    #[test]
    fn map_is_compact_at_hono_scale() {
        let ws = hono_workspace();
        let map = MapReport::from_workspace(&ws, MapPinStatus::Present);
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
        let markdown = super::map(&map);
        assert!(
            markdown.contains("+22 component-local invariants"),
            "{markdown}"
        );
        assert!(!markdown.contains("scope:"));
        assert!(markdown.contains("Flows: dispatch"));
        assert!(markdown.contains("Forbidden effects on 2"));
        assert!(markdown.len() < 5_000, "{} Markdown bytes", markdown.len());
        assert!(json_bytes < 5_000, "{json_bytes} JSON bytes");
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
                "id": "worker",
                "statement": "Background work"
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
        let map = MapReport::from_workspace(&ws, MapPinStatus::Present);
        let ids: Vec<&str> = map.invariants.iter().map(|r| r.entity.as_str()).collect();
        assert_eq!(
            ids,
            ["invariant.cross_cutting_rule", "invariant.global_rule"]
        );
        assert_eq!(map.local_invariants, 1);
        let md = super::map(&map);
        assert!(md.contains("scope server,acl"), "{md}");
        assert!(md.contains("+1 component-local invariants"));
        assert!(!md.contains("acl_only_rule"));
    }
}

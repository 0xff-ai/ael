use crate::render::{code_list, md_cell};
use ael_model::Term;
use ael_model::views::{
    CodeLocation, ComponentLocation, ComponentNeighborhood, CorpusStatus, MapLookup, MapMatch,
    MapReport, MapSearch,
};
use askama::Template;
use itertools::Itertools as _;

use super::filters;

/// Files or components named in one location line before the rest is counted.
const MAX_LOCATIONS: usize = 3;

/// Render a few lines that say what the system is and how to search it.
#[must_use]
pub(crate) fn map(report: &MapReport) -> String {
    super::render_with_newline(MapTemplate {
        map: report,
        top_level: top_level(report),
    })
}

/// Render the neighborhood of a component or the matches of a search as Markdown.
#[must_use]
pub(crate) fn map_lookup(lookup: &MapLookup) -> String {
    match lookup {
        MapLookup::Component(component) => {
            super::render_with_newline(ComponentTemplate { c: component })
        }
        MapLookup::Search(search) => super::render_with_newline(SearchTemplate { search }),
    }
}

/// IDs of the components without a parent, or the children of a single root.
fn top_level(map: &MapReport) -> Vec<&str> {
    let children = |parent: Option<&str>| -> Vec<&str> {
        map.components
            .iter()
            .filter(|component| component.parent.as_deref() == parent)
            .map(|component| component.id.as_str())
            .collect()
    };
    let roots = children(None);
    match roots.as_slice() {
        [root] => {
            let parts = children(Some(root));
            if parts.is_empty() { roots } else { parts }
        }
        _ => roots,
    }
}

fn avoid_list(term: &Term) -> String {
    term.avoid.iter().map(|entry| md_cell(entry)).join(", ")
}

/// Where to look for a match: its own code, and the components it applies to when no file is known.
fn location(found: &MapMatch) -> Option<String> {
    let code = found.code.iter().map(code_location);
    let components = found.components.iter().map(component_location);
    let mut shown: Vec<String> = code.chain(components).collect();
    let more = shown.len().saturating_sub(MAX_LOCATIONS);
    shown.truncate(MAX_LOCATIONS);
    match (shown.is_empty(), more) {
        (true, _) => None,
        (false, 0) => Some(shown.join(", ")),
        (false, more) => Some(format!("{} (+{more} more)", shown.join(", "))),
    }
}

fn code_location(code: &CodeLocation) -> String {
    let anchors = code_list(code.anchors.iter());
    match &code.path {
        Some(path) if code.anchors.is_empty() => format!("`{path}`"),
        Some(path) => format!("`{path}` ({anchors})"),
        None => anchors,
    }
}

fn component_location(component: &ComponentLocation) -> String {
    match component.owns.as_slice() {
        [] => format!("in {}", component.id),
        [glob] => format!("in {} (`{glob}`)", component.id),
        [glob, rest @ ..] => format!("in {} (`{glob}` +{} more)", component.id, rest.len()),
    }
}

#[derive(Template)]
#[template(path = "map.md", escape = "none")]
struct MapTemplate<'a> {
    map: &'a MapReport,
    top_level: Vec<&'a str>,
}

#[derive(Template)]
#[template(path = "map_component.md", escape = "none")]
struct ComponentTemplate<'a> {
    c: &'a ComponentNeighborhood,
}

#[derive(Template)]
#[template(path = "map_search.md", escape = "none")]
struct SearchTemplate<'a> {
    search: &'a MapSearch,
}

#[cfg(test)]
mod tests {
    use ael_model::Workspace;
    use ael_model::views::MapPinStatus;
    use ael_model::{
        CodeRef, Diagnostic, Entity, GlobRef, Graph, ImplBinding, Rule, SymbolRef, Term,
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
                "owner": component_ref("router")
            })),
            entity(json!({
                "kind": "flow",
                "id": "dispatch"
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

    fn lookup(ws: &Workspace, query: &str) -> String {
        super::map_lookup(&MapLookup::from_workspace(ws, None, query))
    }

    #[test]
    fn search_lists_matches_with_their_condition_and_location() {
        let mut ws = hono_workspace();
        let mut expiry = entity(json!({
            "kind": "invariant",
            "id": "token_expiry",
            "scope": [component_ref("auth_middleware"), component_ref("cors")],
            "statement": "Reject an expired | token.",
            "holds_in": [{"mode": ["strict"]}]
        }));
        expiry.title = "Token expiry".into();
        ws.graph = Graph::build_with_overlays(
            ws.graph.entities.into_values().chain([expiry]).collect(),
            vec![ImplBinding {
                target: "operation.match_route".parse().unwrap(),
                code: vec![CodeRef::Symbol(SymbolRef::new("Router::match"))],
                verifiers: Vec::new(),
                gaps: Vec::new(),
                loc: None,
            }],
            vec![],
            Default::default(),
            vec![],
        );
        ws.context.terms = vec![Term {
            title: "Token".into(),
            statement: "Proof of identity.".into(),
            avoid: vec!["cookie".into()],
            loc: None,
        }];
        assert_eq!(
            lookup(&ws, "token stall"),
            "# Matches: token stall\n\n\
             No match: stall\n\n\
             - **Token**: Proof of identity. (avoid: cookie)\n\n\
             - `invariant.token_expiry` — Reject an expired \\| token.\n  \
             - Holds only when `mode` is `strict`\n  \
             - in auth_middleware, in cors\n\n\
             Expand an ID with `ael inspect <id>`, or a component with `ael map <id>`. \
             Before you edit a file, run `ael contract <file>`.\n"
        );
        assert!(lookup(&ws, "match_route").contains("\n  - `Router::match`, in router\n"));

        let nothing = lookup(&ws, "nothingmatches");
        assert!(
            nothing.contains("No match: nothingmatches\n\nNothing in the spec matches."),
            "{nothing}"
        );
    }

    #[test]
    fn component_id_lists_its_neighbors_by_id() {
        let markdown = lookup(&hono_workspace(), "auth_middleware");
        assert_eq!(
            markdown,
            "# auth_middleware: Fixture (in middleware)\n\n\
             Authenticate requests.\n\n\
             Files: src/middleware/basic-auth/**\n\
             Must not import: jsx\n\
             Invariants: app_dispatch, auth_middleware, middleware\n\n\
             Expand an ID with `ael inspect <kind>.<id>`. \
             To search across all entity kinds instead, pass multiple keywords: `ael map <keywords...>`. \
             Before you edit a file, run `ael contract <file>`.\n"
        );
    }

    #[test]
    fn overview_names_the_top_level_and_leaves_descriptions_out() {
        let map = MapReport::from_workspace(&hono_workspace(), MapPinStatus::Present);
        let markdown = super::map(&map);
        assert!(markdown.starts_with("# System map: hono\n"), "{markdown}");
        assert!(
            markdown.contains(
                "Top-level components: adapters, client, context, helper, jsx, middleware, request, router, utils, validator\n"
            ),
            "a single root is replaced by its children: {markdown}"
        );
        assert!(!markdown.contains("Authenticate requests."), "{markdown}");
        assert!(markdown.len() < 800, "{} bytes", markdown.len());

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
        let decoded: MapReport = serde_json::from_value(wire).unwrap();
        assert_eq!(super::map(&decoded), markdown);
    }

    #[test]
    fn map_json_lists_every_requirement_decision_and_flow() {
        let ids: Vec<String> = (0..30).map(|n| format!("entry_{n:02}")).collect();
        let entities = ids
            .iter()
            .flat_map(|id| {
                [
                    json!({"kind": "requirement", "id": id}),
                    json!({"kind": "decision", "id": id}),
                    json!({"kind": "flow", "id": id}),
                ]
            })
            .map(entity)
            .collect();
        let ws = Workspace {
            graph: Graph::build_with_overlays(entities, vec![], vec![], Default::default(), vec![]),
            ..Workspace::default()
        };
        let map = MapReport::from_workspace(&ws, MapPinStatus::Present);
        let wire = serde_json::to_value(&map).unwrap();
        for field in ["requirements", "decisions", "flows"] {
            assert_eq!(wire["facets"][field], json!({"ids": ids}));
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
        assert!(
            markdown.contains("Top-level components: adapters"),
            "{markdown}"
        );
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
            "`ael map write busy lock timeout`",
            "`ael map <id>`",
            "`ael check`",
        ] {
            assert!(tail.contains(command), "missing {command} in: {tail}");
        }
        for retired in ["--path", "--per-path", "Architecture Card", "brief"] {
            assert!(!markdown.contains(retired), "{retired} in:\n{markdown}");
        }
    }

    #[test]
    fn map_json_is_compact_at_hono_scale() {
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
        let json_bytes = serde_json::to_vec(&map).unwrap().len();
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
    }

    #[test]
    fn map_and_search_pluralize_singular_counts() {
        let single_ws = Workspace {
            graph: Graph::build_with_overlays(
                vec![entity(json!({"kind": "component", "id": "solo"}))],
                vec![],
                vec![],
                Default::default(),
                vec![],
            ),
            ..Workspace::default()
        };
        let single_md = super::map(&MapReport::from_workspace(
            &single_ws,
            MapPinStatus::Present,
        ));
        assert!(single_md.contains("\n1 entity |"), "{single_md}");

        let eleven: Vec<Entity> = (0..11)
            .map(|n| {
                entity(json!({
                    "kind": "requirement",
                    "id": format!("lock_{n:02}"),
                    "statement": "Lock rule."
                }))
            })
            .collect();
        let eleven_ws = Workspace {
            graph: Graph::build_with_overlays(eleven, vec![], vec![], Default::default(), vec![]),
            ..Workspace::default()
        };
        let search_md = lookup(&eleven_ws, "lock");
        assert!(
            search_md.contains("1 weaker match left out."),
            "{search_md}"
        );
    }
}

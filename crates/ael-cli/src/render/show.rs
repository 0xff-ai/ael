use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::render::{
    format_component_forbid_context, format_component_use_context, kind_label,
    render_tradeoff_item, write_compile_warning_banner,
};
use ael_engine::ShowReport;
use ael_model::{ComponentForbid, ComponentUse, EdgeRel, EntityKey};

/// Render this `show` view as Markdown.
#[must_use]
pub fn show(report: &ShowReport) -> String {
    let mut out = String::new();
    write_compile_warning_banner(&mut out, report.compile_errors());
    match report {
        ShowReport::ByKind { kind, entities, .. } => {
            let _ = writeln!(out, "# {} ({})\n", kind_label(*kind), entities.len());
            for entity in entities {
                let _ = writeln!(
                    out,
                    "- `{}` — {}",
                    entity.key,
                    entity.headline().unwrap_or("")
                );
            }
        }
        ShowReport::Query { query, matches, .. } => {
            if matches.is_empty() {
                let _ = writeln!(out, "no entities matching `{query}`");
                return out;
            }
            for detail in matches {
                let entity = &detail.entity;
                let _ = writeln!(out, "## {} `{}`", kind_label(entity.key.kind), entity.key);
                if let Some(sub) = &entity.subtype {
                    let _ = writeln!(out, "subtype: {sub}");
                }
                if let Some(loc) = &entity.loc {
                    let _ = writeln!(out, "source: {}:{}", loc.file.display(), loc.line);
                }
                for (k, v) in entity.to_raw_map() {
                    if matches!(k.as_str(), "id" | "kind" | "subtype") {
                        continue;
                    }
                    if let Ok(encoded) = serde_json::to_string(&v) {
                        let _ = writeln!(out, "{k}: {encoded}");
                    }
                }
                if let Some(bind) = &detail.impl_binding {
                    if !bind.owns.is_empty()
                        && let Ok(encoded) = serde_json::to_string(&bind.owns)
                    {
                        let _ = writeln!(out, "impl.owns: {encoded}");
                    }
                    if !bind.packages.is_empty()
                        && let Ok(encoded) = serde_json::to_string(&bind.packages)
                    {
                        let _ = writeln!(out, "impl.packages: {encoded}");
                    }
                    if !bind.code.is_empty()
                        && let Ok(encoded) = serde_json::to_string(&bind.code)
                    {
                        let _ = writeln!(out, "impl.code: {encoded}");
                    }
                    if !bind.verified_by.is_empty()
                        && let Ok(encoded) = serde_json::to_string(&bind.verified_by)
                    {
                        let _ = writeln!(out, "impl.verified_by: {encoded}");
                    }
                    if !bind.unverified.is_empty()
                        && let Ok(encoded) = serde_json::to_string(&bind.unverified)
                    {
                        let _ = writeln!(out, "impl.unverified: {encoded}");
                    }
                }
                if let Some(sec) = &detail.security_binding {
                    if let Some(privilege) = sec.privilege {
                        let _ = writeln!(out, "security.privilege: \"{privilege}\"");
                    }
                    if let Some(integrity) = sec.integrity {
                        let _ = writeln!(out, "security.integrity: \"{integrity}\"");
                    }
                    if let Some(confidentiality) = sec.confidentiality {
                        let _ = writeln!(out, "security.confidentiality: \"{confidentiality}\"");
                    }
                    if !sec.sanitizes.is_empty()
                        && let Ok(encoded) = serde_json::to_string(&sec.sanitizes)
                    {
                        let _ = writeln!(out, "security.sanitizes: {encoded}");
                    }
                }
                if !detail.bounds.is_empty() {
                    let _ = writeln!(out, "bounds_projection:");
                    for b in &detail.bounds {
                        let wl = b
                            .bound
                            .workload
                            .as_deref()
                            .map(|w| format!(" [workload: {w}]"))
                            .unwrap_or_default();
                        let _ = writeln!(
                            out,
                            "  - {} -> {} {} {}{}",
                            b.owner, b.bound.measure, b.bound.op, b.bound.limit, wl
                        );
                    }
                }
                if !detail.tradeoffs.is_empty() {
                    let _ = writeln!(out, "tradeoffs:");
                    for trd in &detail.tradeoffs {
                        render_tradeoff_item(&mut out, trd, false, "  ");
                    }
                }
                if !detail.outgoing.is_empty() {
                    let uses_by_target: BTreeMap<EntityKey, &ComponentUse> = entity
                        .as_component()
                        .map(|cmp| cmp.uses.iter().map(|u| (u.target.key(), u)).collect())
                        .unwrap_or_default();
                    let forbids_by_target: BTreeMap<EntityKey, &ComponentForbid> = entity
                        .as_component()
                        .map(|cmp| cmp.forbids.iter().map(|f| (f.target.key(), f)).collect())
                        .unwrap_or_default();
                    let _ = writeln!(out, "outgoing:");
                    for e in &detail.outgoing {
                        let suffix = match e.rel {
                            EdgeRel::Uses => uses_by_target
                                .get(&e.dst)
                                .map(|u| format_component_use_context(u, false))
                                .unwrap_or_default(),
                            EdgeRel::Forbids => forbids_by_target
                                .get(&e.dst)
                                .map(|f| format_component_forbid_context(f, false))
                                .unwrap_or_default(),
                            _ => String::new(),
                        };
                        let _ = writeln!(out, "  --{}--> {}{suffix}", e.rel, e.dst);
                    }
                }
                if !detail.incoming.is_empty() {
                    let _ = writeln!(out, "incoming:");
                    for e in &detail.incoming {
                        let _ = writeln!(out, "  <--{}-- {}", e.rel, e.src);
                    }
                }
                out.push('\n');
            }
        }
    }
    out
}

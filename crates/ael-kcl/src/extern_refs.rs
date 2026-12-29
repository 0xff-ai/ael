//! Agreement of `ref.Component` and `ref.Extern` with the schema that declares their target.
//!
//! Both declare entities of kind `component`, so the graph cannot tell the two references apart.
//! `ExternRef` carries the field `external` for this check, which removes it before the values are
//! decoded. Only evaluated values are checked, so dead code (`if False:`, unused lambdas, or
//! unimported `.ael/ext/` files) never produces false diagnostics. [`ReferenceIndex`] is used
//! strictly to locate each evaluated mismatch at its authored line.

use std::collections::BTreeMap;

use ael_model::{Diagnostic, EntityKind, Rule, SourceLoc};
use serde_json::Value;

use crate::edge_args::Declaration;
use crate::references::{ReferenceIndex, ReferenceSite};

/// Field of an `ExternRef` that a `ComponentRef` lacks. Never part of the compiled graph.
const MARKER: &str = "external";

/// Entity fields that hold a `ComponentRef` and accept no `ExternRef`.
const COMPONENT_FIELDS: [&str; 2] = ["parent", "owner"];

/// Entity fields that accept an `ExternRef` and no `ComponentRef`.
const EXTERN_FIELDS: [&str; 1] = ["triggered_by"];

/// Schema that declares an entity of kind `component`, and the `ref` constructor of the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DependencySchema {
    Component,
    Extern,
}

impl DependencySchema {
    const fn of(external: bool) -> Self {
        if external {
            Self::Extern
        } else {
            Self::Component
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Component => "Component",
            Self::Extern => "Extern",
        }
    }

    fn from_constructor(name: &str) -> Option<Self> {
        [Self::Component, Self::Extern]
            .into_iter()
            .find(|schema| schema.name() == name)
    }
}

/// Schema that built an evaluated reference of kind `component`.
pub(crate) fn reference_schema(reference: &serde_json::Map<String, Value>) -> DependencySchema {
    DependencySchema::of(reference.contains_key(MARKER))
}

/// Schema that declares each component, by ID, from evaluated entities whose `external` is set.
pub(crate) fn declared_schemas(entities: &[Value]) -> BTreeMap<String, DependencySchema> {
    entities
        .iter()
        .filter(|entity| is_component(entity))
        .filter_map(|entity| {
            let id = entity.get("id")?.as_str()?.to_owned();
            let external = entity.get("external")?.as_bool()?;
            Some((id, DependencySchema::of(external)))
        })
        .collect()
}

fn is_component(value: &Value) -> bool {
    value.get("kind").and_then(Value::as_str) == Some(EntityKind::Component.as_str())
}

/// Component references of the authored modules, and the schema that declares each target.
#[derive(Debug)]
pub(crate) struct ExternRefIndex<'a> {
    references: &'a ReferenceIndex,
    declared: BTreeMap<String, DependencySchema>,
}

impl<'a> ExternRefIndex<'a> {
    pub(crate) const fn new(
        references: &'a ReferenceIndex,
        declared: BTreeMap<String, DependencySchema>,
    ) -> Self {
        Self {
            references,
            declared,
        }
    }

    /// Calls of `ref.Component` and `ref.Extern`.
    fn sites(&self) -> impl Iterator<Item = (DependencySchema, &ReferenceSite)> {
        self.references
            .iter()
            .filter_map(|site| Some((DependencySchema::from_constructor(&site.constructor)?, site)))
    }

    /// Report references in one evaluated declaration that differ from the declaration of their
    /// target. Removes the marker of every `ExternRef`, so the declaration decodes.
    pub(crate) fn check(
        &self,
        value: &mut Value,
        declaration: &Declaration<'_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        if let Value::Object(fields) = value {
            for (field, value) in fields {
                self.check_field(value, field, declaration, diagnostics);
            }
        }
    }

    fn check_field(
        &self,
        value: &mut Value,
        field: &str,
        declaration: &Declaration<'_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let is_reference = is_component(value);
        match value {
            Value::Object(map) => {
                if is_reference {
                    let schema = reference_schema(map);
                    map.remove(MARKER);
                    if let Some(target) = map.get("id").and_then(Value::as_str)
                        && let Some(declared) = self.mismatch(target, schema)
                    {
                        let loc = self
                            .locate_mismatch(target, schema, field, declaration.loc)
                            .unwrap_or(declaration.loc);
                        let message = mismatch_message(target, declared, Some(field));
                        let mut diagnostic =
                            Diagnostic::new(Rule::SpecSchema, message).with_loc(Some(loc.clone()));
                        if let Some(key) = declaration.entity {
                            diagnostic = diagnostic.with_entity(key.clone());
                        }
                        diagnostics.push(diagnostic);
                    }
                }
                for nested in map.values_mut() {
                    self.check_field(nested, field, declaration, diagnostics);
                }
            }
            Value::Array(items) => {
                for item in items {
                    self.check_field(item, field, declaration, diagnostics);
                }
            }
            _ => {}
        }
    }

    /// Schema that declares `target`, when it is not the one that `reference` names. `None` for an
    /// undeclared target, which the graph reports as unresolved.
    fn mismatch(&self, target: &str, reference: DependencySchema) -> Option<DependencySchema> {
        self.declared
            .get(target)
            .copied()
            .filter(|declared| *declared != reference)
    }

    /// Locate an evaluated mismatch strictly from [`ReferenceIndex`]: prefer a literal call inside
    /// `declaration` or a reachable shared variable, otherwise a computed call inside
    /// `declaration` or reachable outside any declaration (never jumping into arbitrary lambdas in
    /// unrelated modules).
    fn locate_mismatch(
        &self,
        target: &str,
        schema: DependencySchema,
        field: &str,
        declared: &SourceLoc,
    ) -> Option<&SourceLoc> {
        let literal = self
            .sites()
            .filter(|(called, site)| {
                *called == schema
                    && site.target.as_deref() == Some(target)
                    && ((site.is_inside(declared) && field_matches(site.field.as_deref(), field))
                        || site.is_shared_for(declared))
            })
            .map(|(_, site)| site)
            .min_by_key(|site| {
                (
                    !site.is_inside(declared),
                    !field_matches(site.field.as_deref(), field),
                    site.loc.file != declared.file,
                    site.loc.line < declared.line,
                    &site.loc,
                )
            })
            .map(|site| &site.loc);
        literal.or_else(|| self.locate_computed(schema, field, declared))
    }

    /// Closest call with a computed ID: inside the declaration first, then outside every
    /// declaration in a reachable module, ranked by field, file, and nearest line after the
    /// declaration.
    fn locate_computed(
        &self,
        schema: DependencySchema,
        field: &str,
        declared: &SourceLoc,
    ) -> Option<&SourceLoc> {
        self.sites()
            .filter(|(called, site)| {
                *called == schema
                    && site.target.is_none()
                    && (site.is_inside(declared) || site.is_reachable_outside(declared))
            })
            .map(|(_, site)| site)
            .min_by_key(|site| {
                (
                    !site.is_inside(declared),
                    !field_matches(site.field.as_deref(), field),
                    site.loc.file != declared.file,
                    site.loc.line < declared.line,
                    &site.loc,
                )
            })
            .map(|site| &site.loc)
    }
}

fn field_matches(site_field: Option<&str>, field: &str) -> bool {
    site_field.is_none_or(|site_field| {
        site_field == field || (field == "waivers" && site_field == "scope")
    })
}

/// Names the schema that declares `target`, and the reference to write, unless the position accepts
/// only a `Component` or excludes a `Component`.
fn mismatch_message(target: &str, declared: DependencySchema, field: Option<&str>) -> String {
    let name = declared.name();
    let cause = format!("`{target}` is declared with `ael.{name}`");
    if declared == DependencySchema::Extern
        && let Some(field) = field.filter(|field| COMPONENT_FIELDS.contains(field))
    {
        return format!("{cause}: `{field}` accepts only an `ael.Component`");
    }
    if declared == DependencySchema::Component
        && let Some(field) = field.filter(|field| EXTERN_FIELDS.contains(field))
    {
        return format!(
            "{cause}: `{field}` accepts only an `ael.Operation`, `ael.State`, or `ael.Extern`"
        );
    }
    format!("{cause}: write `ref.{name}(\"{target}\")`")
}

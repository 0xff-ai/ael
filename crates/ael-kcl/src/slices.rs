//! References to an `ael.Slice`, and the members of one.
//!
//! `Slice.members`, like `Invariant.scope`, takes the base type `Ref`, so KCL accepts a
//! `ref.Slice` and a repeated member in it. KCL would also report a `check` on the list at the
//! declaration. So the compiler checks the evaluated values, which see through helpers and
//! variables, and takes the line from the parsed source.

use std::collections::BTreeMap;

use ael_model::{Diagnostic, EntityKey, EntityKind, Rule, SourceLoc};
use serde::Deserialize as _;
use serde_json::Value;

use crate::edge_args::Declaration;
use crate::references::ReferenceIndex;

const MEMBERS: &str = "members";

/// Report and remove references to a slice in the built-in fields of one evaluated declaration,
/// and repeated members of a slice.
///
/// Fields of a repo-local schema in `.ael/ext/` may refer to a slice.
pub(crate) fn check_slices(
    value: &mut Value,
    declaration: &Declaration<'_>,
    references: &ReferenceIndex,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Value::Object(fields) = value else {
        return;
    };
    let mut check = SliceCheck {
        declaration,
        references,
        diagnostics,
    };
    for (field, value) in &mut *fields {
        let built_in = declaration
            .entity
            .is_none_or(|key| key.kind.known_fields().contains(&field.as_str()));
        if built_in {
            check.remove_slice_refs(value, field);
        }
    }
    if declaration
        .entity
        .is_some_and(|key| key.kind == EntityKind::Slice)
        && let Some(Value::Array(members)) = fields.get_mut(MEMBERS)
    {
        check.remove_duplicates(members);
    }
}

struct SliceCheck<'a> {
    declaration: &'a Declaration<'a>,
    references: &'a ReferenceIndex,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl SliceCheck<'_> {
    fn remove_slice_refs(&mut self, value: &mut Value, field: &str) {
        match value {
            Value::Array(items) => items.retain_mut(|item| {
                let slice = reference(item).filter(|key| key.kind == EntityKind::Slice);
                let Some(slice) = slice else {
                    self.remove_slice_refs(item, field);
                    return true;
                };
                let label = &self.declaration.label;
                let message = if field == MEMBERS {
                    format!(
                        "`{label}` lists `{slice}` in `members`: a slice cannot contain a slice. List the entities instead"
                    )
                } else {
                    format!("`{field}` of `{label}` refers to `{slice}`: `{field}` does not accept a slice")
                };
                let loc = self.locate(&slice, field, self.declaration.loc.line);
                self.report(loc, message);
                false
            }),
            Value::Object(fields) => {
                for (field, value) in fields {
                    self.remove_slice_refs(value, field);
                }
            }
            _ => {}
        }
    }

    /// Keep the first of equal members, and report each later one at its own line.
    fn remove_duplicates(&mut self, members: &mut Vec<Value>) {
        let mut last: BTreeMap<EntityKey, SourceLoc> = BTreeMap::new();
        members.retain(|member| {
            let Some(key) = reference(member) else {
                return true;
            };
            let previous = last.get(&key).map(|loc| loc.line);
            let from = previous.map_or(self.declaration.loc.line, |line| line + 1);
            let loc = self.locate(&key, MEMBERS, from);
            if previous.is_some() {
                let message = format!(
                    "`{}` lists the member `{key}` more than once",
                    self.declaration.label
                );
                self.report(loc.clone(), message);
            }
            last.insert(key, loc);
            previous.is_none()
        });
    }

    /// First reference to `target` in `field` from line `from` on, or else the declaration.
    fn locate(&self, target: &EntityKey, field: &str, from: u64) -> SourceLoc {
        let declared = self.declaration.loc;
        let found = self.references.locate(target, field, declared, from);
        found.unwrap_or(declared).clone()
    }

    fn report(&mut self, loc: SourceLoc, message: String) {
        let mut diagnostic = Diagnostic::new(Rule::SpecSchema, message).with_loc(Some(loc));
        if let Some(key) = self.declaration.entity {
            diagnostic = diagnostic.with_entity(key.clone());
        }
        self.diagnostics.push(diagnostic);
    }
}

/// Target of an evaluated reference. `None` for any other value.
fn reference(value: &Value) -> Option<EntityKey> {
    value
        .is_object()
        .then(|| EntityKey::deserialize(value).ok())?
}

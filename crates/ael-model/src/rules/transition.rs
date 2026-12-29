//! `arch/undeclared-write`: an operation that makes a transition of a state writes that state.

use std::collections::BTreeMap;

use crate::entity::{Entity, EntityKey, Transition};
use crate::rule::Rule;
use crate::rules::RuleRunner;

impl RuleRunner<'_> {
    /// Check that every operation in `Transition.via` lists the state in its `writes`.
    ///
    /// Reports each operation once per state, at the operation. Without the write,
    /// `arch/state-access` and every other rule about writes would miss the change.
    pub(crate) fn check_undeclared_writes(&mut self) {
        for (state_key, entity) in &self.graph.entities {
            let Some(state) = entity.as_state() else {
                continue;
            };
            let mut made: BTreeMap<EntityKey, Vec<&Transition>> = BTreeMap::new();
            for transition in &state.transitions {
                for operation in &transition.via {
                    let list = made.entry(operation.key()).or_default();
                    if !list
                        .last()
                        .is_some_and(|prev| std::ptr::eq(*prev, transition))
                    {
                        list.push(transition);
                    }
                }
            }
            for (key, transitions) in made {
                let Some(entity) = self.graph.entities.get(&key) else {
                    continue;
                };
                let writes_state = |entity: &Entity| {
                    entity
                        .as_operation()
                        .is_some_and(|op| op.writes.iter().any(|target| target == state_key))
                };
                if writes_state(entity) {
                    continue;
                }
                let first = transitions[0];
                let others = match transitions.len() - 1 {
                    0 => String::new(),
                    1 => " and makes 1 other transition".to_owned(),
                    count => format!(" and makes {count} other transitions"),
                };
                self.emit(
                    Rule::ArchUndeclaredWrite,
                    format!(
                        "{key} moves {state_key} from `{}` to `{}`{others}, but does not list it in `writes`",
                        first.from.name, first.to.name
                    ),
                    entity,
                );
            }
        }
    }
}

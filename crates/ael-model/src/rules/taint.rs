//! `security/taint`: privilege boundaries, integrity sanitization gates, secret confidentiality
//! isolation, and iterative two-phase fixed-point flow taint propagation (enabled by `[ael] packs = ["security"]`).

use std::collections::{BTreeMap, BTreeSet};

use crate::entity::{
    Confidentiality, DataIntegrity, Entity, EntityBody, EntityKey, FlowSpec, InvariantCategory,
    OnErrorTarget, OperationSpec, Privilege, Step, StepTarget, TriggerSource, TypedRef,
};
use crate::graph::Graph;
use crate::rule::Rule;
use crate::rules::RuleRunner;

/// Taint lattice element for flow propagation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Taint {
    Clean,
    Tainted,
}

impl Taint {
    #[must_use]
    pub(crate) const fn is_tainted(self) -> bool {
        matches!(self, Self::Tainted)
    }

    #[must_use]
    pub(crate) const fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::Tainted, _) | (_, Self::Tainted) => Self::Tainted,
            (Self::Clean, Self::Clean) => Self::Clean,
        }
    }
}

/// Abstract state `(flow, incoming_taint)` for inter-procedural flow taint fixed-point analysis.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct FlowState {
    pub(crate) flow: EntityKey,
    pub(crate) incoming: Taint,
}

impl FlowState {
    #[must_use]
    pub(crate) const fn new(flow: EntityKey, incoming: Taint) -> Self {
        Self { flow, incoming }
    }
}

/// Violation kind propagated backward from a flow step to its enclosing flows.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum FlowViolation {
    PrivilegedSink(EntityKey),
    IntegrityLaundering {
        op: EntityKey,
        state: EntityKey,
        integrity: DataIntegrity,
    },
}

/// Stateful solver for operation-level taint queries and two-phase fixed-point flow taint propagation.
pub(crate) struct TaintSolver<'a> {
    graph: &'a Graph,
    flows: BTreeMap<EntityKey, &'a [Step]>,
    in_run_cycle: BTreeSet<EntityKey>,
    out_taint: BTreeMap<FlowState, Taint>,
    callers: BTreeMap<FlowState, BTreeSet<FlowState>>,
    worklist: BTreeSet<FlowState>,
}

impl<'a> TaintSolver<'a> {
    /// Construct a [`TaintSolver`] over `graph`, precomputing flow steps and `target`-edge cycles.
    #[must_use]
    pub(crate) fn new(graph: &'a Graph) -> Self {
        let flows = Self::collect_flow_steps(graph);
        let in_run_cycle = Self::flows_in_run_cycles(&flows);
        Self {
            graph,
            flows,
            in_run_cycle,
            out_taint: BTreeMap::new(),
            callers: BTreeMap::new(),
            worklist: BTreeSet::new(),
        }
    }

    fn collect_flow_steps(graph: &'a Graph) -> BTreeMap<EntityKey, &'a [Step]> {
        let mut flows = BTreeMap::new();
        for (key, entity) in &graph.entities {
            if let Some(flow) = entity.as_flow() {
                flows.insert(key.clone(), flow.steps.as_slice());
            }
        }
        flows
    }

    /// Flows that participate in an unconditional `run`-edge cycle (`Flow` can reach itself via >= 1
    /// flow step). Because AEL has no conditional branch syntax on steps, these flows conservatively
    /// preserve incoming taint (`out_taint(flow, Tainted)` seeded at `Tainted`) so steps following a
    /// recursive `FlowRef` remain checked rather than treated as unreachable or sanitized.
    fn flows_in_run_cycles(flows: &BTreeMap<EntityKey, &[Step]>) -> BTreeSet<EntityKey> {
        let mut cyclic = BTreeSet::new();
        for start in flows.keys() {
            let mut visited = BTreeSet::new();
            let mut stack: Vec<EntityKey> = Vec::new();
            if let Some(steps) = flows.get(start) {
                for step in *steps {
                    if let Some(target) = step.flow_key()
                        && flows.contains_key(&target)
                    {
                        stack.push(target);
                    }
                }
            }
            while let Some(cur) = stack.pop() {
                if &cur == start {
                    cyclic.insert(start.clone());
                    break;
                }
                if !visited.insert(cur.clone()) {
                    continue;
                }
                if let Some(steps) = flows.get(&cur) {
                    for step in *steps {
                        if let Some(target) = step.flow_key()
                            && flows.contains_key(&target)
                            && !visited.contains(&target)
                        {
                            stack.push(target);
                        }
                    }
                }
            }
        }
        cyclic
    }

    fn is_sanitizer_gate(&self, op_key: &EntityKey) -> bool {
        if self
            .graph
            .entities
            .get(op_key)
            .and_then(Entity::as_operation)
            .is_none()
        {
            return false;
        }
        self.graph.sanitizes(op_key).iter().any(|inv_ref| {
            let inv_key = inv_ref.key();
            self.graph
                .entities
                .get(&inv_key)
                .and_then(Entity::as_invariant)
                .is_some_and(|inv| {
                    matches!(
                        inv.category,
                        InvariantCategory::Security | InvariantCategory::Safety
                    ) && RuleRunner::enforcer_in_invariant_scope(self.graph, &inv_key, op_key)
                })
        })
    }

    fn ingests_untrusted(&self, op_key: &EntityKey) -> bool {
        let Some(op) = self
            .graph
            .entities
            .get(op_key)
            .and_then(Entity::as_operation)
        else {
            return false;
        };
        if self.op_component_privilege(op_key) == Privilege::Untrusted {
            return true;
        }
        if let Some(iface_ref) = &op.exposed_on {
            let iface_key = iface_ref.key();
            if self.graph.entities.contains_key(&iface_key)
                && self.graph.data_integrity(&iface_key) == DataIntegrity::Untrusted
            {
                return true;
            }
        }
        op.reads.iter().any(|st_ref| {
            let st_key = st_ref.key();
            self.graph.entities.contains_key(&st_key)
                && self.graph.data_integrity(&st_key) == DataIntegrity::Untrusted
        })
    }

    fn explicit_trusted_or_validated_integrity(
        &self,
        state_key: &EntityKey,
    ) -> Option<DataIntegrity> {
        if !self.graph.entities.contains_key(state_key) {
            return None;
        }
        match self
            .graph
            .security_bindings
            .get(state_key)
            .and_then(|b| b.integrity)
        {
            Some(integrity @ (DataIntegrity::Validated | DataIntegrity::Trusted)) => {
                Some(integrity)
            }
            _ => None,
        }
    }

    fn writes_explicitly_trusted_or_validated_state(
        &self,
        op: &OperationSpec,
    ) -> Option<(EntityKey, DataIntegrity)> {
        op.writes.iter().find_map(|st_ref| {
            let st_key = st_ref.key();
            self.explicit_trusted_or_validated_integrity(&st_key)
                .map(|integrity| (st_key, integrity))
        })
    }

    fn direct_secret_target(&self, op: &OperationSpec) -> Option<EntityKey> {
        if let Some(st_key) = op.reads.iter().map(TypedRef::key).find(|st_key| {
            self.graph.entities.contains_key(st_key)
                && self.graph.data_confidentiality(st_key) == Confidentiality::Secret
        }) {
            return Some(st_key);
        }
        op.exposed_on
            .as_ref()
            .map(TypedRef::key)
            .filter(|iface_key| {
                self.graph.entities.contains_key(iface_key)
                    && self.graph.data_confidentiality(iface_key) == Confidentiality::Secret
            })
    }

    fn op_component_privilege(&self, op_key: &EntityKey) -> Privilege {
        self.graph
            .owning_component(op_key)
            .map_or(Privilege::Internal, |cmp| {
                self.graph.component_privilege(&cmp)
            })
    }

    fn flow_root_taint(&self, flow: &FlowSpec) -> Taint {
        let tainted = flow
            .triggered_by
            .iter()
            .any(|trigger| match &trigger.source {
                TriggerSource::Operation(op) => self.op_introduces_taint(&op.key()),
                TriggerSource::State(state) => {
                    let k = state.key();
                    self.graph.entities.contains_key(&k)
                        && self.graph.data_integrity(&k) == DataIntegrity::Untrusted
                }
                TriggerSource::Extern(ext) => {
                    let k = ext.key();
                    self.graph.entities.contains_key(&k)
                        && self.graph.component_privilege(&k) == Privilege::Untrusted
                }
            });
        if tainted {
            Taint::Tainted
        } else {
            Taint::Clean
        }
    }

    fn find_unguarded_call_target<T>(
        &self,
        start: &EntityKey,
        skip_self: bool,
        predicate: impl Fn(&EntityKey) -> Option<T>,
    ) -> Option<(EntityKey, T)> {
        let mut visited = BTreeSet::new();
        let mut stack = Vec::new();
        if skip_self {
            visited.insert(start.clone());
            if let Some(op) = self
                .graph
                .entities
                .get(start)
                .and_then(Entity::as_operation)
            {
                stack.extend(op.calls.iter().map(TypedRef::key));
            }
        } else {
            stack.push(start.clone());
        }

        while let Some(cur) = stack.pop() {
            if !visited.insert(cur.clone()) || !self.graph.entities.contains_key(&cur) {
                continue;
            }
            if self.is_sanitizer_gate(&cur) {
                continue;
            }
            if let Some(value) = predicate(&cur) {
                return Some((cur, value));
            }
            if let Some(op) = self.graph.entities.get(&cur).and_then(Entity::as_operation) {
                for callee in op.calls.iter().map(TypedRef::key) {
                    if !visited.contains(&callee) {
                        stack.push(callee);
                    }
                }
            }
        }
        None
    }

    fn reaches_unguarded_privileged(
        &self,
        start: &EntityKey,
        skip_self: bool,
    ) -> Option<EntityKey> {
        self.find_unguarded_call_target(start, skip_self, |key| {
            (self.op_component_privilege(key) == Privilege::Privileged).then_some(())
        })
        .map(|(key, ())| key)
    }

    fn reaches_unguarded_trusted_write(
        &self,
        start: &EntityKey,
        skip_self: bool,
    ) -> Option<(EntityKey, EntityKey, DataIntegrity)> {
        self.find_unguarded_call_target(start, skip_self, |key| {
            let op = self.graph.entities.get(key)?.as_operation()?;
            self.writes_explicitly_trusted_or_validated_state(op)
        })
        .map(|(callee, (state, integrity))| (callee, state, integrity))
    }

    fn reaches_unguarded_secret(
        &self,
        start: &EntityKey,
        skip_self: bool,
    ) -> Option<(EntityKey, EntityKey)> {
        self.find_unguarded_call_target(start, skip_self, |key| {
            let op = self.graph.entities.get(key)?.as_operation()?;
            self.direct_secret_target(op)
        })
    }

    fn op_introduces_taint(&self, op_key: &EntityKey) -> bool {
        self.find_unguarded_call_target(op_key, false, |key| {
            self.ingests_untrusted(key).then_some(())
        })
        .is_some()
    }

    fn eval_non_flow_out_taint(&self, target: &StepTarget, in_taint: Taint) -> Taint {
        match target {
            StepTarget::Operation(op_ref) => {
                let op_key = op_ref.key();
                if !self.graph.entities.contains_key(&op_key) {
                    return in_taint;
                }
                if in_taint.is_tainted() && self.is_sanitizer_gate(&op_key) {
                    return Taint::Clean;
                }
                if in_taint.is_tainted() || self.op_introduces_taint(&op_key) {
                    Taint::Tainted
                } else {
                    Taint::Clean
                }
            }
            StepTarget::Component(cmp_ref) => {
                let cmp_key = cmp_ref.key();
                if !self.graph.entities.contains_key(&cmp_key) {
                    return in_taint;
                }
                if in_taint.is_tainted()
                    || self.graph.component_privilege(&cmp_key) == Privilege::Untrusted
                {
                    Taint::Tainted
                } else {
                    Taint::Clean
                }
            }
            StepTarget::Extern(ext_ref) => {
                let ext_key = ext_ref.key();
                if !self.graph.entities.contains_key(&ext_key) {
                    return in_taint;
                }
                if in_taint.is_tainted()
                    || self.graph.component_privilege(&ext_key) == Privilege::Untrusted
                {
                    Taint::Tainted
                } else {
                    Taint::Clean
                }
            }
            StepTarget::Flow(_) => in_taint,
        }
    }

    fn direct_non_flow_violation(
        &self,
        target: &StepTarget,
        in_taint: Taint,
    ) -> Option<FlowViolation> {
        if !in_taint.is_tainted() {
            return None;
        }
        match target {
            StepTarget::Operation(op_ref) => {
                let op_key = op_ref.key();
                if !self.graph.entities.contains_key(&op_key) || self.is_sanitizer_gate(&op_key) {
                    return None;
                }
                if let Some(priv_op) = self.reaches_unguarded_privileged(&op_key, false) {
                    return Some(FlowViolation::PrivilegedSink(priv_op));
                }
                self.reaches_unguarded_trusted_write(&op_key, false).map(
                    |(op, state, integrity)| FlowViolation::IntegrityLaundering {
                        op,
                        state,
                        integrity,
                    },
                )
            }
            StepTarget::Component(cmp_ref) => {
                let cmp_key = cmp_ref.key();
                if !self.graph.entities.contains_key(&cmp_key) {
                    return None;
                }
                (self.graph.component_privilege(&cmp_key) == Privilege::Privileged)
                    .then_some(FlowViolation::PrivilegedSink(cmp_key))
            }
            StepTarget::Extern(ext_ref) => {
                let ext_key = ext_ref.key();
                if !self.graph.entities.contains_key(&ext_key) {
                    return None;
                }
                (self.graph.component_privilege(&ext_key) == Privilege::Privileged)
                    .then_some(FlowViolation::PrivilegedSink(ext_key))
            }
            StepTarget::Flow(_) => None,
        }
    }

    fn read_joined_flow_out(&self, callee: &EntityKey, in_taint: Taint) -> Taint {
        let from_clean = self
            .out_taint
            .get(&FlowState::new(callee.clone(), Taint::Clean))
            .copied()
            .unwrap_or(Taint::Clean);
        let from_tainted = if in_taint.is_tainted() {
            self.out_taint
                .get(&FlowState::new(callee.clone(), Taint::Tainted))
                .copied()
                .unwrap_or(Taint::Clean)
        } else {
            Taint::Clean
        };
        from_clean.join(from_tainted)
    }

    fn discover(&mut self, state: FlowState) {
        if !self.out_taint.contains_key(&state) {
            let seed = if state.incoming.is_tainted() && self.in_run_cycle.contains(&state.flow) {
                Taint::Tainted
            } else {
                Taint::Clean
            };
            self.out_taint.insert(state.clone(), seed);
            self.worklist.insert(state);
        }
    }

    fn eval_phase1_step(&mut self, state: &FlowState, step: &Step, step_in: Taint) -> Taint {
        let run_out = match &step.run {
            Some(StepTarget::Flow(f_ref)) if self.flows.contains_key(&f_ref.key()) => {
                let target = f_ref.key();
                let callee_clean = FlowState::new(target.clone(), Taint::Clean);
                self.discover(callee_clean.clone());
                self.callers
                    .entry(callee_clean)
                    .or_default()
                    .insert(state.clone());
                if step_in.is_tainted() {
                    let callee_tainted = FlowState::new(target.clone(), Taint::Tainted);
                    self.discover(callee_tainted.clone());
                    self.callers
                        .entry(callee_tainted)
                        .or_default()
                        .insert(state.clone());
                }
                self.read_joined_flow_out(&target, step_in)
            }
            Some(target) => self.eval_non_flow_out_taint(target, step_in),
            None => step_in,
        };

        // Recovery branches do not alter the caller's success-path `out_taint`, but we
        // must still discover and converge any subflows reachable from `on_error`.
        if let Some(OnErrorTarget::Flow(f_ref)) = &step.on_error {
            let target = f_ref.key();
            if self.flows.contains_key(&target) {
                let err_in = step_in.join(run_out);
                self.discover(FlowState::new(target.clone(), Taint::Clean));
                if err_in.is_tainted() {
                    self.discover(FlowState::new(target, Taint::Tainted));
                }
            }
        }

        run_out
    }

    /// Phase 1: monotone worklist converging `out_taint` for all reachable `(Flow, incoming_taint)`
    /// states (discovering states across both `run` and `on_error` edges).
    /// Phase 2: iterative multi-source backward sink propagation over the converged state graph.
    pub(crate) fn solve(
        mut self,
        roots: impl IntoIterator<Item = FlowState>,
    ) -> (BTreeMap<FlowState, FlowViolation>, usize) {
        for root in roots {
            self.discover(root);
        }

        let mut eval_count = 0usize;
        while let Some(state) = self.worklist.pop_first() {
            eval_count += 1;
            let next_out = match self.flows.get(&state.flow).copied() {
                Some(steps) if !steps.is_empty() => {
                    let mut taint = state.incoming;
                    for step in steps {
                        taint = self.eval_phase1_step(&state, step, taint);
                    }
                    taint
                }
                _ => state.incoming,
            };

            let cur = self.out_taint.get_mut(&state).expect("state discovered");
            if next_out.is_tainted() && !cur.is_tainted() {
                *cur = Taint::Tainted;
                if let Some(deps) = self.callers.get(&state) {
                    for dep in deps {
                        self.worklist.insert(dep.clone());
                    }
                }
            }
        }

        // Phase 2: build the static call graph and direct violations once from the converged
        // `out_taint` table, then propagate deterministic sink targets backward iteratively.
        let mut direct_violations: BTreeMap<FlowState, FlowViolation> = BTreeMap::new();
        let mut rev_edges: BTreeMap<FlowState, BTreeSet<FlowState>> = BTreeMap::new();

        for state in self.out_taint.keys() {
            let Some(steps) = self.flows.get(&state.flow).copied() else {
                continue;
            };
            if steps.is_empty() {
                continue;
            }

            let mut step_in = state.incoming;
            for step in steps {
                let run_out = match &step.run {
                    Some(StepTarget::Flow(f_ref)) if self.flows.contains_key(&f_ref.key()) => {
                        let target = f_ref.key();
                        rev_edges
                            .entry(FlowState::new(target.clone(), step_in))
                            .or_default()
                            .insert(state.clone());
                        self.read_joined_flow_out(&target, step_in)
                    }
                    Some(target) => {
                        if let Some(sink) = self.direct_non_flow_violation(target, step_in) {
                            direct_violations.entry(state.clone()).or_insert(sink);
                        }
                        self.eval_non_flow_out_taint(target, step_in)
                    }
                    None => step_in,
                };

                if let Some(err_target) = &step.on_error {
                    let err_in = step_in.join(run_out);
                    match err_target {
                        OnErrorTarget::Flow(f_ref) if self.flows.contains_key(&f_ref.key()) => {
                            rev_edges
                                .entry(FlowState::new(f_ref.key(), err_in))
                                .or_default()
                                .insert(state.clone());
                        }
                        other => {
                            if let Some(sink) =
                                self.direct_non_flow_violation(&other.to_step_target(), err_in)
                            {
                                direct_violations.entry(state.clone()).or_insert(sink);
                            }
                        }
                    }
                }

                step_in = run_out;
            }
        }

        let mut violating_sinks: BTreeMap<FlowState, FlowViolation> = BTreeMap::new();
        let mut queue: BTreeSet<(usize, FlowViolation, FlowState)> = BTreeSet::new();
        for (state, sink) in direct_violations {
            queue.insert((0, sink, state));
        }
        while let Some((dist, sink, state)) = queue.pop_first() {
            if violating_sinks.contains_key(&state) {
                continue;
            }
            violating_sinks.insert(state.clone(), sink.clone());
            if let Some(parents) = rev_edges.get(&state) {
                for parent in parents {
                    if !violating_sinks.contains_key(parent) {
                        queue.insert((dist + 1, sink.clone(), parent.clone()));
                    }
                }
            }
        }

        (violating_sinks, eval_count)
    }
}

/// `key`, followed by the owning component in parentheses for an operation or state.
fn with_owner(graph: &Graph, key: &EntityKey) -> String {
    match graph.entities.get(key).and_then(Entity::owner) {
        Some(owner) => format!("{key} ({owner})"),
        None => key.to_string(),
    }
}

impl RuleRunner<'_> {
    /// Check privilege, integrity, and confidentiality boundaries across operations and flows (`security/taint`).
    pub(crate) fn check_taint(&mut self) {
        let graph = self.graph;
        let solver = TaintSolver::new(graph);
        let mut flow_entities: Vec<(&EntityKey, &Entity, &FlowSpec)> = Vec::new();

        for (key, entity) in &self.graph.entities {
            match &entity.body {
                EntityBody::Operation(op) => {
                    let privilege = solver.op_component_privilege(key);
                    let owner = op.owner.key();
                    let sanitized = solver.is_sanitizer_gate(key);
                    let untrusted_in = solver.ingests_untrusted(key);
                    let introduces_taint = !sanitized && solver.op_introduces_taint(key);

                    // Clause 1: Direct or callee-pulled unguarded privileged sink.
                    if privilege == Privilege::Privileged && introduces_taint {
                        self.emit(
                            Rule::SecurityTaint,
                            format!(
                                "{key} in privileged {owner} ingests untrusted input without sanitizing a scoped security/safety invariant"
                            ),
                            entity,
                        );
                    }

                    // Clause 2 (Operation.calls): Unguarded tainted op reaches privileged op without sanitizer gate.
                    if untrusted_in
                        && !sanitized
                        && let Some(priv_op) = solver.reaches_unguarded_privileged(key, true)
                    {
                        self.emit(
                            Rule::SecurityTaint,
                            format!(
                                "{key} propagates untrusted input to privileged {} without an intermediate sanitizer gate (`sanitizes`)",
                                with_owner(graph, &priv_op)
                            ),
                            entity,
                        );
                    }

                    // Clause 3a: Integrity laundering (direct or via unguarded callees into explicitly bound `validated`/`trusted` state).
                    if introduces_taint {
                        for st_ref in &op.writes {
                            let st_key = st_ref.key();
                            if let Some(st_integrity) =
                                solver.explicit_trusted_or_validated_integrity(&st_key)
                            {
                                self.emit(
                                    Rule::SecurityTaint,
                                    format!(
                                        "{key} launders untrusted input into `{st_integrity}` state {st_key} without sanitizing a scoped security/safety invariant"
                                    ),
                                    entity,
                                );
                            }
                        }
                    }
                    if untrusted_in
                        && !sanitized
                        && let Some((callee_op, st_key, st_integrity)) =
                            solver.reaches_unguarded_trusted_write(key, true)
                    {
                        self.emit(
                            Rule::SecurityTaint,
                            format!(
                                "{key} launders untrusted input via {} into `{st_integrity}` state {st_key} without an intermediate sanitizer gate (`sanitizes`)",
                                with_owner(graph, &callee_op)
                            ),
                            entity,
                        );
                    }

                    // Clause 3b: Secret confidentiality exposure (direct reads/exposed_on or via unguarded callees).
                    if privilege == Privilege::Untrusted && !sanitized {
                        for st_ref in &op.reads {
                            let st_key = st_ref.key();
                            if !self.graph.entities.contains_key(&st_key) {
                                continue;
                            }
                            if self.graph.data_confidentiality(&st_key) == Confidentiality::Secret {
                                self.emit(
                                    Rule::SecurityTaint,
                                    format!(
                                        "{key} in untrusted {owner} reads `secret` state {st_key} without sanitizing a scoped security/safety invariant"
                                    ),
                                    entity,
                                );
                            }
                        }
                        if let Some(iface_ref) = &op.exposed_on {
                            let iface_key = iface_ref.key();
                            if self.graph.entities.contains_key(&iface_key)
                                && self.graph.data_confidentiality(&iface_key)
                                    == Confidentiality::Secret
                            {
                                self.emit(
                                    Rule::SecurityTaint,
                                    format!(
                                        "{key} in untrusted {owner} accesses `secret` interface {iface_key} without sanitizing a scoped security/safety invariant"
                                    ),
                                    entity,
                                );
                            }
                        }
                        if let Some((callee_op, secret_target)) =
                            solver.reaches_unguarded_secret(key, true)
                        {
                            self.emit(
                                Rule::SecurityTaint,
                                format!(
                                    "{key} in untrusted {owner} accesses `secret` {secret_target} via {} without an intermediate sanitizer gate (`sanitizes`)",
                                    with_owner(graph, &callee_op)
                                ),
                                entity,
                            );
                        }
                    }
                }
                EntityBody::Flow(flow) => {
                    flow_entities.push((key, entity, flow));
                }
                _ => {}
            }
        }

        if flow_entities.is_empty() {
            return;
        }

        // Clause 2 & 3a (Flow.triggered_by + Flow.steps): two-phase iterative fixed-point analysis over
        // `(Flow, incoming_taint)` states, supporting sequential step propagation, isolated `on_error`
        // recovery branches, and cycle-safe recursive subflows without exponential blowup.
        let flow_roots: Vec<(&EntityKey, &Entity, FlowState)> = flow_entities
            .into_iter()
            .map(|(k, entity, flow)| {
                let root_state = FlowState::new(k.clone(), solver.flow_root_taint(flow));
                (k, entity, root_state)
            })
            .collect();

        let (sinks, _) = solver.solve(flow_roots.iter().map(|(_, _, state)| state.clone()));
        for (key, entity, root_state) in flow_roots {
            if let Some(violation) = sinks.get(&root_state) {
                match violation {
                    FlowViolation::PrivilegedSink(priv_target) => self.emit(
                        Rule::SecurityTaint,
                        format!(
                            "{key} propagates untrusted input across steps into privileged {} without an intermediate sanitizer gate (`sanitizes`)",
                            with_owner(graph, priv_target)
                        ),
                        entity,
                    ),
                    FlowViolation::IntegrityLaundering {
                        op,
                        state,
                        integrity,
                    } => self.emit(
                        Rule::SecurityTaint,
                        format!(
                            "{key} propagates untrusted input across steps into {}, laundering it into `{integrity}` state {state} without an intermediate sanitizer gate (`sanitizes`)",
                            with_owner(graph, op)
                        ),
                        entity,
                    ),
                };
            }
        }
    }
}

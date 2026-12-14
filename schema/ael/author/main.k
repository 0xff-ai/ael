"""Hierarchical authoring forms. Only canonical entities and bindings enter the live bundle."""
import ael
import ael.impl
import ael.ref

# Reserve authoring metadata outside the canonical schema.
_fields = lambda body {
    {k:v for k,v in body if k not in ["build", "bindings"]}
}

# Supply the enclosing reference to an implementation or pack binding.
_bind = lambda target, body {
    assert "target" not in body, "An inline binding inherits its target"
    binding = body.build(target, _fields(body)) if "build" in body else impl.Bind(target) {**body}
    assert binding.target.kind == target.kind and binding.target.id == target.id, "Builder must preserve the inline binding target"
    binding
}

# Validate the identity returned by an extension before attaching evidence.
_child = lambda owner, name, body, defaultBuild, target {
    assert all k in body {k not in ["component", "id", "kind"]}, "A nested entity inherits its identity"
    entity = body.build(owner, name, _fields(body)) if "build" in body else defaultBuild(owner, name, _fields(body))
    assert entity.kind == target.kind and entity.id == target.id and entity.component.id == owner.id, "Builder must preserve the nested entity identity"
    {value = entity, evidence = [_bind(target, b) for b in body.bindings or []]}
}

# Default constructor for owned state.
_state = lambda owner, name, fields {ael.State(owner, name) {**fields}}
# Default constructor for owned operations.
_operation = lambda owner, name, fields {ael.Operation(owner, name) {**fields}}
# Default constructor for owned configuration.
_config = lambda owner, name, fields {ael.Config(owner, name) {**fields}}

schema ComponentTree[slug: str]:
    """Declare a component and its keyed children."""
    definition: {str:any} # Component fields and optional inline bindings.
    states: {str:{str:any}} = {} # State definitions keyed by local slug.
    operations: {str:{str:any}} = {} # Operation definitions keyed by local slug.
    configs: {str:{str:any}} = {} # Configuration definitions keyed by local slug.
    _owner: ael.ComponentRef = ref.component(slug) # Typed handle shared by children and bindings.
    _component: ael.Component = ael.Component(slug) {**_fields(definition)} # Canonical owner.
    _bindings: [any] = [_bind(_owner, b) for b in definition.bindings or []] # Owner evidence.
    _states: [{str:any}] = [_child(_owner, k, v, _state, _owner.state(k)) for k,v in states] # State instances and evidence.
    _operations: [{str:any}] = [_child(_owner, k, v, _operation, _owner.operation(k)) for k,v in operations] # Operation instances and evidence.
    _configs: [{str:any}] = [_child(_owner, k, v, _config, _owner.config(k)) for k,v in configs] # Config instances and evidence.

    check:
        all k in definition {k not in ["id", "kind", "build"]}, "A component definition inherits its identity"

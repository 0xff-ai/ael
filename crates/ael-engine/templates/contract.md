{% import "rules.md" as facts -%}
# Edit contract: {{ file }}{% if !contract.exists %} (does not exist yet){% endif %}
{{ owners }} | {{ contract.kind }} | boundaries {% if !contract.boundaries_enforced %}not {% endif %}enforced
{%- for owner in contract.owners %}
  {%- if owner.primary %}
    {%- if let Some(purpose) = contract.owner_purpose(owner) %}
- `{{ owner.entity }}` (`{{ owner.glob }}`): {{ purpose }}
    {%- endif %}
    {%- for (name, value) in owner.extra %}
- `{{ owner.entity }}` ext `{{ name }}` = `{{ value }}`
    {%- endfor %}
  {%- endif %}
{%- endfor %}
{%- for note in contract.notes %}
> {{ note.message }}
{%- endfor %}
{%- if !full %}
{{ boundaries.trim_end() }}
{%- else %}
{%- if !contract.forbids.is_empty() %}

## {% if let FileKind::Directory = contract.kind %}Import boundaries for owned files{% else %}Must not import{% endif %}
{%- for rule in contract.forbids %}
- `{{ rule.target }}` — declared by `{{ rule.declared_by }}`{% if let Some(reason) = rule.reason %}: {{ reason }}{% endif %}{% if !rule.per.is_empty() %} (per {{ rule.per|join(", ") }}){% endif %}
{%- endfor %}
{%- endif %}
{%- if !contract.dependencies.is_empty() %}

## Dependencies
{%- for dependency in contract.dependencies %}
- {% if contract.owners.len() > 1 %}`{{ dependency.from }}` → {% endif %}`{{ dependency.to }}`
  {%- for detail in crate::render::dependency_details(dependency.usage, dependency.purpose.as_deref()) %}
  - {{ detail }}
  {%- endfor %}
{%- endfor %}
{%- else if !contract.uses.is_empty() %}

Declared dependencies: {{ contract.uses|join(", ") }}
{%- endif %}
{%- endif %}
{%- if !contract.forbidden_effects.is_empty() %}


{%- for rule in contract.forbidden_effects %}
!EFFECTS {{ rule.entity }}: {{ rule.effects|join(", ") }}
{%- endfor %}
{%- endif %}
{%- if !contract.anchors.is_empty() %}

LOCKED
{%- for anchor in contract.anchors %}
- `{{ anchor.symbol }}` {% if *anchor.lines[0] == 0 %}(declared, unresolved){% else %}(L{{ anchor.lines[0] }}-{{ anchor.lines[1] }}){% endif %} | {{ anchor.entities|join(", ") }} | {{ anchor.lock_state.label() }}
  {%- for (entity, purposes) in anchor.purposes %}
  {%- for purpose in purposes %}
  {%- if contract.distinct_purpose(entity, purpose) %}
  - {% if anchor.entities.len() > 1 %}`{{ entity }}` {% endif %}purpose: {{ purpose }}
  {%- endif %}
  {%- endfor %}
  {%- endfor %}
  {%- if let Some(signature) = anchor.signature && (full || matches!(anchor.lock_state, LockState::Match | LockState::SignatureChanged)) %}
  - sig: `{{ signature }}`
  {%- endif %}
{%- endfor %}
{%- endif %}
{%- if !contract.code_bindings.is_empty() %}

BINDINGS
{%- for site in contract.code_bindings %}
- `{{ site.entity }}` — {% if let Some(label) = site.label %}`@ael-label {{ label.tag }}` (line {{ label.line }}){% else %}Whole file{% endif %}
  {%- if let Some(purpose) = site.purpose && contract.distinct_purpose(site.entity, purpose) %}
  - {{ purpose }}
  {%- endif %}
{%- endfor %}
{%- endif %}
{%- if !operations.is_empty() %}

OPERATIONS
{%- for (id, operation) in operations %}
OP {{ id }}: {{ operation.statement }}
    {%- for g in operation.when %}
  WHEN {{ g.config }}={{ g.any_of.join("|") }}
{%- endfor %}
    {%- if !operation.direct_effects.is_empty() %}
  EFFECTS {{ operation.direct_effects|join(", ") }}
    {%- endif %}
    {{- facts::references("SATISFIES", operation.satisfies) }}
    {%- if full %}
    {{- facts::references("preserves", operation.preserves) }}
    {%- else %}
    {{- facts::references("PRESERVES", operation.preserves) }}
    {%- endif %}
    {%- if let Some(description) = operation.description %}
  - {{ description }}
    {%- endif %}
    {%- if full && let Some(rationale) = operation.rationale %}
  - Why — {{ rationale }}
    {%- endif %}
    {%- for pre in operation.pre %}
  PRE {{ pre }}
    {%- endfor %}
    {%- for post in operation.post %}
  POST {{ post }}
    {%- endfor %}
    {%- for (name, description) in operation.errors %}
  ERR `{{ name }}`: {{ description }}
    {%- endfor %}
    {%- for (name, value) in operation.extra %}
  EXT `{{ name }}` = `{{ value }}`
    {%- endfor %}
{%- endfor %}
{%- endif %}
{%- for (section, entries) in rules %}
{%- if !entries.is_empty() %}

{% if full %}## {{ section }}{% else %}{{ section|upper }}{% endif %}
{%- for rule in entries.iter() %}
- `{{ rule.entity }}` ({{ rule.category }}, via `{{ rule.via }}`) — {{ rule.statement }}
  {{- facts::qualifications(rule) }}
  {%- if full && let Some(rationale) = rule.rationale %}
  - Why — {{ rationale }}
  {%- endif %}
{%- endfor %}
{%- endif %}
{%- endfor %}
{%- if full && !contract.assumptions.is_empty() %}

## Assumptions
{%- for assumption in contract.assumptions %}
- `{{ assumption.key }}` ({{ assumption.status }}) — {{ assumption.statement }}
  - If broken — {{ assumption.if_broken }}
{%- endfor %}
{%- endif %}

{{ inherited.trim_end() }}
{%- if full || !contract.verifiers.is_empty() %}
{% if full %}## Verify after editing{% else %}VERIFY{% endif %}
{%- for verifier in contract.verifiers %}
- `{{ verifier.target }}`{% if let Some(file) = verifier.file %}{% if verifier.kind != "file" %} (`{{ file }}{% if let Some(line) = verifier.line %}:{{ line }}{% endif %}`){% endif %}{% endif %} — {{ verifier.entity }}{% if let Some(purpose) = verifier.purpose %}: {{ purpose }}{% endif %}
{%- endfor %}
{%- if contract.verifiers.is_empty() %}
{%- if !contract.component_verifiers.is_empty() %}
No verifier covers this file. Run the verifiers of its component:
{%- for verifier in contract.component_verifiers %}
- `{{ verifier.target }}`{% if let Some(file) = verifier.file %}{% if verifier.kind != "file" %} (`{{ file }}{% if let Some(line) = verifier.line %}:{{ line }}{% endif %}`){% endif %}{% endif %} — {{ verifier.entity }}{% if let Some(purpose) = verifier.purpose %}: {{ purpose }}{% endif %}
{%- endfor %}
{%- else if contract.owners.is_empty() %}
No verifier covers this file.
{%- else %}
No verifier covers this file or its component.
{%- endif %}
{%- endif %}
{%- endif %}
{%- if !contract.tests.is_empty() %}
- co-located, not bound: {{ contract.tests|join(", ") }}
{%- endif %}
{%- if !contract.under_test.is_empty() %}

Under test: {{ contract.under_test|join(", ") }}
{%- endif %}
{%- if full && !contract.decisions.is_empty() %}

Decision: {% for decision in contract.decisions %}{% if !loop.first %}, {% endif %}`{{ decision.entity }}` (via `{{ decision.via }}`){% endfor %}
{%- endif %}
{%- if !full && !shared && !contract.also_in_scope.is_empty() %}
REFS also_in_scope:{% for (_,ids) in also_in_scope %}{% if !ids.is_empty() %} {{ ids.join(",") }}{% endif %}{% endfor %}
{%- else if full && !contract.also_in_scope.is_empty() %}

## Also in scope
{%- for (label, ids) in also_in_scope %}
{%- if !ids.is_empty() %}
- {{ label }}: {% for id in ids.iter() %}{% if !loop.first %}, {% endif %}`{{ id }}`{% endfor %}
{%- endif %}
{%- endfor %}

Expand any id: `ael inspect <id>`
{%- endif %}
{%- if full && let Some(entity) = history %}

History: `ael history {{ entity }}`
{%- endif %}

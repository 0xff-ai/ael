{% import "rules.md" as facts -%}
{% let multiple_owners = contract.owners.len() > 1 -%}
# Edit contract: {{ file }}{% if !contract.exists %} (does not exist yet){% endif %}

{% for owner in owners -%}
  {% if !loop.first %} | {% endif -%}
  owner `{{ owner.entity }}` ({% if owner.glob.is_empty() %}anchor binding{% else %}`{{ owner.glob }}`{% endif %})
  {%- if let Some(parent) = owner.parent %}, child of `{{ parent }}`{% endif %}
{%- else -%}
  unowned
{%- endfor %} | {{ contract.kind }} | boundaries {% if !contract.boundaries_enforced %}not {% endif %}enforced
{%- for owner in owners %}
  {%- if let Some(purpose) = owner.purpose %}
- {% if multiple_owners %}`{{ owner.entity }}`: {% endif %}{{ purpose }}
  {%- endif %}
  {%- for (name, value) in owner.extra %}
- `{{ owner.entity }}` ext `{{ name }}` = `{{ value }}`
  {%- endfor %}
{%- endfor %}
{%- for note in contract.notes %}
> {{ note.message }}
{%- endfor %}
{%- if let FileKind::Directory = contract.kind && !contract.forbids.is_empty() %}
Import boundaries for owned files:
{%- endif %}
{%- for rule in contract.forbids %}
- !IMPORT `{{ rule.target }}` (by {{ rule.declared_by }}{% if !rule.per.is_empty() %}, per {{ rule.per|join(", ") }}{% endif %})
  {%- if let Some(reason) = rule.reason %} — {{ reason }}{% endif %}
{%- endfor %}
{%- for rule in contract.forbidden_effects %}
- !EFFECTS {{ rule.entity }}: {{ rule.effects|join(", ") }}
{%- endfor %}
{%- for dep in contract.dependencies %}
- USE {% if full || multiple_owners %}{{ dep.from }} → {% endif %}{{ dep.to }}
  {%- if !dep.usage.via.is_empty() %} via {{ dep.usage.via|join(", ") }}{% endif %}
  {%- if full && let Some(purpose) = dep.purpose %} — {{ purpose }}{% endif %}
  {%- for (part, origin) in dep.usage.parts %}
    {%- if origin.declared %}
  - Use.parts {{ part }}
    {%- endif %}
    {%- for source in origin.declared_callers %}
  - Operation.calls {{ source }} → {{ part }}
    {%- endfor %}
  {%- endfor %}
  {%- if let Some(lines) = dep.observed_import_lines %}
  - observed import lines {% if lines.is_empty() %}none{% else %}{{ lines|join(", ") }}{% endif %}
  {%- endif %}
{%- endfor %}
{%- if !contract.anchors.is_empty() %}

LOCKED
{%- for anchor in contract.anchors %}
- `{{ anchor.symbol }}` ({{ self::anchor_range(anchor.lines) }}) | {{ anchor.entities|join(", ") }} | {{ anchor.lock_state.label() }}
  {%- for (entity, purposes) in anchor.purposes %}
  - `{{ entity }}` purpose: {{ purposes|join(" ") }}
  {%- endfor %}
  {%- if let Some(signature) = anchor.signature %}
  - sig: `{{ signature }}`
  {%- endif %}
{%- endfor %}
{%- endif %}
{%- if !contract.code_bindings.is_empty() %}

## Code bindings
{%- for binding in contract.code_bindings %}
- `{{ binding.entity }}`{% if let Some(label) = binding.label %} at `@ael-label {{ label.tag }}` (line {{ label.line }}){% endif %}
  {%- if let Some(purpose) = binding.purpose %}: {{ purpose }}{% endif %}
{%- endfor %}
{%- endif %}
{%- if !contract.operations.is_empty() %}

OPERATIONS
{%- for (id, operation) in contract.operations %}
OP {{ id }}: {% if full %}{{ operation.title }} — {% endif %}{{ operation.statement }}
    {%- for gate in operation.when %}
  WHEN {{ gate.config }}={{ gate.any_of.join("|") }}
    {%- endfor %}
    {%- if !operation.direct_effects.is_empty() %}
  EFFECTS {{ operation.direct_effects|join(", ") }}
    {%- endif %}
    {{- facts::references("SATISFIES", operation.satisfies) }}
    {{- facts::references("PRESERVES", operation.preserves) }}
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
- `{{ rule.entity }}` ({{ rule.category }}, via `{{ rule.via }}`) — {% if full %}{{ rule.title }} — {% endif %}{{ rule.statement }}
  {{- facts::qualifications(rule) }}
  {%- if full && let Some(rationale) = rule.rationale %}
  - Why — {{ rationale }}
  {%- endif %}
{%- endfor %}
{%- endif %}
{%- endfor %}
{%- if !contract.assumptions.is_empty() %}

## Assumptions
{%- for assumption in contract.assumptions %}
- `{{ assumption.key }}` ({{ assumption.status }}): {{ assumption.statement }} If broken: {{ assumption.if_broken }}
{%- endfor %}
{%- endif %}

{%- if !contract.unverified_gaps.is_empty() %}
## UNVERIFIED GAPS
{%- for gap in contract.unverified_gaps %}
- `{{ gap.entity }}`{% if gap.partial %} (partial){% endif %}: {{ gap.reason }}
{%- endfor %}
{%- endif %}

## Verify after editing
{%- if contract.verifiers.is_empty() %}
  {%- if !contract.component_verifiers.is_empty() %}
No verifier covers this file. Run the verifiers of its component:
  {%- else if contract.owners.is_empty() %}
No verifier covers this file.
  {%- else %}
No verifier covers this file or its component.
  {%- endif %}
{%- endif %}
{%- for verifier in verifiers %}
- `{{ verifier.target }}`
  {%- if verifier.kind != "file" && let Some(path) = verifier.file %} (`{{ path }}
    {%- if let Some(line) = verifier.line %}:{{ line }}{% endif -%}
  `)
  {%- endif %} — {{ verifier.entity }}
  {%- if let Some(purpose) = verifier.purpose %}: {{ purpose }}{% endif %}
{%- endfor %}
{%- if !contract.tests.is_empty() %}
- co-located, not bound: {{ contract.tests|join(", ") }}
{%- endif %}
{%- if !contract.under_test.is_empty() %}

Under test: {{ contract.under_test|join(", ") }}
{%- endif %}
{%- if !contract.decisions.is_empty() %}

Decision: {% for decision in contract.decisions -%}
  {% if !loop.first %}, {% endif -%}
  `{{ decision.entity }}` (via `{{ decision.via }}`)
{%- endfor %}
{%- endif %}
{%- if !contract.linked_records.is_empty() %}

## Linked pack records
{%- for rec in contract.linked_records %}
- `{{ rec.base_schema }}`{% if let Some(id) = rec.id %} `{{ id }}`{% endif %}{% if rec.priority.is_some() || rec.status.is_some() %} [{% if let Some(p) = rec.priority %}{{ p }}{% endif %}{% if rec.priority.is_some() && rec.status.is_some() %}, {% endif %}{% if let Some(s) = rec.status %}{{ s }}{% endif %}]{% endif %}{% if let Some(title) = rec.title %} — {{ title }}{% endif %} (via `{{ rec.via }}`)
{%- endfor %}
{%- endif %}
{%- if !contract.also_in_scope.is_empty() %}

## Also in scope
{%- for (label, ids) in also_in_scope %}
{%- if !ids.is_empty() %}
- {{ label }}: {{ crate::render::code_list(ids.iter()) }}
{%- endif %}
{%- endfor %}
{%- if full %}
Expand any id: `ael inspect <id>`
{%- endif %}
{%- endif %}
{%- if full && let Some(entity) = history %}

History: `ael history {{ entity }}`
{%- endif %}

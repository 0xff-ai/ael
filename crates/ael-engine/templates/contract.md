{% macro gates(when) -%}
{%- for gate in when.iter() %}
  - {% if loop.first %}Only when{% else %}and{% endif %} `{{ gate.config }}` is {% for value in gate.any_of %}{% if !loop.first %} or {% endif %}`{{ value }}`{% endfor %}
{%- endfor -%}
{%- endmacro -%}
{% macro references(label, ids) -%}
{%- if !ids.is_empty() %}
  - {{ label }} {% for id in ids.iter() %}{% if !loop.first %}, {% endif %}`{{ id }}`{% endfor %}
{%- endif -%}
{%- endmacro -%}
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
{%- if !contract.forbidden_effects.is_empty() %}

## Forbidden effects
{%- for rule in contract.forbidden_effects %}
- `{{ rule.entity }}`: {{ rule.effects|join(", ") }}
{%- endfor %}
{%- endif %}
{%- if !contract.anchors.is_empty() %}

## Locked code in this file
{%- for anchor in contract.anchors %}
- `{{ anchor.symbol }}` {% if *anchor.lines[0] == 0 %}(declared, unresolved){% else %}(lines {{ anchor.lines[0] }}–{{ anchor.lines[1] }}){% endif %} | {{ anchor.entities|join(", ") }} | {{ anchor.lock_state.label() }}
  {%- if anchor.purposes.is_empty() %}
  {%- if let Some(purpose) = anchor.purpose %}
  - purpose: {{ purpose }}
  {%- endif %}
  {%- else %}
  {%- for (entity, purposes) in anchor.purposes %}
  {%- for purpose in purposes %}
  - {% if anchor.entities.len() > 1 %}`{{ entity }}` {% endif %}purpose: {{ purpose }}
  {%- endfor %}
  {%- endfor %}
  {%- endif %}
  {%- if let Some(signature) = anchor.signature %}
  - Signature: `{{ signature }}`
  {%- endif %}
{%- endfor %}
{%- endif %}
{%- if !contract.code_bindings.is_empty() %}

## Code bindings
{%- for site in contract.code_bindings %}
- `{{ site.entity }}` — {% if let Some(label) = site.label %}`@ael-label {{ label.tag }}` (line {{ label.line }}){% else %}Whole file{% endif %}
  {%- if let Some(purpose) = site.purpose %}
  - {{ purpose }}
  {%- endif %}
{%- endfor %}
{%- endif %}
{%- if !operations.is_empty() %}

## Operations
{%- for (id, operation) in operations %}
- `{{ id }}` — {{ operation.statement }}
    {{- gates(operation.when) }}
    {%- if !operation.direct_effects.is_empty() %}
  - Direct effects — {{ operation.direct_effects|join(", ") }}
    {%- endif %}
    {{- references("satisfies", operation.satisfies) }}
    {{- references("preserves", operation.preserves) }}
    {%- if let Some(description) = operation.description %}
  - {{ description }}
    {%- endif %}
    {%- if let Some(rationale) = operation.rationale %}
  - Why — {{ rationale }}
    {%- endif %}
    {%- for pre in operation.pre %}
  - pre: {{ pre }}
    {%- endfor %}
    {%- for post in operation.post %}
  - post: {{ post }}
    {%- endfor %}
    {%- for (name, description) in operation.errors %}
  - error `{{ name }}`: {{ description }}
    {%- endfor %}
    {%- for (name, value) in operation.extra %}
  - ext `{{ name }}` = `{{ value }}`
    {%- endfor %}
{%- endfor %}
{%- endif %}
{%- for (section, entries) in rules %}
{%- if !entries.is_empty() %}

## {{ section }}
{%- for rule in entries.iter() %}
- `{{ rule.entity }}` ({{ rule.category }}, via `{{ rule.via }}`) — {{ rule.statement }}
  {{- gates(rule.when) }}
  {%- if let Some(description) = rule.description %}
  - {{ description }}
  {%- endif %}
  {%- if let Some(rationale) = rule.rationale %}
  - Why — {{ rationale }}
  {%- endif %}
  {{- references("assumes", rule.assumes) }}
{%- endfor %}
{%- endif %}
{%- endfor %}
{%- if !contract.assumptions.is_empty() %}

## Assumptions
{%- for assumption in contract.assumptions %}
- `{{ assumption.key }}` ({{ assumption.status }}) — {{ assumption.statement }}
  - If broken — {{ assumption.if_broken }}
{%- endfor %}
{%- endif %}

## Verify after editing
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
{%- if !contract.tests.is_empty() %}
- co-located, not bound: {{ contract.tests|join(", ") }}
{%- endif %}
{%- if !contract.under_test.is_empty() %}

Under test: {{ contract.under_test|join(", ") }}
{%- endif %}
{%- if !contract.decisions.is_empty() %}

Decision: {% for decision in contract.decisions %}{% if !loop.first %}, {% endif %}`{{ decision.entity }}` (via `{{ decision.via }}`){% endfor %}
{%- endif %}
{%- if !contract.also_in_scope.is_empty() %}

## Also in scope
{%- for (label, ids) in also_in_scope %}
{%- if !ids.is_empty() %}
- {{ label }}: {% for id in ids.iter() %}{% if !loop.first %}, {% endif %}`{{ id }}`{% endfor %}
{%- endif %}
{%- endfor %}

Expand any id: `ael inspect <id>`
{%- endif %}
{%- if let Some(entity) = history %}

History: `ael history {{ entity }}`
{%- endif %}

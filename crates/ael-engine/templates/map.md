{% import "rules.md" as facts -%}
# System map: {{ map.system }}

{{ map.total_entities }} entities | lock: {{ map.lock_status.label() }}
{%- if map.corpus_status == CorpusStatus::Partial %}

> **Warning:** The spec compiled partially. This map shows the entities that compiled. Run `ael check` for details.
{%- endif %}

Component IDs omit `component.`. A forbid covers the subtrees of both components.

| Component | Parent | Owns | Forbids | Statement |
| --- | --- | --- | --- | --- |
{%- for component in map.components %}
| {{ crate::render::md_cell(component.id) }} | {{ crate::render::md_cell(component.parent.as_deref().unwrap_or("")) }} | {{ component.owns_markdown() }} | {{ component.forbids_markdown() }} | {{ crate::render::md_cell(component.statement) }} |
{%- endfor %}
{%- if !map.external_components.is_empty() %}

External components: {{ map.external_components.join(", ") }}
{%- endif %}
{%- for (heading, rules) in rule_sections %}
{%- if !rules.is_empty() %}

## {{ heading }}
{%- for rule in rules.iter() %}

- `{{ rule.entity }}`{% if !rule.category.is_empty() %} ({{ rule.category }}){% endif %}: {{ rule.statement }}
  {{- facts::references("scope", rule.scope) }}
  {{- facts::qualifications(rule) }}
{%- endfor %}
{%- endif %}
{%- endfor %}
{%- if map.local_invariants > 0 %}

+{{ map.local_invariants }} component-local invariants
{%- endif %}
{%- if !map.forbidden_effects.is_empty() %}

## Forbidden effects
{%- for entry in map.forbidden_effects %}

- `{{ entry.entity }}` forbids {{ entry.effects|join(", ") }}
{%- endfor %}
{%- endif %}

Before you edit a file, run `ael contract <file>`. To expand an id, run `ael inspect <id>`. Before you finish, run `ael check`.

# System map: {{ map.system }}

{{ map.total_entities }} entities | lock: {{ map.lock_status.label() }}
{%- if map.corpus_status == CorpusStatus::Partial %}

> **Warning:** The spec compiled partially. This map shows the entities that compiled. Run `ael check` for details.
{%- endif %}

{%- for (c,indent) in components %}
{{ indent }}{{ c.id }}{% if !c.owns.is_empty() %} [{{ c.owns_markdown() }}]{% endif %}{% if !c.forbids.is_empty() %} !{{ c.forbids_markdown() }}{% endif %} — {{ crate::render::md_cell(c.statement) }}
{%- endfor %}
{%- if !map.external_components.is_empty() %}

External components: {{ map.external_components.join(", ") }}
{%- endif %}
{%- for (heading, rules) in rule_sections %}
{%- if !rules.is_empty() %}

## {{ heading }}
{%- for rule in rules.iter() %}
- `{{ rule.entity }}`{% if !rule.category.is_empty() %} ({{ rule.category }}){% endif %}: {{ rule.statement }}{% if !rule.scope.is_empty() %} scope {{ rule.scope|join(",") }}{% endif %}{% for gate in rule.when %} when {{ gate.config }}={{ gate.any_of.join("|") }}{% endfor %}{% if let Some(text)=rule.description %} {{ text }}{% endif %}{% for bound in rule.bounds %} {{ crate::render::format_bound_inline(bound,false) }}{% endfor %}{% if !rule.assumes.is_empty() %} assumes {{ rule.assumes|join(",") }}{% endif %}
{%- endfor %}
{%- endif %}
{%- endfor %}
{%- if map.local_invariants > 0 %}

+{{ map.local_invariants }} component-local invariants
{%- endif %}
{%- if !map.forbidden_effects.is_empty() %}

## Forbidden effects
{%- for entry in map.forbidden_effects %}
- `{{ entry.entity }}` !{{ entry.effects|join(",") }}
{%- endfor %}
{%- endif %}

Before you edit a file, run `ael contract <file>`. To expand an id, run `ael inspect <id>`. Before you finish, run `ael check`.

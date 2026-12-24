{% import "rules.md" as facts -%}
{%- if !section.operations.is_empty() %}

**Operations**
{%- for (id, operation) in section.operations.iter() %}
- `{{ id }}`{{ self.cue(id) }} — {% if full %}{{ operation.title }} — {% endif %}{{ operation.statement }}
    {%- for gate in operation.when %}
  - when {{ gate.config }}={{ gate.any_of.join("|") }}
    {%- endfor %}
    {%- if !operation.direct_effects.is_empty() %}
  - effects {{ operation.direct_effects|join(", ") }}
    {%- endif %}
    {{- facts::references("satisfies", operation.satisfies) }}
    {{- facts::references("preserves", operation.preserves) }}
    {%- if let Some(description) = operation.description %}
  - {{ description }}
    {%- endif %}
    {%- if full && let Some(rationale) = operation.rationale %}
  - Why — {{ rationale }}
    {%- endif %}
    {%- for pre in operation.pre %}
  - pre {{ pre }}
    {%- endfor %}
    {%- for post in operation.post %}
  - post {{ post }}
    {%- endfor %}
    {%- for (name, description) in operation.errors %}
  - err `{{ name }}`: {{ description }}
    {%- endfor %}
    {%- for (name, value) in operation.extra %}
  - `{{ name }}` = `{{ value }}`
    {%- endfor %}
{%- endfor %}
{%- endif %}
{%- if !section.rules.is_empty() %}

**Obligations**
{%- endif %}
{%- for (rule, via) in section.rules.values() %}
- `{{ rule.entity }}` ({{ rule.category }}{% if full %}, via {{ crate::render::code_list(via.iter()) }}{% endif %}){{ self.cue(rule.entity) }} — {% if full %}{{ rule.title }} — {% endif %}{{ rule.statement }}
  {{- facts::qualifications(rule) }}
  {%- if full && let Some(rationale) = rule.rationale %}
  - Why — {{ rationale }}
  {%- endif %}
{%- endfor %}
{%- if !section.tests.is_empty() %}

**Bound tests**
{%- for (claims, targets) in section.tests.iter() %}
- {{ targets.join(", ") }} — {{ claims }}
{%- endfor %}
{%- endif %}
{%- for entry in section.gaps.values() %}
- `{{ entry.gap.entity }}` {% if show_gap_reason || entry.direct %}[gap: {{ entry.gap.reason }}]{% else %}[gap]{% endif %}{% if entry.gap.partial %} (partial){% endif %}
{%- endfor %}
{%- if !section.decisions.is_empty() %}

**Decisions**
{%- for (decision, via) in section.decisions.values() %}
- `{{ decision.entity }}`{% if let Some(title) = decision.title %} — {{ title }}{% endif %}{% if let Some(statement) = decision.statement %} — {{ statement }}{% endif %}{% if full %} (via {{ crate::render::code_list(via.iter()) }}){% endif %}
{%- endfor %}
{%- endif %}

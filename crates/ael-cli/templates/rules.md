{% macro references(label, ids) -%}
{%- if !ids.is_empty() %}
  - {{ label }} {{ crate::render::code_list(ids.iter()) }}
{%- endif -%}
{%- endmacro -%}
{% macro holds_in(regimes) -%}
{%- if regimes.len() > 1 %}
  - Holds only when any of these is true:
{%- for regime in regimes.iter() %}
    - {{ crate::render::format_regime(regime) }}
{%- endfor %}
{%- else %}
{%- for regime in regimes.iter() %}
  - Holds only when {{ crate::render::format_regime(regime) }}
{%- endfor %}
{%- endif %}
{%- endmacro -%}
{% macro qualifications(rule) -%}
  {{- holds_in(rule.holds_in) }}
  {%- if let Some(description) = rule.description %}
  - {{ description }}
  {%- endif %}
  {%- for bound in rule.bounds.iter() %}
  - {{ crate::render::format_bound_inline(bound, false) }}
  {%- endfor %}
  {{- references("assumes", rule.assumes) }}
{%- endmacro -%}

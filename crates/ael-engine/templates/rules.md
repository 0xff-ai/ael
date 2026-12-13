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
{% macro qualifications(rule) -%}
  {{- gates(rule.when) }}
  {%- if let Some(description) = rule.description %}
  - {{ description }}
  {%- endif %}
  {%- for bound in rule.bounds.iter() %}
  - {{ crate::render::format_bound_inline(bound, false) }}
  {%- endfor %}
  {{- references("assumes", rule.assumes) }}
{%- endmacro -%}

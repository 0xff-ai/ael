{% macro references(label, ids) -%}
{%- if !ids.is_empty() %}
  - {{ label }} {{ crate::render::code_list(ids.iter()) }}
{%- endif -%}
{%- endmacro -%}
{% macro qualifications(rule) -%}
{%- for gate in rule.when.iter() %}
  - {% if loop.first %}Only when{% else %}and{% endif %} `{{ gate.config }}` is {% for value in gate.any_of %}{% if !loop.first %} or {% endif %}`{{ value }}`{% endfor %}
{%- endfor %}
  {%- if let Some(description) = rule.description %}
  - {{ description }}
  {%- endif %}
  {%- for bound in rule.bounds.iter() %}
  - {{ crate::render::format_bound_inline(bound, false) }}
  {%- endfor %}
  {{- references("assumes", rule.assumes) }}
{%- endmacro -%}

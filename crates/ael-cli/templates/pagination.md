{% macro continuation(page, spaced = false) -%}
{%- if let Some(cmd) = page.next_command %}
{% if spaced %}{{ "\n" }}{% endif -%}
_Showing {{ page.offset + 1 }}–{{ page.offset + page.items.len() }} of {{ page.total }}. Continue: `{{ cmd }}`_
{%- endif %}
{%- endmacro -%}

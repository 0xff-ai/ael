{% import "pagination.md" as pages -%}
# AEL challenge
{% if let Some(fidelity) = report.fidelity %}{% if let Some(banner) = fidelity.warning_banner() %}
{{ banner }}
{% endif %}{% endif %}
{%- if let Some(page) = report.symbols %}

## Symbols ({{ page.total }})
{% for row in page.items %}
- `{{ row.qualified }}` at `{{ row.file }}:{{ row.line }}` ({{ row.component }}) alongside {% for entity in row.related_to %}`{{ entity }}`{% if !loop.last %}, {% endif %}{% endfor %}
{%- endfor %}
{{- pages::continuation(page) }}
{%- endif %}
{%- if let Some(page) = report.boundaries %}

## Boundaries ({{ page.total }})
{% for row in page.items %}
- {% match row %}
{% when BoundaryFinding::Undeclared {from,to,importing_files,samples,precision} %}`{{ from }}` → `{{ to }}` observed but undeclared ({{ importing_files }} importing files, {{ precision }}) — {{ samples.join(", ") }}
{% when BoundaryFinding::Unobserved {from,to,transitive,purpose} %}`{{ from }}` → `{{ to }}` declared without observed direct imports{% if *transitive > 0 %} ({{ transitive }} transitive){% endif %}{% if let Some(text) = purpose %} — {{ text }}{% endif %}
{% when BoundaryFinding::MultiOwned {file,components} %}`{{ file }}` owned by {{ components.join(", ") }}
{% when BoundaryFinding::Unowned {file} %}`{{ file }}` has no owner
{% endmatch -%}
{% endfor %}
{{- pages::continuation(page) }}
{%- endif %}
{%- if let Some(page) = report.evidence %}

## Evidence ({{ page.total }})
{% for row in page.items %}
- `{{ row.entity }}` — {{ row.reason }}
{%- for anchor in row.code_anchors %}
  - Code `{{ anchor.anchor }}`{% if !anchor.resolved %} (unresolved){% endif %}
{%- endfor %}
{%- for verifier in row.verifiers %}
  - Verifier `{{ verifier.anchor }}` ({{ verifier.verifier_kind }}{% if !verifier.resolved %}, unresolved{% endif %})
{%- endfor %}
{%- endfor %}
{{- pages::continuation(page) }}
{%- endif %}

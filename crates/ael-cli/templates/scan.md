{% import "pagination.md" as pages -%}
# AEL scan ({{ report.file_count }} files, {{ report.total_lines }} LOC, grouped by `{{ report.group_by }}`{% if let Some(p) = report.path_prefix %}, path `{{ p }}`{% endif %})

**Languages:** {% if report.languages.is_empty() %}none{% else %}{{ report.languages.join(", ") }}{% endif %} | **Public:** {{ report.public_type_count }} types, {{ report.public_fn_count }} fns | **Git:** {{ super::git_status(report.git) }}
{% if let Some(summary) = report.ignore_summary %}
**Ignores:** {{ summary }}
{% endif %}

{%- if self.show_manifests() %}
## Build units & ownership
{%- let omitted = self.omitted_units() %}
{%- if omitted > 0 %} ({{ omitted }} unit{% if omitted != 1 %}s{% endif %} omitted outside path){% endif %}
{% if !report.build_units.items.is_empty() %}
| Unit | Kind | Root | Exports |
| --- | --- | --- | --- |
{%- for u in report.build_units.items %}
| `{{ u.name }}` | {{ u.kind }} | `{{ u.root }}` | {% if u.exports.is_empty() %}—{% else %}{{ u.exports.join(", ") }}{% endif %} |
{%- endfor %}
{{- pages::continuation(report.build_units, spaced = true) }}
{% endif %}
{%- if let Some(co_file) = report.manifests.codeowners_file %}
**CODEOWNERS** (`{{ co_file }}`, {{ report.manifests.codeowners.len() }} rules):{{ self::codeowners(report.manifests.codeowners) }}
{% endif %}
{%- endif %}

{%- if self.show("groups") %}
## Groups ({{ report.groups.total }}, file-level{% if report.has_c_files %}, direct-include on C{% endif %})
{% if report.groups.items.is_empty() %}
None.
{% else %}
| Group | Files | LOC | Pub types/fns | Fan-in | Fan-out | Instability | Cycle | Commits |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- | ---: |
{%- for row in report.groups.items %}
| `{{ row.group }}` | {{ row.files }} | {{ row.loc }} | {{ row.public_types }}/{{ row.public_fns }} | {{ row.fan_in }} | {{ row.fan_out }} | {{ row.instability }} | {{ super::cycle_marker(*row.in_cycle) }} | {{ row.commits }} |
{%- endfor %}
{{- pages::continuation(report.groups, spaced = true) }}
{% endif %}
{%- endif %}
{%- if report.selected_section.is_none() && !report.cycles.is_empty() %}
## Import cycles ({{ report.cycles.len() }})
{% for cycle in report.cycles %}
- {{ cycle.groups.join(" ↔ ") }} ({{ cycle.crossing_edges }} crossing edges)
{%- endfor %}
{% endif %}

{%- if self.show("one-way") && !report.one_way_edges.items.is_empty() %}
## Neutral one-way edges ({{ report.one_way_edges.total }})

| From | To | Files | Samples |
| --- | --- | ---: | --- |
{%- for row in report.one_way_edges.items %}
| `{{ row.from }}` | `{{ row.to }}` | {{ row.importing_files }} | {{ row.samples.join(", ") }} |
{%- endfor %}
{{- pages::continuation(report.one_way_edges, spaced = true) }}
{% endif %}

{%- if self.show("external") && !report.external_imports.items.is_empty() %}
## External imports ({{ report.external_imports.total }} group{% if report.external_imports.total != 1 %}s{% endif %})

| Group | External targets |
| --- | --- |
{%- for row in report.external_imports.items %}
| `{{ row.group }}` | {{ row.imports.join(", ") }}{% if row.total_imports > row.imports.len() %} (+{{ row.total_imports - row.imports.len() }} more){% endif %} |
{%- endfor %}
{{- pages::continuation(report.external_imports, spaced = true) }}
{% endif %}

{%- if self.show("hotspots") && !report.hotspots.items.is_empty() %}
## Git hotspots ({{ report.hotspots.total }})

| File | LOC | Commits | Score |
| --- | ---: | ---: | ---: |
{%- for row in report.hotspots.items %}
| `{{ row.file }}` | {{ row.loc }} | {{ row.commits }} | {{ row.score }} |
{%- endfor %}
{{- pages::continuation(report.hotspots, spaced = true) }}
{% endif %}

{%- if self.show("cochange") && !report.cochanges.items.is_empty() %}
## Git co-change ({{ report.cochanges.total }}, hidden coupling first)

| File A | File B | Shared | Jaccard | Direct import |
| --- | --- | ---: | ---: | --- |
{%- for row in report.cochanges.items %}
| `{{ row.file_a }}` | `{{ row.file_b }}` | {{ row.shared_commits }} | {{ row.jaccard }} | {{ row.has_import }} |
{%- endfor %}
{{- pages::continuation(report.cochanges, spaced = true) }}
{% endif %}

{%- if self.show("symbols") && let Some(syms) = report.symbols %}
## Public declarations ({{ syms.total }})
{% if syms.items.is_empty() %}
None.
{% else %}
| File | Symbol | Kind | Line | Importers | Precision |
| --- | --- | --- | ---: | ---: | --- |
{%- for row in syms.items %}
| `{{ row.file }}` | `{{ row.symbol }}`{% if row.internal %} *(internal)*{% endif %} | {{ row.kind }} | {{ row.line }} | {{ row.importer_count }} | {{ row.precision }} |
{%- endfor %}
{{- pages::continuation(syms, spaced = true) }}
{% endif %}
{%- endif %}

{%- if self.show("tests") && let Some(ts) = report.tests %}
## Detected tests ({{ ts.total }})
{% if ts.items.is_empty() %}
None.
{% else %}
| Test file | Tests | Samples | Imports production |
| --- | ---: | --- | --- |
{%- for row in ts.items %}
| `{{ row.test_file }}` | {{ row.test_symbols }} | {{ row.sample_symbols.join(", ") }} | {% if row.imports_prod.is_empty() %}—{% else %}{{ row.imports_prod.join(", ") }}{% endif %} |
{%- endfor %}
{{- pages::continuation(ts, spaced = true) }}
{% endif %}
{%- endif %}

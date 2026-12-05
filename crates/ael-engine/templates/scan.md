# AEL repository scan ({{ cluster_count }} clusters, {{ file_count }} files, {{ total_lines }} LOC)
{%- if let Some(msg) = empty_message %}

{{ msg }}
{%- else %}

**Languages:** {{ languages }} | **Public declarations:** {{ total_types }} types, {{ total_fns }} fns/methods | **Detected tests:** {{ total_tests }}
{%- if let Some(ig) = ignore_summary %}
**Ignores:** {{ ig }}
{%- endif %}

## Clusters

| Cluster | Files / LOC | Public | Owner | Imports | Tests |
| --- | ---: | ---: | --- | --- | ---: |
{%- for row in clusters %}
| `{{ row.directory }}` | {{ row.file_count }} / {{ row.total_lines }} | {{ row.public_summary }} | {{ row.owner }} | {{ row.imports }} | {{ row.test_count }} |
{%- endfor %}
{%- if omitted_clusters > 0 %}

_{{ omitted_clusters }} more clusters in `scan --symbols` or `scan --json`._
{%- endif %}
{%- if !subsystem_edges.is_empty() %}

## Subsystem import direction (candidate `forbids` boundaries)

| Subsystem | Imports | Imported by |
| --- | --- | --- |
{%- for row in subsystem_edges %}
| `{{ row.subsystem }}` | {{ row.imports }} | {{ row.imported_by }} |
{%- endfor %}
{%- endif %}
{%- if !hubs.is_empty() %}

## Import hubs

| File | Distinct importers |
| --- | ---: |
{%- for hub in hubs %}
| `{{ hub.file }}` | {{ hub.importer_count }} |
{%- endfor %}
{%- endif %}
{%- if !candidate_forbids.is_empty() %}

## Candidate forbids (reverse of one-way edges)
{% for edge in candidate_forbids %}
- `{{ edge.from }}` forbids `{{ edge.to }}`
{%- endfor %}
{%- endif %}
{%- if !entrypoints.is_empty() %}

## Public entrypoints and test anchors
{% for entry in entrypoints %}
- `{{ entry.symbol }}` (`{{ entry.file }}`){% if entry.importer_count > 0 %}, {{ entry.importer_count }} importers{% endif %}{% if let Some(test) = entry.test %} ← `{{ test.file }}`{% if include_symbols %} — `{{ test.symbol }}`{% endif %}{% endif %}
{%- endfor %}
{%- endif %}
{%- if include_symbols %}

## Symbols{% if let Some(prefix) = path_prefix %} (`{{ prefix }}`){% endif %}
{% if modules.is_empty() %}
_No indexed modules matched._
{%- else %}
{% for m in modules %}
### `{{ m.module }}` (`{{ m.file }}`, {{ m.lines }} lines)

- `owns`: `[impl.glob("{{ m.owns_glob }}")]`
{%- if let Some(types) = m.public_types %}
- public types (`impl.Bind.code`): {{ types }}
{%- endif %}
{%- if let Some(fns) = m.public_functions %}
- public fns/methods (`impl.Bind.code`): {{ fns }}
{%- endif %}
{%- if let Some(internals) = m.internal_symbols %}
- internal (`--internal`, `impl.Bind.code`): {{ internals }}
{%- endif %}
{%- if let Some(imps) = m.imports %}
- imports: {{ imps }}
{%- endif %}
{% endfor %}
{%- endif %}
{%- if !filtered_tests.is_empty() %}

## Detected tests (`impl.Bind.verified_by` candidates)
{% for t in filtered_tests %}
- `impl.symbol("{{ t }}")`
{%- endfor %}
{%- endif %}
{%- else %}

_Pass `--symbols` (optionally `--path <prefix>`) to list public symbols and test targets._
{%- endif %}
{%- if unresolved_symbol_count > 0 %}

_Omitted {{ unresolved_symbol_count }} declarations without a unique scoped anchor._
{%- endif %}
{%- endif %}

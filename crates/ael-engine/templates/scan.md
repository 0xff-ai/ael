# AEL scan ({{ report.file_count }} files, {{ report.total_lines }} LOC, grouped by `{{ report.group_by }}`{% if let Some(p) = report.path_prefix %}, path `{{ p }}`{% endif %})

**Languages:** {% if report.languages.is_empty() %}none{% else %}{{ report.languages.join(", ") }}{% endif %} | **Public:** {{ report.public_type_count }} types, {{ report.public_fn_count }} fns | **Git:** {% if report.git.disabled %}disabled{% else if report.git.git_available %}{% if report.git.shallow %}shallow ({{ report.git.commits_scanned }} commits){% else %}{{ report.git.commits_scanned }} commits{% endif %}{% else %}unavailable{% endif %}
{% if let Some(summary) = report.ignore_summary %}
**Ignores:** {{ summary }}
{% endif %}{% if show_manifests %}
## Build units & ownership
{% if !report.build_units.items.is_empty() %}
| Unit | Kind | Root | Exports |
| --- | --- | --- | --- |{% for u in report.build_units.items %}
| `{{ u.name }}` | {{ u.kind }} | `{{ u.root }}` | {% if u.exports.is_empty() %}—{% else %}{{ u.exports.join(", ") }}{% endif %} |{% endfor %}
{% if let Some(cmd) = report.build_units.next_command %}
_Showing {{ report.build_units.offset + 1 }}–{{ report.build_units.offset + report.build_units.items.len() }} of {{ report.build_units.total }}. Continue: `{{ cmd }}`_
{% endif %}{% endif %}{% if let Some(co_file) = report.manifests.codeowners_file %}
**CODEOWNERS** (`{{ co_file }}`, {{ report.manifests.codeowners.len() }} rules):{% for rule in report.manifests.codeowners.iter().take(6) %} `{{ rule.pattern }}` ({{ rule.owners.join(" ") }}){% if !loop.last %};{% endif %}{% endfor %}
{% endif %}{% endif %}{% if show_groups %}
## Groups ({{ report.groups.total }}, file-level{% if report.has_c_files %}, direct-include on C{% endif %})
{% if report.groups.items.is_empty() %}
None.
{% else %}
| Group | Files | LOC | Pub T/F | Ca | Ce | I | Cycle | Commits |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- | ---: |{% for row in report.groups.items %}
| `{{ row.group }}` | {{ row.files }} | {{ row.loc }} | {{ row.public_types }}/{{ row.public_fns }} | {{ row.fan_in }} | {{ row.fan_out }} | {{ row.instability }} | {% if row.in_cycle %}yes{% else %}—{% endif %} | {{ row.commits }} |{% endfor %}
{% if let Some(cmd) = report.groups.next_command %}
_Showing {{ report.groups.offset + 1 }}–{{ report.groups.offset + report.groups.items.len() }} of {{ report.groups.total }}. Continue: `{{ cmd }}`_
{% endif %}{% endif %}{% endif %}{% if show_cycles %}
## Import cycles ({{ report.cycles.len() }})
{% for cycle in report.cycles %}
- {{ cycle.groups.join(" ↔ ") }} ({{ cycle.crossing_edges }} crossing edges){% endfor %}
{% endif %}{% if show_one_way && !report.one_way_edges.items.is_empty() %}
## Neutral one-way edges ({{ report.one_way_edges.total }})

| From | To | Files | Samples |
| --- | --- | ---: | --- |{% for row in report.one_way_edges.items %}
| `{{ row.from }}` | `{{ row.to }}` | {{ row.importing_files }} | {{ row.samples.join(", ") }} |{% endfor %}
{% if let Some(cmd) = report.one_way_edges.next_command %}
_Showing {{ report.one_way_edges.offset + 1 }}–{{ report.one_way_edges.offset + report.one_way_edges.items.len() }} of {{ report.one_way_edges.total }}. Continue: `{{ cmd }}`_
{% endif %}{% endif %}{% if show_external && !report.external_imports.items.is_empty() %}
## Raw external imports ({{ report.external_imports.total }} groups)

| Group | External targets |
| --- | --- |{% for row in report.external_imports.items %}
| `{{ row.group }}` | {{ row.imports.join(", ") }}{% if row.total_imports > row.imports.len() %} (+{{ row.total_imports - row.imports.len() }} more){% endif %} |{% endfor %}
{% if let Some(cmd) = report.external_imports.next_command %}
_Showing {{ report.external_imports.offset + 1 }}–{{ report.external_imports.offset + report.external_imports.items.len() }} of {{ report.external_imports.total }}. Continue: `{{ cmd }}`_
{% endif %}{% endif %}{% if show_hotspots && !report.hotspots.items.is_empty() %}
## Git hotspots ({{ report.hotspots.total }})

| File | LOC | Commits | Score |
| --- | ---: | ---: | ---: |{% for row in report.hotspots.items %}
| `{{ row.file }}` | {{ row.loc }} | {{ row.commits }} | {{ row.score }} |{% endfor %}
{% if let Some(cmd) = report.hotspots.next_command %}
_Showing {{ report.hotspots.offset + 1 }}–{{ report.hotspots.offset + report.hotspots.items.len() }} of {{ report.hotspots.total }}. Continue: `{{ cmd }}`_
{% endif %}{% endif %}{% if show_cochange && !report.cochanges.items.is_empty() %}
## Git co-change ({{ report.cochanges.total }}, hidden coupling first)

| File A | File B | Shared | Jaccard | Direct import |
| --- | --- | ---: | ---: | --- |{% for row in report.cochanges.items %}
| `{{ row.file_a }}` | `{{ row.file_b }}` | {{ row.shared_commits }} | {{ row.jaccard }} | {{ row.has_import }} |{% endfor %}
{% if let Some(cmd) = report.cochanges.next_command %}
_Showing {{ report.cochanges.offset + 1 }}–{{ report.cochanges.offset + report.cochanges.items.len() }} of {{ report.cochanges.total }}. Continue: `{{ cmd }}`_
{% endif %}{% endif %}{% if show_symbols %}{% if let Some(syms) = report.symbols %}
## Public declarations ({{ syms.total }})
{% if syms.items.is_empty() %}
None.
{% else %}
| File | Symbol | Kind | Line | Importers | Precision |
| --- | --- | --- | ---: | ---: | --- |{% for row in syms.items %}
| `{{ row.file }}` | `{{ row.symbol }}`{% if row.internal %} *(internal)*{% endif %} | {{ row.kind }} | {{ row.line }} | {{ row.importer_count }} | {{ row.precision }} |{% endfor %}
{% if let Some(cmd) = syms.next_command %}
_Showing {{ syms.offset + 1 }}–{{ syms.offset + syms.items.len() }} of {{ syms.total }}. Continue: `{{ cmd }}`_
{% endif %}{% endif %}{% endif %}{% endif %}{% if show_tests %}{% if let Some(ts) = report.tests %}
## Detected tests ({{ ts.total }})
{% if ts.items.is_empty() %}
None.
{% else %}
| Test file | Tests | Samples | Imports production |
| --- | ---: | --- | --- |{% for row in ts.items %}
| `{{ row.test_file }}` | {{ row.test_symbols }} | {{ row.sample_symbols.join(", ") }} | {% if row.imports_prod.is_empty() %}—{% else %}{{ row.imports_prod.join(", ") }}{% endif %} |{% endfor %}
{% if let Some(cmd) = ts.next_command %}
_Showing {{ ts.offset + 1 }}–{{ ts.offset + ts.items.len() }} of {{ ts.total }}. Continue: `{{ cmd }}`_
{% endif %}{% endif %}{% endif %}{% endif %}

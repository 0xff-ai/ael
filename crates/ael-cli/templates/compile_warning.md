{% if !compile_errors.is_empty() -%}
> **Warning:** `.ael/` has {{ compile_errors.len()|plural("compile error", "compile errors") }}; output reflects healthy directories only. Run `ael check` for details.

{% endif -%}

{% if !compile_errors.is_empty() -%}
> **Warning:** `.ael/` has {{ compile_errors.len() }} compile error{% if compile_errors.len() != 1 %}s{% endif %}; output reflects healthy directories only. Run `ael check` for details.

{% endif -%}

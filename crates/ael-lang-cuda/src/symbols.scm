; Match declarations only. The adapter checks for a direct CUDA modifier
; and walks the declarator so that device variables and calls stay out.
[
  (function_definition)
  (declaration)
  (field_declaration)
] @item

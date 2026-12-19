; C symbol and include extraction query.

(function_definition
  declarator: (_) @declarator) @function_def

(declaration) @declaration

(struct_specifier
  name: (type_identifier) @name
  body: (field_declaration_list)) @struct

(union_specifier
  name: (type_identifier) @name
  body: (field_declaration_list)) @union

(enum_specifier
  name: (type_identifier) @name
  body: (enumerator_list)) @enum

(type_definition) @typedef

(preproc_def
  name: (identifier) @name
  value: (preproc_arg)) @macro_const

(preproc_include
  path: (_) @path) @include

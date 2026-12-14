; Luau symbol and require extraction query.

(function_declaration
  name: (_) @name) @function

(type_definition
  name: (_) @name) @type_alias

(variable_declaration) @local_value

(function_call
  name: (identifier) @callee
  arguments: (arguments
    (string) @require_path)) @require_call

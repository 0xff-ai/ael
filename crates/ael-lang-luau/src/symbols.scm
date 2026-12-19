(function_declaration) @function
(type_definition) @type_alias
(chunk (variable_declaration
  [
    (variable_list name: (identifier) @name)
    (assignment_statement (variable_list name: (identifier) @name))
  ]) @local)

((function_call
  name: (identifier) @callee
  arguments: (arguments . (string) @path)) @require
  (#eq? @callee "require"))

; Python symbol and import extraction query.

(function_definition
  name: (identifier) @name) @function

(class_definition
  name: (identifier) @name) @class

(type_alias_statement) @type_alias

(expression_statement
  (assignment
    left: (identifier) @name)) @assignment

(import_statement) @import

(import_from_statement) @import_from

(call
  function: (identifier)) @call

(call
  function: (attribute
    object: (identifier)
    attribute: (identifier) @attr)
  (#eq? @attr "import_module")) @call

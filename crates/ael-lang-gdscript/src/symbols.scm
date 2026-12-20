(extends_statement [(string) @path (type) @class_ref]) @extends
((call
  (identifier) @callee
  arguments: (arguments . (string) @path)) @load
  (#any-of? @callee "preload" "load"))

(class_name_statement) @class_name
(class_definition) @class
(function_definition) @function
(const_statement) @const
(signal_statement) @signal
(enum_definition name: (name)) @enum
[
  (variable_statement static: (static_keyword))
  (export_variable_statement static: (static_keyword))
  (onready_variable_statement static: (static_keyword))
] @static

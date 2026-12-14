; GDScript symbol and resource extraction query.

(extends_statement
  (string) @extends_path) @extends

(class_name_statement
  name: (name) @name) @class_name

(class_definition
  name: (name) @name) @class

(function_definition
  name: (name) @name) @function

(const_statement
  name: (name) @name) @const

(signal_statement
  name: (name) @name) @signal

(enum_definition
  name: (name)? @name) @enum

(variable_statement
  static: (static_keyword)
  name: (name) @name) @static_var

(export_variable_statement
  static: (static_keyword)
  name: (name) @name) @static_var

(onready_variable_statement
  static: (static_keyword)
  name: (name) @name) @static_var

(call
  (identifier) @callee
  arguments: (arguments
    (string) @resource_path)) @resource_call

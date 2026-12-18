; TypeScript / TSX symbol and import extraction query.

(function_declaration
  name: (identifier) @name) @function

(generator_function_declaration
  name: (identifier) @name) @function

(lexical_declaration) @var_decl

(variable_declaration) @var_decl

(class_declaration
  name: (type_identifier) @name) @class

(abstract_class_declaration
  name: (type_identifier) @name) @class

(method_definition
  name: (_) @name) @method

(abstract_method_signature
  name: (_) @name) @method

(public_field_definition
  name: (_) @name) @field

(call_expression
  function: (_) @call_fn
  arguments: (arguments . (string) @test_name)) @test_call

(interface_declaration
  name: (type_identifier) @name) @interface

(type_alias_declaration
  name: (type_identifier) @name) @type_alias

(enum_declaration
  name: (identifier) @name) @enum

(import_statement
  source: (string) @source) @import

(export_statement
  source: (string) @source) @import

(call_expression
  function: (import)
  arguments: (arguments [(string) (template_string)] @first_arg)) @module_call

((call_expression
  function: (identifier) @_require
  arguments: (arguments [(string) (template_string)] @first_arg)) @module_call
  (#eq? @_require "require"))

(import_require_clause source: (string) @source) @import

; Solidity symbol and import extraction query.

(import_directive
  source: (string) @source) @import

(contract_declaration
  name: (identifier) @name) @contract

(interface_declaration
  name: (identifier) @name) @interface

(library_declaration
  name: (identifier) @name) @library

(struct_declaration
  name: (identifier) @name) @struct

(enum_declaration
  name: (identifier) @name) @enum

(user_defined_type_definition
  name: (identifier) @name) @type_alias

(function_definition
  name: (identifier) @name) @function

(constructor_definition) @constructor

(fallback_receive_definition) @fallback_receive

(modifier_definition
  name: (identifier) @name) @modifier

(event_definition
  name: (identifier) @name) @event

(error_declaration
  name: (identifier) @name) @error

(constant_variable_declaration
  name: (identifier) @name) @constant_var

(state_variable_declaration
  name: (identifier) @name) @state_var

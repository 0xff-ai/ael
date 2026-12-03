; Rust symbol and import extraction query.

(mod_item
  name: (identifier) @name
  body: (declaration_list)) @module

(struct_item
  name: (type_identifier) @name) @struct

(enum_item
  name: (type_identifier) @name) @enum

(trait_item
  name: (type_identifier) @name) @trait

(type_item
  name: (type_identifier) @name) @type_alias

(const_item
  name: (identifier) @name) @const

(static_item
  name: (identifier) @name) @static

(function_item
  name: (identifier) @name) @function

(function_signature_item
  name: (identifier) @name) @function_sig

(use_declaration
  argument: (_) @import_arg) @import

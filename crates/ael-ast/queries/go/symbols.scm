; Go symbol and import extraction query.

(function_declaration
  name: (identifier) @name) @function

(method_declaration
  name: (field_identifier) @name) @method

(type_spec
  name: (type_identifier) @name) @type_spec

(type_alias
  name: (type_identifier) @name) @type_alias

(const_spec) @const_spec

(var_spec) @var_spec

(import_spec
  path: (_) @path) @import

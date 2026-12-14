; C# symbol and using extraction query.

(using_directive) @using

(namespace_declaration
  name: (_) @name) @namespace

(file_scoped_namespace_declaration
  name: (_) @name) @file_namespace

(class_declaration
  name: (identifier) @name) @class

(struct_declaration
  name: (identifier) @name) @struct

(interface_declaration
  name: (identifier) @name) @interface

(enum_declaration
  name: (identifier) @name) @enum

(record_declaration
  name: (identifier) @name) @record

(delegate_declaration
  name: (identifier) @name) @delegate

(method_declaration
  name: (identifier) @name) @method

(field_declaration) @field

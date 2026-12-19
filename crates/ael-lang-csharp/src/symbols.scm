(using_directive) @using
[(namespace_declaration) (file_scoped_namespace_declaration)] @namespace
(class_declaration) @class
(struct_declaration) @struct
(interface_declaration) @interface
(enum_declaration) @enum
(record_declaration) @record
(delegate_declaration) @delegate
(method_declaration) @method
(field_declaration
  (variable_declaration
    (variable_declarator name: (identifier) @name))) @field

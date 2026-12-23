(block) @local.scope
(object_body) @local.scope
(function_decl) @local.scope
(class_decl) @local.scope

(function_decl name: (identifier) @local.definition)
(struct_decl name: (identifier) @local.definition)
(class_decl name: (identifier) @local.definition)
(interface_decl name: (identifier) @local.definition)
(union_decl name: (identifier) @local.definition)
(enum_decl name: (identifier) @local.definition)
(style_decl name: (identifier) @local.definition)
(binding_decl name: (identifier) @local.definition)
(param name: (identifier) @local.definition)

(identifier) @local.reference

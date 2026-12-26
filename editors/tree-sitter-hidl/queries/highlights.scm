(doc_comment) @comment.documentation
(line_comment) @comment
(block_comment) @comment

(annotation name: (identifier) @attribute)
(annotation "@" @punctuation.special)

(string) @string
(interpolated_string) @string.special
(locale_key) @constant.special

(color_literal) @number.special
(size_literal) @number.special
(unit_literal) @number.float
(number) @number
(boolean) @boolean

(struct_decl name: (identifier) @type.definition)
(class_decl name: (identifier) @type.definition)
(interface_decl name: (identifier) @type.definition)
(union_decl name: (identifier) @type.definition)
(enum_decl name: (identifier) @type.definition)
(style_decl name: (identifier) @type.definition)
(function_decl name: (identifier) @function)
(event_decl name: (identifier) @property)
(component_decl kind: (identifier) @type name: (identifier)? @variable)
(property_entry key: (identifier) @property)
(computed_member name: (identifier) @property)
(event_handler event: (identifier) @property)
(param name: (identifier) @variable.parameter)
(type_ref (qualified_name (identifier) @type))

[
  "namespace"
  "using"
  "import"
  "from"
  "struct"
  "class"
  "interface"
  "union"
  "enum"
  "extend"
  "event"
  "partial"
  "style"
  "expects"
  "layout"
  "func"
  "let"
  "var"
  "const"
  "table"
  "loose"
  "project"
  "open"
  "abstract"
  "static"
  "override"
  "public"
  "internal"
  "private"
  "if"
  "else"
  "for"
  "in"
  "while"
  "return"
  "throw"
  "match"
  "when"
  "await"
  "try"
  "catch"
  "new"
  "with"
  "as"
  "is"
  "on"
] @keyword

["null" "this" "it"] @variable.builtin

["<=>" "=>" ".." "?." "??" "==" "!=" "<=" ">=" "+=" "-=" "*=" "/=" "&&" "||"] @operator

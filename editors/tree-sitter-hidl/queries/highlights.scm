(doc_comment) @comment.documentation
(line_comment) @comment
(block_comment) @comment

(identifier) @variable
(call function: (identifier) @function)
(call function: (member name: (identifier) @function.method))
(member name: (identifier) @property)
(argument name: (identifier) @variable.parameter)
(parameter name: (identifier) @variable.parameter)
(entry key: (identifier) @property)
(setting key: (identifier) @property)
(value key: (identifier) @property)
(change key: (identifier) @property)
(field name: (identifier) @property)
(computed name: (identifier) @property)
(event name: (identifier) @property)

(function name: (identifier) @function)
(method name: (identifier) @function)
(hook name: (identifier) @function.special)
(case) @constant
(case name: (identifier) @constant)

(struct name: (identifier) @type)
(class name: (identifier) @type)
(interface name: (identifier) @type)
(union name: (identifier) @type)
(enumeration name: (identifier) @type)
(component name: (identifier) @type)
(behaviour name: (identifier) @type)
(style name: (identifier) @type)
(type_alias name: (identifier) @type)
(type_name (identifier) @type)
(object type: (path (identifier) @type))
(part type: (path (identifier) @type))
(element type: (identifier) @type)
(entity name: (identifier) @variable.special)
(element name: (identifier) @variable.special)

(annotation "@" @punctuation.special name: (identifier) @attribute)
(preview) @attribute
(design) @attribute

(string) @string
(text) @string
(interpolation ["$\"" "\""] @string)
(interpolation ["{" "}"] @punctuation.special)
(escape) @string.escape
[(number) (measure) (size) (version)] @number
(color) @constant.special
(boolean) @boolean
[(null) (this)] @variable.builtin

[
  "abstract" "as" "assert" "async" "await" "behaviour" "break" "catch" "class" "component" "const" "continue" "design" "else" "ensures"
  "entity" "enum" "event" "expects" "extend" "for" "from" "frozen" "func" "if" "import" "in" "interface" "internal" "invariant" "is"
  "layout" "let" "loose" "map" "match" "namespace" "new" "on" "once" "open" "override" "par" "prefab" "preview"
  "private" "project" "public" "remove" "requires" "return" "scene" "settings" "static" "struct" "style" "table" "test" "thread" "throw"
  "to" "try" "type" "union" "using" "var" "when" "while" "with" "within" "2d" "3d"
] @keyword

[
  "=>" ".." "?." "??" "==" "!=" "<=" ">=" "<" ">" "=" "+=" "-=" "*=" "/=" "%=" "&&" "||" "!" "+" "-" "*" "/" "%" "^" "..."
] @operator
["(" ")" "[" "]" "{" "}"] @punctuation.bracket
["," ";" "." ":"] @punctuation.delimiter

/// <reference types="tree-sitter-cli/dsl" />
// @ts-check

module.exports = grammar({
  name: "hidl",

  extras: ($) => [/\s/, $.doc_comment, $.line_comment, $.block_comment],

  word: ($) => $.identifier,

  conflicts: ($) => [
    [$.if_statement],
    [$.primary_expression, $.qualified_name],
    [$.property_entry, $.primary_expression],
    [$.qualified_name],
    [$.annotation],
    [$._item, $.statement],
    [$.component_decl, $.primary_expression],
  ],

  rules: {
    source_file: ($) => repeat($._item),

    doc_comment: ($) => token(seq("///", /.*/)),
    line_comment: ($) => token(seq("//", /.*/)),
    block_comment: ($) => token(seq("/*", /[^*]*\*+([^/*][^*]*\*+)*/, "/")),

    _item: ($) =>
      choice(
        $.document_header,
        $.layout_header,
        $.loose_header,
        $.namespace_decl,
        $.using_decl,
        $.import_decl,
        $.expects_block,
        $.annotated_item,
        $.struct_decl,
        $.class_decl,
        $.interface_decl,
        $.union_decl,
        $.enum_decl,
        $.extend_decl,
        $.style_decl,
        $.partial_decl,
        $.function_decl,
        $.binding_decl,
        $.component_decl,
        $.project_block,
        $.statement
      ),

    annotated_item: ($) => seq($.annotation, $._item),

    annotation: ($) =>
      seq(
        "@",
        field("name", $.identifier),
        optional(choice($.argument_list, $.object_body))
      ),

    // A scene or a prefab. Its entities follow as components.
    document_header: ($) =>
      choice(seq("scene", choice("2d", "3d")), seq("prefab", optional(choice("2d", "3d")))),
    layout_header: ($) => "layout",
    loose_header: ($) => seq("loose", ";"),

    namespace_decl: ($) => seq("namespace", $.qualified_name, ";"),
    using_decl: ($) =>
      seq(
        "using",
        $.qualified_name,
        optional(seq(".", "{", commaSep($.identifier), "}")),
        ";"
      ),
    import_decl: ($) =>
      seq("import", "{", commaSep($.identifier), "}", "from", $.string, ";"),

    expects_block: ($) => seq("expects", $.object_body),
    project_block: ($) => seq("project", $.object_body),

    visibility: ($) => choice("public", "internal", "private"),
    class_modifier: ($) => choice("open", "abstract", "override", "static"),

    struct_decl: ($) =>
      seq(
        optional($.visibility),
        "struct",
        field("name", $.identifier),
        optional($.type_params),
        "{",
        repeat(choice(seq($.struct_field, optional(",")), $.function_decl, $.computed_member)),
        optional("..."),
        "}"
      ),

    struct_field: ($) =>
      seq(
        repeat($.annotation),
        field("name", $.identifier),
        ":",
        $.type_ref,
        optional(seq("=", $.expression))
      ),

    class_decl: ($) =>
      seq(
        optional($.visibility),
        repeat($.class_modifier),
        "class",
        field("name", $.identifier),
        optional($.type_params),
        optional($.param_list),
        optional(seq(":", commaSep1($.type_ref))),
        "{",
        repeat(choice($.access_label, $.event_decl, $.function_decl, $.binding_decl, $.computed_member, $.annotation)),
        "}"
      ),

    access_label: ($) => seq(choice("public", "internal", "private"), ":"),

    event_decl: ($) => seq("event", field("name", $.identifier), $.param_list, ";"),

    interface_decl: ($) =>
      seq(
        optional($.visibility),
        "interface",
        field("name", $.identifier),
        optional($.type_params),
        "{",
        repeat($.function_decl),
        "}"
      ),

    union_decl: ($) =>
      seq(
        optional($.visibility),
        "union",
        field("name", $.identifier),
        optional($.type_params),
        "{",
        commaSep($.union_variant),
        "}"
      ),

    union_variant: ($) =>
      seq(field("name", $.identifier), optional($.param_list)),

    enum_decl: ($) =>
      seq(
        optional($.visibility),
        "enum",
        field("name", $.identifier),
        seq("{", commaSep($.identifier), "}")
      ),

    extend_decl: ($) =>
      seq(
        "extend",
        field("target", $.type_ref),
        "{",
        repeat(choice($.function_decl, $.computed_member)),
        "}"
      ),

    style_decl: ($) =>
      seq(optional($.visibility), "style", field("name", $.identifier), $.object_body),

    partial_decl: ($) =>
      seq("partial", field("kind", $.identifier), field("name", $.identifier), $.block),

    function_decl: ($) =>
      seq(
        optional($.visibility),
        repeat($.class_modifier),
        "func",
        field("name", $.identifier),
        optional($.type_params),
        $.param_list,
        optional(seq(":", $.type_ref)),
        choice($.block, seq("=>", $.expression, ";"), ";")
      ),

    binding_decl: ($) =>
      seq(
        optional($.visibility),
        optional("static"),
        choice("let", "var", "const"),
        field("name", $.identifier),
        optional(seq(":", $.type_ref)),
        optional(seq("=", $.expression)),
        ";"
      ),

    computed_member: ($) =>
      seq(
        repeat($.class_modifier),
        field("name", $.identifier),
        optional(seq(":", $.type_ref)),
        "=>",
        choice($.block, $.expression),
        optional(choice(",", ";"))
      ),

    component_decl: ($) =>
      seq(
        field("kind", $.identifier),
        optional(field("name", choice($.identifier, $.string))),
        optional(seq(":", field("base", choice($.qualified_name, $.string)))),
        $.object_body
      ),

    object_body: ($) =>
      seq(
        "{",
        repeat(
          choice(
            $.property_entry,
            $.computed_member,
            $.event_handler,
            $.two_way_binding,
            // A comma follows a child like any other entry (SD16).
            seq($.component_decl, optional(",")),
            seq("remove", field("name", choice($.identifier, $.string)), optional(",")),
            $.for_statement,
            $.if_statement,
            $.annotation
          )
        ),
        "}"
      ),

    property_entry: ($) =>
      seq(
        choice(
          seq(field("key", sep1(choice($.identifier, $.string), ".")), ":", $.expression),
          $.expression
        ),
        optional(",")
      ),

    event_handler: ($) =>
      seq("on", field("event", $.identifier), "=>", $.expression, optional(",")),

    two_way_binding: ($) =>
      seq(field("target", $.identifier), "<=>", $.expression, optional(",")),

    type_params: ($) => seq("<", commaSep1($.type_param), ">"),
    type_param: ($) =>
      seq($.identifier, optional(seq(":", $.type_ref))),

    type_ref: ($) =>
      seq(
        $.qualified_name,
        optional(seq("<", commaSep1($.type_ref), ">")),
        optional("?")
      ),

    param_list: ($) => seq("(", commaSep($.param), ")"),
    param: ($) =>
      seq(
        field("name", $.identifier),
        optional(seq(":", $.type_ref)),
        optional(seq("=", $.expression))
      ),

    argument_list: ($) => seq("(", commaSep($.argument), ")"),
    argument: ($) =>
      seq(optional(seq($.identifier, ":")), $.expression),

    block: ($) => seq("{", repeat($.statement), "}"),

    statement: ($) =>
      choice(
        $.binding_decl,
        $.return_statement,
        $.throw_statement,
        $.for_statement,
        $.while_statement,
        $.if_statement,
        seq($.expression, optional(";"))
      ),

    return_statement: ($) => seq("return", optional($.expression), ";"),
    throw_statement: ($) => seq("throw", $.expression, ";"),
    for_statement: ($) =>
      seq(
        "for",
        choice(
          seq("(", $.for_names, "in", $.expression, ")"),
          seq($.for_names, "in", $.expression)
        ),
        choice($.block, $.statement)
      ),
    for_names: ($) =>
      choice(
        $.identifier,
        seq($.identifier, ",", $.identifier),
        seq(optional(seq($.identifier, ",")), "(", commaSep($.identifier), ")")
      ),
    while_statement: ($) => seq("while", $.expression, $.block),
    if_statement: ($) =>
      seq(
        "if",
        $.expression,
        choice($.block, $.statement),
        optional(seq("else", choice($.block, $.statement)))
      ),

    expression: ($) =>
      choice(
        $.match_expression,
        $.try_expression,
        $.await_expression,
        $.table_expression,
        $.binary_expression,
        $.unary_expression,
        $.primary_expression
      ),

    match_expression: ($) =>
      prec.left(
        1,
        seq(
          "match",
          $.primary_expression,
          "{",
          commaSep($.match_arm),
          "}"
        )
      ),
    match_arm: ($) =>
      seq(
        $.expression,
        repeat(seq(",", $.expression)),
        optional(seq("when", $.expression)),
        "=>",
        $.expression
      ),

    try_expression: ($) =>
      prec.right(
        1,
        seq(
          "try",
          choice($.block, $.expression),
          choice("else", seq("catch", "(", $.identifier, ")")),
          choice($.block, $.expression)
        )
      ),

    await_expression: ($) => prec.right(2, seq("await", $.expression)),

    table_expression: ($) => seq("table", "{", repeat(/[^}]+/), "}"),

    binary_expression: ($) =>
      prec.left(
        3,
        seq(
          $.expression,
          choice(
            "=", "+=", "-=", "*=", "/=",
            "||", "&&", "==", "!=", "<", "<=", ">", ">=", "in",
            "..", "??", "+", "-", "*", "/", "%", "as", "is", "with"
          ),
          $.expression
        )
      ),

    unary_expression: ($) =>
      prec.right(4, seq(choice("!", "-"), $.expression)),

    call_expression: ($) =>
      prec.left(
        5,
        seq(
          $.primary_expression,
          optional("!"),
          $.argument_list
        )
      ),

    primary_expression: ($) =>
      choice(
        $.call_expression,
        $.member_expression,
        $.new_object,
        $.array_literal,
        $.tuple_expression,
        $.interpolated_string,
        $.string,
        $.locale_key,
        $.color_literal,
        $.size_literal,
        $.unit_literal,
        $.number,
        $.boolean,
        "null",
        "this",
        "it",
        $.identifier
      ),

    member_expression: ($) =>
      prec.left(
        6,
        seq($.primary_expression, choice(".", "?."), $.identifier)
      ),

    new_object: ($) => seq("new", $.object_body),
    array_literal: ($) => seq("[", commaSep($.expression), "]"),
    tuple_expression: ($) => seq("(", commaSep($.expression), ")"),

    interpolated_string: ($) =>
      seq(
        '$"',
        repeat(
          choice(
            token.immediate(/[^"\\{]+/),
            token.immediate(/\\.|\{\{|\}\}/),
            seq("{", $.expression, "}")
          )
        ),
        '"'
      ),

    string: ($) => token(seq('"', repeat(choice(/[^"\\]/, /\\./)), '"')),

    locale_key: ($) =>
      token(
        choice(
          seq("$.", optional(/[A-Za-z_][A-Za-z0-9_]*(\.[A-Za-z_][A-Za-z0-9_]*)*/)),
          seq("$", /[A-Za-z_][A-Za-z0-9_]*(\.[A-Za-z_][A-Za-z0-9_]*)*/)
        )
      ),

    color_literal: ($) => token(/0x[0-9a-fA-F]{6}([0-9a-fA-F]{2})?/),
    size_literal: ($) => token(/\d+(\.\d+)?x\d+(\.\d+)?/),
    unit_literal: ($) => token(/\d[\d_]*(\.\d[\d_]*)?(px|%|em|pt|deg|fr|ms|s)/),
    number: ($) => token(/(0x[0-9a-fA-F_]+|\d[\d_]*(\.\d[\d_]*)?([eE][+-]?\d+)?)/),
    boolean: ($) => choice("true", "false"),

    qualified_name: ($) => sep1($.identifier, "."),
    identifier: ($) => /[A-Za-z_][A-Za-z0-9_]*/,
  },
});

function sep1(rule, sep) {
  return seq(rule, repeat(seq(sep, rule)));
}

function commaSep(rule) {
  return optional(commaSep1(rule));
}

function commaSep1(rule) {
  return seq(rule, repeat(seq(",", rule)), optional(","));
}

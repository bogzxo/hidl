/// <reference types="tree-sitter-cli/dsl" />
// @ts-check
// The grammar of docs/spec/v1/grammar.ebnf for editors. The names of the rules are those of the specification where a
// reader of a tree is helped by them. What the specification decides by a rule in words, such as which `{` opens a block,
// is a conflict here, and the reading that gets to the end wins.

// From the loosest to the tightest, as in docs/spec/v1/syntax.md.
const PREC = {
  loose: 1,
  coalesce: 2,
  or: 3,
  and: 4,
  equality: 5,
  among: 6,
  comparison: 7,
  range: 8,
  sum: 9,
  product: 10,
  prefix: 11,
  postfix: 12,
};

module.exports = grammar({
  name: "hidl",

  extras: ($) => [/\s/, $.doc_comment, $.line_comment, $.block_comment],

  word: ($) => $.identifier,

  conflicts: ($) => [
    [$._expression, $.lambda],
    [$.path, $._world_name],
    [$.method, $.computed],
    [$._condition, $.parenthesized],
    [$.optional_type, $.cast],
    [$._condition, $.if_expression],
    [$.parameter, $._expression],
    [$.block, $.entry],
    [$.block, $.body],
    [$.path],
    [$._statement, $._expression],
    [$.path, $.data],
    [$.path, $._expression],
  ],

  rules: {
    // Files
    file: ($) =>
      seq(
        repeat($._header),
        choice(
          $._document,
          $._layout,
          $.data,
          repeat($._item)
        )
      ),

    _header: ($) => choice($.loose, $.namespace, $.using, $.import),
    loose: ($) => seq("loose", ";"),
    namespace: ($) => seq("namespace", $.path, ";"),
    using: ($) => seq("using", $.path, optional(seq(".", $.selection)), ";"),
    import: ($) => seq("import", $.selection, "from", $.string, ";"),
    selection: ($) => seq("{", commaSep1($.identifier), "}"),
    path: ($) => sep1($.identifier, "."),

    // Declarations
    _item: ($) =>
      choice(
        seq(
          repeat($.annotation),
          choice(
            $._declaration,
            $.type_alias,
            $.test,
            seq($.visibility, choice($._declaration, $.type_alias, $.binding, $.function)),
            $._statement
          )
        ),
        $.project
      ),

    _declaration: ($) =>
      choice($.struct, $.class, $.interface, $.extension, $.enumeration, $.union, $.component, $.behaviour),

    visibility: ($) => choice("public", "private", "internal"),
    annotation: ($) => prec.right(seq("@", field("name", $.identifier), optional($.arguments))),
    project: ($) => seq("project", $.body),
    data: ($) => prec.dynamic(1, seq(field("name", $.identifier), $.body)),

    binding: ($) =>
      seq(
        choice("let", "var", "const"),
        field("name", $._pattern),
        optional(seq(":", field("type", $._type), optional($.limits))),
        optional(seq("=", field("value", $._expression))),
        ";"
      ),
    _pattern: ($) => choice($.identifier, $.tuple_pattern, $.list_pattern, $.selection),
    tuple_pattern: ($) => seq("(", commaSep1($._pattern), ")"),
    list_pattern: ($) => seq("[", commaSep1($.identifier), "]"),

    _beginning: ($) => choice("thread", "async", seq("once", optional("async"))),
    _signature: ($) =>
      seq(
        "func",
        field("name", $.identifier),
        optional($.generics),
        $.parameters,
        optional(seq(":", field("type", $._type), optional($.limits)))
      ),
    _implementation: ($) =>
      seq(repeat($.requirement), choice(field("body", $.block), seq("=>", field("body", $._result), ";"))),
    // `requires amount > 0`, `ensures result >= 0` and `invariant this.has_key when this.is_open`.
    requirement: ($) => seq(choice("requires", "ensures"), $._rule),
    invariant: ($) => seq("invariant", $._rule),
    _rule: ($) =>
      seq(field("condition", $._expression), optional(seq("when", field("guard", $._expression)))),
    function: ($) => seq(optional($._beginning), $._signature, $._implementation),
    method: ($) =>
      seq(
        repeat(choice("static", "open", "abstract", "override")),
        optional($._beginning),
        $._signature,
        choice($._implementation, ";")
      ),
    computed: ($) =>
      seq(
        repeat(choice("open", "override")),
        field("name", $.identifier),
        optional(seq(":", field("type", $._type))),
        "=>",
        field("body", $._result),
        ";"
      ),
    parameters: ($) => seq("(", commaSep($.parameter), ")"),
    parameter: ($) =>
      seq(
        repeat($.annotation),
        field("name", $.identifier),
        optional(seq(":", field("type", $._type), optional($.limits))),
        optional(seq("=", field("value", $._expression)))
      ),
    // The numbers that something can have, `in 0 to 100`, `in 0..`.
    limits: ($) => seq("in", choice($._expression, seq($._expression, ".."), seq("..", $._expression))),
    type_alias: ($) =>
      seq("type", field("name", $.identifier), "=", field("type", $._type), optional($.limits), ";"),
    test: ($) => seq("test", field("name", $.string), optional($.parameters), field("body", $.block)),
    generics: ($) => seq("<", commaSep1($.generic), ">"),
    generic: ($) => seq($.identifier, optional(seq(":", $._type))),

    struct: ($) =>
      seq(
        "struct",
        field("name", $.identifier),
        optional($.generics),
        "{",
        repeat(choice(seq(choice($.field, $.invariant), ","), $.method, $.computed)),
        optional(choice($.field, $.invariant)),
        optional("..."),
        "}"
      ),
    field: ($) =>
      seq(
        repeat($.annotation),
        field("name", $.identifier),
        ":",
        field("type", $._type),
        optional($.limits),
        optional(seq("=", field("value", $._expression)))
      ),
    enumeration: ($) => seq("enum", field("name", $.identifier), "{", commaSep1(alias($.identifier, $.case)), "}"),
    union: ($) =>
      seq("union", field("name", $.identifier), optional($.generics), "{", commaSep1($.case), "}"),
    case: ($) => seq(field("name", $.identifier), optional($.parameters)),

    class: ($) =>
      seq(
        repeat(choice("open", "abstract")),
        "class",
        field("name", $.identifier),
        optional($.generics),
        optional($.parameters),
        optional($.bases),
        $._members
      ),
    interface: ($) =>
      seq(
        "interface",
        field("name", $.identifier),
        optional($.generics),
        optional($.bases),
        "{",
        repeat(choice($.method, seq($.field, ";"))),
        "}"
      ),
    extension: ($) => seq("extend", field("type", $._type), $._members),
    bases: ($) => seq(":", sep1(seq($._type, optional($.arguments)), ",")),
    _members: ($) => seq("{", repeat($._member), "}"),
    _member: ($) =>
      choice(
        seq($.visibility, ":"),
        seq($.invariant, ";"),
        seq(
          repeat($.annotation),
          choice(seq(optional("static"), $.binding), $.method, $.computed, $.event, $.hook)
        )
      ),
    event: ($) => seq("event", field("name", $.identifier), $.parameters, ";"),
    // `on ready { }`, `on tick(dt) { }` and `on change health(old) { }`.
    hook: ($) =>
      seq(
        "on",
        field("name", $.identifier),
        optional(field("of", $.identifier)),
        optional($.parameters),
        field("body", $.block)
      ),

    component: ($) => seq("component", field("name", $.identifier), "{", commaSep(choice($.field, $.invariant)), "}"),
    behaviour: ($) =>
      seq(
        "behaviour",
        field("name", $.identifier),
        optional($.parameters),
        optional(seq("for", $.path)),
        "{",
        repeat(choice($._member, $.expects)),
        "}"
      ),
    expects: ($) => seq("expects", "{", commaSep($.field), "}"),

    // Types
    _type: ($) =>
      choice($.named_type, $.tuple_type, $.function_type, $.optional_type, seq("frozen", $._type)),
    named_type: ($) =>
      prec.right(seq(alias($.path, $.type_name), optional(seq("<", commaSep1($._type), ">")))),
    tuple_type: ($) => seq("(", $._type, ",", commaSep1($._type), ")"),
    function_type: ($) =>
      prec.right(seq("func", "(", commaSep($._type), ")", optional(seq(":", $._type)))),
    optional_type: ($) => prec(PREC.postfix, seq($._type, "?")),

    // Statements
    block: ($) => prec.dynamic(1, seq("{", repeat($._annotated), optional($._expression), "}")),
    _annotated: ($) => seq(repeat($.annotation), $._statement),
    _statement: ($) =>
      choice(
        $.binding,
        $.function,
        $.if_statement,
        $.once_statement,
        $.while_statement,
        $.for_statement,
        $.block,
        seq($.match, optional(";")),
        seq($.try_expression, optional(";")),
        $.return_statement,
        $.throw_statement,
        $.assert_statement,
        $.break_statement,
        $.assignment,
        $.expression_statement
      ),
    return_statement: ($) => seq("return", optional($._expression), ";"),
    throw_statement: ($) => seq("throw", $._expression, ";"),
    assert_statement: ($) => seq("assert", $._expression, optional(seq(",", $._expression)), ";"),
    break_statement: ($) => seq(choice("break", "continue"), ";"),
    assignment: ($) =>
      seq(
        field("left", $._expression),
        field("operator", choice("=", "+=", "-=", "*=", "/=", "%=")),
        field("right", $._expression),
        ";"
      ),
    expression_statement: ($) => seq($._expression, ";"),

    if_statement: ($) =>
      prec.right(seq("if", $._condition, optional(seq("else", field("else", $._statement))))),
    // What runs once for an object, and what runs whenever its condition begins to be true.
    once_statement: ($) => seq(choice("once", "when"), $._condition),
    while_statement: ($) => seq("while", $._condition),
    // Without brackets around it, a block has to follow.
    _condition: ($) =>
      choice(
        prec.dynamic(1, seq("(", field("condition", $._expression), ")", field("body", $._statement))),
        seq(field("condition", $._expression), field("body", $.block))
      ),
    for_statement: ($) => seq("for", $._iteration),
    _iteration: ($) =>
      choice(
        prec.dynamic(1, seq("(", $._each, ")", field("body", $._statement))),
        seq($._each, field("body", $.block))
      ),
    _each: ($) =>
      seq(
        choice(
          field("name", $.names),
          seq(
            field("name", $.identifier),
            optional(seq(",", field("name", choice($.identifier, $.names))))
          )
        ),
        "in",
        field("in", $._expression)
      ),
    names: ($) => seq("(", commaSep1($.identifier), ")"),

    // Expressions
    _expression: ($) =>
      choice(
        $.lambda,
        $.try_expression,
        $.conditional,
        $.binary,
        $.type_test,
        $.unary,
        $.await_expression,
        $.call,
        $.member,
        $.index,
        $.cast,
        $.with_expression,
        $.parenthesized,
        $.tuple,
        $.list,
        $.object,
        $.table,
        $.match,
        $.if_expression,
        $.parallel_map,
        $.buffer,
        $.identifier,
        $.this,
        $.null,
        $.boolean,
        $.number,
        $.version,
        $.size,
        $.measure,
        $.color,
        $.string,
        $.interpolation
      ),

    try_expression: ($) =>
      prec.right(
        PREC.loose,
        seq(
          "try",
          $._result,
          choice("else", seq("catch", "(", field("name", $.identifier), ")")),
          $._result
        )
      ),
    lambda: ($) =>
      prec.right(
        seq(
          choice(
            field("parameter", $.identifier),
            seq(optional(choice("async", "thread")), $.parameters)
          ),
          "=>",
          field("body", $._result)
        )
      ),
    _result: ($) => choice($.block, $._expression),
    conditional: ($) =>
      prec.right(PREC.loose, seq($._expression, "?", $._expression, ":", $._expression)),

    binary: ($) =>
      choice(
        ...[
          [PREC.or, "||"],
          [PREC.and, "&&"],
          [PREC.equality, choice("==", "!=")],
          [PREC.among, "in"],
          [PREC.comparison, choice("<", "<=", ">", ">=")],
          [PREC.range, choice("..", "to")],
          [PREC.sum, choice("+", "-")],
          [PREC.product, choice("*", "/", "%")],
        ].map(([level, operator]) =>
          prec.left(level, seq($._expression, field("operator", operator), $._expression))
        ),
        prec.right(PREC.coalesce, seq($._expression, field("operator", "??"), $._expression))
      ),
    type_test: ($) => prec.left(PREC.among, seq($._expression, "is", field("type", $._type))),
    unary: ($) => prec(PREC.prefix, seq(field("operator", choice("!", "-", "+")), $._expression)),
    await_expression: ($) =>
      prec.right(PREC.prefix, seq("await", $._expression, optional(seq("within", $._expression)))),

    call: ($) => prec(PREC.postfix, seq(field("function", $._expression), $.arguments)),
    member: ($) =>
      prec(PREC.postfix, seq($._expression, choice(".", "?."), field("name", $.identifier))),
    index: ($) => prec(PREC.postfix, seq($._expression, "[", $._index, "]")),
    _index: ($) =>
      choice(
        $._bound,
        seq($._bound, ".."),
        seq("..", optional($._bound)),
        prec(1, seq($.from_end, "..", $._bound)),
        prec(1, seq($._expression, "..", $.from_end)),
        prec(1, seq($.from_end, "to", $._bound)),
        prec(1, seq($._expression, "to", $.from_end))
      ),
    _bound: ($) => choice($._expression, $.from_end),
    from_end: ($) => seq("^", $._expression),
    cast: ($) => prec(PREC.postfix, seq($._expression, "as", field("type", $._type))),
    with_expression: ($) => prec(PREC.postfix, seq($._expression, "with", $.body)),
    arguments: ($) => seq("(", commaSep($.argument), ")"),
    argument: ($) => seq(optional(seq(field("name", $._key), ":")), $._expression),

    parenthesized: ($) => seq("(", $._expression, ")"),
    tuple: ($) => seq("(", $._expression, ",", commaSep1($._expression), ")"),
    list: ($) => seq("[", commaSep($._expression), "]"),
    object: ($) => prec.dynamic(-1, seq(optional(choice("new", field("type", $.path))), $.body)),
    body: ($) => seq("{", commaSep($.entry), "}"),
    entry: ($) =>
      seq(
        repeat($.annotation),
        choice(seq(field("key", choice($._key, $.string)), ":", $._expression), $._expression)
      ),
    // In front of a colon every word is a name.
    _key: ($) =>
      choice(
        $.identifier,
        alias(
          choice(
            "this", "null", "true", "false", "new", "if", "await", "try", "match", "table", "async", "thread",
            "par"
          ),
          $.identifier
        )
      ),
    table: ($) => seq("table", "{", repeat1($.row), "}"),
    row: ($) => seq("|", repeat1(seq($._expression, "|"))),
    match: ($) => seq("match", field("value", $._expression), "{", commaSep1($.arm), "}"),
    arm: ($) =>
      seq(
        sep1($._chosen, ","),
        optional(seq("when", field("when", $._expression))),
        "=>",
        field("body", $._result)
      ),
    _chosen: ($) =>
      choice(
        $.null, $.boolean, $.number, $.version, $.size, $.measure, $.color, $.string,
        alias($.negative, $.unary),
        $.case_pattern
      ),
    negative: ($) => seq("-", choice($.number, $.measure)),
    case_pattern: ($) => seq($.path, optional($.names)),
    if_expression: ($) =>
      prec.dynamic(-1, seq("if", $._expression, $.block, "else", choice($.if_expression, $.block))),
    parallel_map: ($) => seq("par", "map", $.arguments),
    buffer: ($) => seq("Buffer", "<", $._type, ">", $.arguments),

    this: ($) => "this",
    null: ($) => "null",
    boolean: ($) => choice("true", "false"),

    // Scenes and prefabs
    _document: ($) =>
      seq($.document_header, optional($.namespace), optional($.settings), repeat($.entity)),
    document_header: ($) => seq(choice("scene", "prefab"), choice("2d", "3d")),
    settings: ($) => seq("settings", $._values),
    entity: ($) =>
      seq(
        "entity",
        field("name", $._world_name),
        optional(seq(":", field("prefab", choice($.path, $.string)))),
        "{",
        commaSep($._part),
        "}"
      ),
    _part: ($) => choice($.entity, $.removed, $.part, $.change),
    removed: ($) => seq("remove", field("name", $._world_name)),
    part: ($) => seq(field("type", $.path), field("name", $._world_name), $._values),
    change: ($) => seq(field("key", sep1($._world_name, ".")), ":", $._expression),
    _values: ($) => seq("{", commaSep($.value), "}"),
    value: ($) => seq(field("key", $._world_name), ":", $._expression),
    _world_name: ($) => choice($.identifier, $.string),

    // Layouts
    _layout: ($) =>
      seq("layout", repeat($._header), repeat(choice($.style, $.preview, $.design)), $.element),
    style: ($) => seq("style", field("name", $.identifier), "{", commaSep($.setting), "}"),
    preview: ($) =>
      seq("@", "preview", "{", commaSep(seq(field("key", $.path), ":", $._expression)), "}"),
    design: ($) => seq("@", "design", "{", commaSep1($.setting), "}"),
    element: ($) =>
      seq(field("type", $.identifier), optional(field("name", $.identifier)), $._inside),
    _inside: ($) =>
      seq("{", commaSep(choice($.setting, $.element, $.spread, $.if_element, $.for_element)), "}"),
    spread: ($) => seq("...", $.identifier),
    setting: ($) => seq(field("key", $.identifier), optional(seq(":", $._expression))),
    if_element: ($) =>
      prec.right(
        seq(
          "if",
          field("condition", $._expression),
          $._governed,
          optional(seq("else", choice($._governed, $.if_element)))
        )
      ),
    for_element: ($) =>
      seq("for", choice(seq("(", $._each, ")"), $._each), $._governed),
    _governed: ($) => choice($.element, alias($._inside, $.elements)),

    // Words and signs
    identifier: ($) => /[A-Za-z_][A-Za-z0-9_]*/,
    number: ($) => token(/0[xX][0-9a-fA-F](_?[0-9a-fA-F])*|\d(_?\d)*(\.\d(_?\d)*)?([eE][+-]?\d(_?\d)*)?/),
    color: ($) => token(prec(1, /0x[0-9a-fA-F]{6}([0-9a-fA-F]{2})?/)),
    version: ($) => token(/\d+\.\d+\.\d+/),
    size: ($) => token(/\d+x\d+/),
    measure: ($) => token(/\d(_?\d)*(\.\d(_?\d)*)?(px|%|em|pt|deg|fr|ms|s)/),
    string: ($) => token(/"([^"\\\r\n]|\\.)*"/),
    interpolation: ($) =>
      seq(
        '$"',
        repeat(
          choice(
            $.text,
            $.escape,
            seq(token.immediate("{"), field("value", $._expression), "}")
          )
        ),
        token.immediate('"')
      ),
    text: ($) => token.immediate(prec(1, /[^"\\{}\r\n]+/)),
    escape: ($) => token.immediate(prec(1, /\\u\{[0-9a-fA-F]+\}|\\.|\{\{|\}\}/)),

    doc_comment: ($) => token(prec(1, /\/\/\/[^\r\n]*/)),
    line_comment: ($) => token(/\/\/[^\r\n]*/),
    block_comment: ($) => token(/\/\*[^*]*\*+([^/*][^*]*\*+)*\//),
  },
});

/** @param {RuleOrLiteral} rule @param {RuleOrLiteral} sep */
function sep1(rule, sep) {
  return seq(rule, repeat(seq(sep, rule)));
}

/** @param {RuleOrLiteral} rule */
function commaSep(rule) {
  return optional(commaSep1(rule));
}

/** @param {RuleOrLiteral} rule */
function commaSep1(rule) {
  return seq(rule, repeat(seq(",", rule)), optional(","));
}

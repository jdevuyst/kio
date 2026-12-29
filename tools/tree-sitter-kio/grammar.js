/// <reference types="tree-sitter-cli/dsl" />
// @ts-check

// Keyword captures follow structural owners. The lexical scanner classifies
// local frame heads; provider lookup and operator association belong to Kio.
function sep1(rule, sep) {
  return seq(repeat(sep), rule, repeat(seq(repeat1(sep), rule)), repeat(sep));
}

// Chains admit runs of separators, even before the first operand and
// after the last. Declaration chains also accept nominal groups.
function typeChain($, precedence, atom, continuation) {
  return prec.right(precedence, seq(
    optional(atom), $._type_chain_operator, optional(continuation),
  ));
}

// A named pattern needs two slots or a written annotation. A single
// unannotated slot after a colon is a grouped type, including `(_)`.
function namedTuple($, binding, single) {
  return seq($.bracket_lparen, repeat($.separator_comma), choice(
    alias(single, binding),
    seq(binding, repeat1(seq(repeat1($.separator_comma), binding))),
  ), repeat($.separator_comma), $.bracket_rparen);
}

function letBinder($) {
  return choice(alias($._value_identifier_like, $.identifier), alias("_", $.slot));
}

function nestedLocalPattern($, tuple) {
  return seq(optional(seq(alias($._pattern_name, $.identifier), alias(":", $.operator_builtin))), tuple);
}

function hostModifier($) {
  return choice($.keyword_host, seq($._visibility_modifier, $.keyword_host), seq($.keyword_host, $._visibility_modifier));
}

function kw(word) {
  return token(prec(2, word));
}

function fieldOrders(required, optional = [], between = [], separator = null) {
  const orders = [];
  const visit = (prefix, remaining) => {
    if (required.every((rule) => prefix.includes(rule))) {
      if (separator) {
        if (prefix.length) {
          const gap = between.map((rule) => repeat(seq(rule, separator)));
          orders.push(seq(...gap, ...prefix.flatMap((rule, index) =>
            index ? [separator, ...gap, rule] : [rule]),
          ...between.map((rule) => repeat(seq(separator, rule)))));
        } else if (between.length) {
          orders.push(separated(choice(...between), separator));
        }
      } else {
        orders.push(seq(...between, ...prefix.flatMap((rule) => [rule, ...between])));
      }
    }
    for (const rule of remaining) {
      visit([...prefix, rule], remaining.filter((other) => other !== rule));
    }
  };
  visit([], [...required, ...optional]);
  return choice(...orders);
}

function separated(rule, separator) {
  return seq(rule, repeat(seq(separator, rule)));
}

function semicolonBody($, content, { runs = false, empty = false } = {}) {
  const edge = runs ? repeat($.separator_semicolon) : optional($.separator_semicolon);
  return seq($.bracket_lbrace,
    runs && empty ? seq(edge, optional(seq(content, edge))) :
      empty ? optional(seq(edge, content, edge)) : seq(edge, content, edge),
    $.bracket_rbrace);
}

function configField($, keywords) {
  return seq(choice(...keywords.map((word) => alias(kw(word), $.keyword_declaration)), $.identifier), $._field_value);
}

// Keep malformed point-free exponents whole for editor recovery;
// the compiler diagnoses their spelling and offers insertion of `.0`.
const NUMBER = /[0-9][0-9_]*(\.[0-9_]+)?([eE][+\-]?[0-9_]+)?/;
const TYPE_REFERENCE_NAME = /_*[A-Z][a-z]*[0-9]*(?:_[a-z]+[0-9]*)*_*/;
const LABEL_NAME = /[a-z]+[0-9]*(?:_[a-z]+[0-9]*)*_*/;
const PLACEHOLDER_STEM = /_?[a-z]+(?:[0-9]*_[a-z]+)*/;

function ordinaryAtoms($) {
  return choice(
    $.variadic_expression, $.incomplete_variadic_expression,
    $.recursive_call_expression, $.incomplete_recursive_call_expression,
    $.call_expr, $.ufcs_expr, $.block_ufcs_expr, alias($.block_ufcs_result_call, $.call_expr),
    $.expression_path, $.grouped_expression, $.unit_expression,
    $.comptime_literal, $.bool_literal, $.number_literal, $.string_literal, $.literal_annotation,
    $.fn_lambda_expr,
    $.placeholder_expression,
  );
}

module.exports = grammar({
  name: "kio",

  externals: ($) => [
    $._varop_star_open, $._varop_open, $._varop_star_close, $._varop_close,
    $._editor_boundary, $._editor_block_boundary, $._fixed_run, $._minus, $._unowned_bracket_run,
    $._varop_head_open, $._malformed_varop_head_open,
    $._placeholder_open,
    $._editor_eof,
    $.comment_doc, $.doc_fence, $.doc_code, $.doc_reference, $.doc_directive,
    $.doc_heading, $.doc_emphasis, $.doc_strong, $.doc_marker, $.doc_link, $.doc_attribute, $.doc_kio_code, $.doc_kio_self_code,
    $.doc_literal_fallback, $._doc_line_end,
    $._editor_declaration_boundary,
  ],
  extras: ($) => [/[ \t\r\n]+/, $.comment_doc, $.doc_fence, $.doc_code,
    $.doc_heading, $.doc_emphasis, $.doc_strong, $.doc_marker, $.doc_link, $.doc_attribute, $.doc_kio_code, $.doc_kio_self_code,
    $.doc_reference, $.doc_directive, $.doc_literal_fallback, $._doc_line_end, $.comment_line],

  inline: ($) => [$._identifier_like, $._value_identifier_like, $._pattern_name, $._contextual_name, $._expression_name, $._callable_path_segment, $._type_atom, $._type_chain_operator, $._local_binding_name, $._host_type_body, $._host_fn_body, $._block_splice_receiver],
  conflicts: ($) => [
    [$.block_value_arguments, $.expression_arguments],
    [$.block_call, $._ufcs_callable],
    [$.call_expr, $.typed_ufcs_callable],
    [$.import_macro_item, $.keyword_declaration],
    [$._expression_atom, $.block_call, $.call_expr],
    [$.operator_expression, $._closed_operator_expression],
    [$.operator_expression, $._closed_operator_expression, $.variadic_element],
    [$.variadic_open, $.type_param_group],
    [$.variadic_elements, $.operator_builtin],
    [$._raw_unit, $._raw_call_expr],
    [$._local_let_pattern, $.incomplete_numbered_binding],
    [$.build_block],
    [$.macro_body],
    [$.incomplete_macro_decl, $.operator_builtin],
    [$.callable_path],
    [$.callable_path, $.macro_impl_clause],
    [$._expression_atom, $.block_call],
    [$._expression_atom, $._grouped_block_call],
    [$.block_ufcs_expr, $.block_ufcs_result_call],
    [$._expression_atom, $.block_ufcs_result_call],
    [$.expression_arguments, $.unit_expression],
    [$.expression_arguments, $.grouped_expression],
    [$.expression_arguments, $.grouped_expression, $.block_value_arguments],
    [$.call_callee],
    [$.module_path_sep, $.operator_run],
    [$._raw_unit, $.call_expr],
    [$._raw_unit, $._expression_atom],
    [$._expression_atom, $.call_expr],
    [$.macro_captures_clause],
    [$._named_local_pattern_tuple, $._typed_local_pattern_tuple],
    [$._named_local_pattern_tuple, $.local_pattern_tuple],
    [$._named_pattern_tuple, $.pattern_tuple],
    [$.local_binding_pattern, $._single_local_binding],
    [$.binding_pattern, $._single_binding],
    [$.binding_pattern, $._type],
    [$.local_binding_pattern, $.slot],
    [$.local_pattern_tuple, $._typed_local_pattern_tuple],
    [$.expression_path, $.call_callee],
    [$._token, $.recursive_function_definition, $.recursive_function_group, $.call_callee],
    [$._token, $.recursive_call_expression, $.incomplete_recursive_call_expression, $.call_callee],
    [$.expression_path, $.recursive_call_expression, $.incomplete_recursive_call_expression, $.call_callee],
    [$.recursive_call_expression, $.incomplete_recursive_call_expression, $.call_callee],
    [$.recursive_call_annotation, $._recursive_annotation_tail],
    [$.expression_path, $.recursive_call_annotation, $._recursive_annotation_tail],
    [$.expression_path, $._recursive_annotation_tail],
    [$.expression_path, $._star_type_param_binder],
    [$.recursive_call_annotation],
    [$.expression_block, $.unowned_function],
    [$._token, $.call_callee, $._visibility_modifier],
    [$.call_callee, $._visibility_modifier],
    [$.expression_path, $._visibility_modifier],
    [$.expression_path, $.call_callee],
    [$.type_path, $.expression_path],
    [$._type, $.operator_builtin],
    [$._token, $.op_decl, $.incomplete_op_decl, $.call_callee],
  ],
  word: ($) => $.identifier,
  reserved: { global: ($) => [], pattern: ($) => [$.uppercase_identifier] },

  rules: {
    source_file: ($) => choice(
      $.package_file, seq($.signature_file, repeat($._unit)), $.dependency_file, $.lock_file,
      prec.right(seq(
        repeat(choice($.module_decl, $.import_decl, $.incomplete_import_decl)),
        optional(seq($._body_unit, repeat($._unit))),
      )),
    ),
    package_file: ($) => prec.right(seq($.package_decl, fieldOrders([], [
      seq($.build_block, optional($.separator_semicolon)),
      seq($.bridge_block, optional($.separator_semicolon)),
    ]))),

    _declaration: ($) =>
      choice(
        $.host_decl,
        prec.right(seq(choice($.function_definition, $.recursive_function_definition,
          $.recursive_function_group, $.type_rec_group, $.nominal_decl_head,
          $.equiv_definition, $.op_decl, $.variadic_decl, $.macro_decl),
        optional($.separator_semicolon))),
        $.literal_definition,
        $.incomplete_op_decl,
        $.incomplete_variadic_decl,
        $.incomplete_macro_decl,
        $.incomplete_nominal_alias,
        $.type_alias_decl_head,
      ),
    _unit: ($) => choice($.module_decl, $.import_decl, $._body_unit),
    _body_unit: ($) => choice($._declaration, $._raw_unit),
    _raw_unit: ($) =>
      choice(
        $.lexical_binary_number,
        $.variadic_expression,
        $.incomplete_variadic_expression,
        $.fn_lambda_expr,
        $.body_block,
        alias($._raw_ufcs_expr, $.ufcs_expr),
        alias($._raw_call_expr, $.call_expr),
        $.recursive_call_expression,
        $.incomplete_recursive_call_expression,
        $._token,
      ),

    _token: ($) => prec(-100, choice(
      alias($._identifier_like, $.identifier),
      $.unowned_symbol_run,
      $.bool_literal, $.number_literal,
      $.string_literal, $.slot, $.operator_arrow_type, $.operator_arrow_ufcs,
      $.operator_builtin, $.module_path_sep, $.operator_run,
      $.bracket_lparen, $.bracket_rparen, $.bracket_lbrace, $.bracket_rbrace,
      $.bracket_lbracket, $.bracket_rbracket,
      $.separator_semicolon, $.separator_comma, $.separator_dot,
    )),

    package_decl: ($) =>
      seq(
        $.keyword_package,
        alias($._identifier_like, $.identifier),
        $.separator_semicolon,
      ),
    signature_file: ($) =>
      prec.right(30,
        seq(
          $.keyword_signature,
          alias($._identifier_like, $.identifier),
          $.signature_version,
          $.separator_semicolon,
          repeat(seq($.signature_version_block, optional($.separator_semicolon))),
        ),
      ),

    signature_version_block: ($) =>
      seq(
        $.signature_version,
        semicolonBody($, choice(
          fieldOrders([$.signature_breaking_block], [$.signature_with_block, $.signature_nonbreaking_block], [], $.separator_semicolon),
          fieldOrders([$.signature_nonbreaking_block], [$.signature_with_block], [], $.separator_semicolon),
        )),
      ),

    signature_with_block: ($) =>
      seq(
        $.keyword_with,
        semicolonBody($, separated($.signature_module_section, $.separator_semicolon)),
      ),

    signature_breaking_block: ($) =>
      seq($.keyword_breaking, $._signature_change_body),

    signature_nonbreaking_block: ($) =>
      seq($.keyword_nonbreaking, $._signature_change_body),

    _signature_change_body: ($) =>
      semicolonBody($,
        choice(
          fieldOrders([$.signature_add_block], [$.signature_modify_block, $.signature_remove_block], [], $.separator_semicolon),
          fieldOrders([$.signature_modify_block], [$.signature_remove_block], [], $.separator_semicolon),
          $.signature_remove_block,
        ),
      ),

    signature_add_block: ($) =>
      seq($.keyword_add, $._signature_declaration_changes),

    signature_modify_block: ($) =>
      seq($.keyword_modify, $._signature_declaration_changes),

    _signature_declaration_changes: ($) =>
      semicolonBody($, separated(choice($.signature_item_reference, $.signature_module_section), $.separator_semicolon)),

    signature_module_section: ($) =>
      seq($.keyword_module, $.module_path, $.variant_block),

    signature_remove_block: ($) =>
      seq(
        $.keyword_remove,
        semicolonBody($, separated($.signature_item_reference, $.separator_semicolon)),
      ),

    signature_item_reference: ($) =>
      seq(
        $.module_path,
        $.separator_dot,
        alias($._identifier_like, $.identifier),
      ),

    signature_version: ($) =>
      seq(
        alias(kw("v"), $.keyword_declaration),
        $.bracket_lparen,
        $.number_literal,
        $.bracket_rparen,
      ),

    dependency_file: ($) =>
      prec.right(30,
        seq(
          $.keyword_dependency,
          alias($._identifier_like, $.identifier),
          $.separator_semicolon,
          repeat($.dependency_remap),
          $.source_block, optional($.separator_semicolon),
          repeat($.dependency_remap),
        ),
      ),

    lock_file: ($) =>
      prec.right(30,
        seq(
          $.keyword_lock,
          $.identifier,
          $.separator_semicolon,
          $.resolved_block, optional($.separator_semicolon),
        ),
      ),

    source_block: ($) => seq($.keyword_source, semicolonBody($, separated(alias($._source_config_field, $.config_field), repeat1($.separator_semicolon)), { runs: true })),
    resolved_block: ($) => seq($.keyword_resolved, semicolonBody($, separated(alias($._resolved_config_field, $.config_field), repeat1($.separator_semicolon)), { runs: true })),
    dependency_remap: ($) => seq(
      alias(kw(choice("rehost", "retype")), $.keyword_declaration), $.remap_path,
      alias(kw("to"), $.keyword_declaration), $.remap_path, $.separator_semicolon,
    ),
    remap_path: ($) => seq($.module_path, optional(seq($.separator_dot, alias($.uppercase_identifier, $.entity_name_type)))),

    variant_block: ($) => semicolonBody($, choice(
      separated($._variant_entry, $.separator_semicolon),
      seq(separated($._variant_import, $.separator_semicolon),
        optional(seq($.separator_semicolon, separated($._variant_entry, $.separator_semicolon)))),
    ), { empty: true }),
    _variant_import: ($) => alias($._variant_import_body, $.import_decl),
    _variant_import_body: ($) => seq($.keyword_import, choice(
      $._import_intrinsics_tail, $._import_qualified_tail, $._import_selective_tail,
    )),
    _variant_entry: ($) => choice(
      alias($._variant_host_decl, $.host_decl), $.fn_decl_head,
      alias($._type_alias_decl_body, $.type_alias_decl_head),
      $.type_rec_group, $.nominal_decl_head,
    ),
    build_block: ($) => seq($.keyword_build,
      semicolonBody($, fieldOrders([], [$.cache_declaration, $.docs_block], [$.target_block], repeat1($.separator_semicolon)), { runs: true, empty: true })),
    cache_declaration: ($) => seq(alias(kw("cache"), $.keyword_declaration), $._field_value),
    docs_block: ($) => seq(
      alias(kw("docs"), $.keyword_declaration),
      semicolonBody($, separated(alias($._docs_config_field, $.config_field), repeat1($.separator_semicolon)), { runs: true, empty: true }),
    ),
    target_block: ($) => seq(
      alias(kw("target"), $.keyword_declaration), choice(
        $.target_name,
        seq($.bracket_lparen, $.target_name, $.separator_comma, $._config_string_value, $.bracket_rparen),
      ),
      $.bracket_lbrace, repeat($.separator_semicolon), optional($._target_entries), $.bracket_rbrace,
    ),
    _target_entries: ($) => choice(
      seq($.config_field, optional(seq(repeat1($.separator_semicolon), optional($._target_entries)))),
      seq($.target_naming_block, optional(seq(repeat1($.separator_semicolon), optional($._target_fields)))),
    ),
    _target_fields: ($) => seq(
      separated($.config_field, repeat1($.separator_semicolon)), repeat($.separator_semicolon),
    ),
    target_naming_block: ($) => seq(
      alias(kw("naming"), $.keyword_declaration),
      semicolonBody($, separated(alias($._naming_config_field, $.config_field), repeat1($.separator_semicolon)), { runs: true, empty: true }),
    ),
    _naming_config_field: ($) => seq($.identifier, $._config_string_value),
    target_name: ($) => seq($.identifier, repeat(seq(alias("-", $.operator_run), $.identifier))),
    config_field: ($) => seq($.identifier, $._field_value),
    _source_config_field: ($) => configField($, ["path", "git", "ref"]),
    _resolved_config_field: ($) => configField($, ["git", "ref", "path", "commit", "sig"]),
    _docs_config_field: ($) => configField($, ["md_src", "support", "md_out", "html_out"]),
    _field_value: ($) => choice($._config_scalar, $.number_literal),
    _config_scalar: ($) => choice(alias($._parenthesized_unit, $.unit_expression), $._config_string, $.identifier, $.grouped_config_value),
    _config_string: ($) => repeat1($.string_literal),
    _config_string_value: ($) => choice($._config_string, $.grouped_config_string),
    grouped_config_string: ($) => seq($.bracket_lparen, $._config_string_value, $.bracket_rparen),
    grouped_config_value: ($) => seq($.bracket_lparen, $._config_scalar, $.bracket_rparen),
    bridge_block: ($) => seq(
      $.keyword_bridge,
      semicolonBody($, separated($.bridge_glob, $.separator_semicolon), { empty: true }),
    ),
    bridge_glob: ($) => seq($._bridge_segment, repeat(choice(
      seq($.module_path_sep, $._bridge_segment),
      alias(token(/\/\*\*?/), $.operator_run),
    ))),
    _bridge_segment: ($) => choice(alias($._identifier_like, $.identifier), alias(token(/\*\*?/), $.operator_run)),
    host_decl: ($) => choice(
      seq(hostModifier($), choice($.host_type_head, alias($._incomplete_host_type_head, $.host_type_head))),
      seq(hostModifier($), $.host_fn_head),
    ),
    _variant_host_decl: ($) => seq(
      hostModifier($),
      choice(alias($._signature_host_type_head, $.host_type_head), alias($._signature_host_fn_head, $.host_fn_head)),
    ),
    _signature_host_type_head: ($) => $._host_type_body,
    _signature_host_fn_head: ($) => $._host_fn_body,
    host_type_head: ($) => seq($._host_type_body, $.separator_semicolon),
    _host_type_body: ($) => seq(
      $.keyword_type, alias($.uppercase_identifier, $.entity_name_type),
      optional($.type_param_list), optional($.role_annotation),
    ),
    _incomplete_host_type_head: ($) => prec.dynamic(-1, prec.right(seq(
      $.keyword_type, alias($.uppercase_identifier, $.entity_name_type),
      optional($.type_param_list),
      optional(choice($.role_annotation, $.incomplete_role_annotation)),
    ))),
    incomplete_role_annotation: ($) => seq(alias(kw("role"), $.keyword_declaration), $.bracket_lparen),
    role_annotation: ($) => seq(
      alias(kw("role"), $.keyword_declaration), $.bracket_lparen,
      alias(choice("i8", "i16", "i32", "i64", "i128", "u8", "u16", "u32", "u64", "u128", "f32", "f64", "bool", "str"), $.keyword_declaration),
      $.bracket_rparen,
    ),
    host_fn_head: ($) => seq($._host_fn_body, $.separator_semicolon),
    _host_fn_body: ($) => seq(
      $.keyword_fn, alias($._identifier_like, $.entity_name_function),
      $.fn_signature, optional($._fn_return_type),
    ),

    keyword_package: ($) => kw("pkg"),
    keyword_build: ($) => kw("build"),
    keyword_host: ($) => kw("host"),
    keyword_bridge: ($) => kw("bridge"),
    keyword_dependency: ($) => kw("dep"),
    keyword_source: ($) => kw("source"),
    keyword_lock: ($) => kw("lock"),
    keyword_resolved: ($) => kw("resolved"),
    keyword_signature: ($) => kw("sig"),
    keyword_with: ($) => kw("with"),
    keyword_breaking: ($) => kw("breaking"),
    keyword_nonbreaking: ($) => kw("nonbreaking"),
    keyword_add: ($) => kw("add"),
    keyword_modify: ($) => kw("modify"),
    keyword_remove: ($) => kw("remove"),

    _identifier_like: ($) => choice($.uppercase_identifier, $._value_identifier_like),
    _value_identifier_like: ($) => choice($.identifier, $._contextual_name),
    // Keep type names out of all slots, even after a comma where there
    // is no longer a competing type path to consume the word.
    _pattern_name: ($) => choice(reserved("pattern", $.identifier), $._contextual_name),
    _contextual_name: ($) =>
      choice(
        $.keyword_varop,
        $.keyword_let, $.keyword_rec, $.keyword_recur,
        "poly", "cont", "escape",
        $.keyword_declaration,
        $.keyword_dependency,
        $.keyword_source,
        $.keyword_lock,
        $.keyword_resolved,
        $.keyword_signature,
        $.keyword_with,
        $.keyword_breaking,
        $.keyword_nonbreaking,
        $.keyword_add,
        $.keyword_modify,
        $.keyword_remove,
        $.keyword_package,
        $.keyword_module,
        $.keyword_build,
        $.keyword_host,
        $.keyword_bridge,
        $.keyword_import,
        $.keyword_op,
        $.keyword_op_macro,
        alias($._keyword_variadic, $.identifier),
        $.keyword_as,
        $.keyword_type,
        $.keyword_pub,
        $.keyword_pure,
        $.keyword_fn,
        $.keyword_literal,
        $.keyword_equiv,
      ),
    module_decl: ($) =>
      seq(
        $.keyword_module,
        field("path", $.module_path),
        $.separator_semicolon,
      ),
    keyword_module: ($) => kw("mod"),
    module_path: ($) =>
      prec.right(seq(
        $._module_segment,
        repeat(seq($.module_path_sep, $._module_segment)),
      )),
    module_path_sep: ($) => "/",
    _module_segment: ($) => alias($._identifier_like, $.entity_name_module),
    import_decl: ($) => prec.dynamic(30, $._import_decl_body),
    _import_decl_body: ($) =>
      prec.dynamic(30, seq(
          $.keyword_import,
          choice(
            seq($._import_intrinsics_tail, $.separator_semicolon),
            seq($._import_qualified_tail, $.separator_semicolon),
            prec.right(seq($._import_selective_tail, optional($.separator_semicolon))),
          ),
        )),

    keyword_import: ($) => kw("import"),
    incomplete_import_decl: ($) => prec.dynamic(-1, prec.right(seq(
      $.keyword_import, $.module_path, optional(seq(
        $.bracket_lbrace, $._editor_declaration_boundary,
      )),
    ))),
    keyword_op: ($) => kw("op"),
    keyword_op_macro: ($) => kw("op_macro"),
    keyword_varop: ($) => kw("op_var"),
    _keyword_variadic: ($) => token(prec(3, "variadic")),
    keyword_as: ($) => "as",
    keyword_type: ($) => kw("type"),
    keyword_pure: ($) => kw("pure"),

    _import_intrinsics_tail: ($) =>
      seq(
        alias(choice("__intrinsics__", "__comptime__"), $.entity_name_module),
      ),

    _import_qualified_tail: ($) =>
      prec(
        1,
        seq(
          $.module_path,
          alias($.keyword_as, $.keyword_declaration),
          alias($._identifier_like, $.entity_name_module),
        ),
      ),

    _import_selective_tail: ($) =>
      prec(
        1,
        seq(
          $.module_path,
          semicolonBody($, separated(choice(
            $.import_macro_item,
            $.import_operator_item,
            $.import_named_item,
          ), repeat1($.separator_semicolon)), { runs: true, empty: true }),
        ),
      ),

    import_named_item: ($) => prec.right(1, seq(
      choice($.keyword_fn, $.keyword_type, $.keyword_literal),
      field("source", alias($._identifier_like, $.identifier)),
      optional(seq(alias($.keyword_as, $.keyword_declaration), field("alias", alias($._identifier_like, $.identifier)))),
    )),

    import_macro_item: ($) => prec.dynamic(25, seq(
      $.keyword_declaration,
      field("source", alias($._value_identifier_like, $.entity_name_function)),
      optional(seq(alias($.keyword_as, $.keyword_declaration),
        field("alias", alias($._value_identifier_like, $.entity_name_function)))),
    )),

    import_operator_item: ($) =>
      prec.dynamic(20,
        // Attach `as` to the complete pattern before ending this import item.
        prec.right(choice(
          seq(choice($.keyword_op, $.keyword_op_macro), repeat1($._import_pattern_token),
            optional(seq(alias($.keyword_as, $.keyword_declaration), repeat1($._import_pattern_token)))),
          seq($.keyword_varop, choice($.variadic_head, alias($._malformed_varop_head_open, $.variadic_open)),
            optional(seq(alias($.keyword_as, $.keyword_declaration), $.variadic_head))),
        )),
      ),

    _import_pattern_token: ($) =>
      choice($._import_pattern_leaf, $.import_pattern_group),

    import_pattern_group: ($) =>
      seq(
        $.bracket_lparen,
        $._expression_operator,
        $.bracket_rparen,
      ),

    _import_pattern_leaf: ($) =>
      choice(
        $.slot,
        $.delayed_slot,
        $.operator_builtin,
        $.operator_arrow_type,
        $._operator_run,
      ),
    type_rec_group: ($) =>
      prec.dynamic(50,
        seq(
          $.keyword_rec,
          semicolonBody($, seq($._type_rec_member, $.separator_semicolon,
            separated($._type_rec_member, $.separator_semicolon))),
        ),
      ),
    _type_rec_member: ($) => choice(alias($._type_alias_decl_body, $.type_alias_decl_head),
      $.nominal_decl_head),
    nominal_decl_head: ($) =>
      prec.dynamic(40, seq(
        optional($._visibility_modifier),
        optional($.keyword_rec),
        $.keyword_type,
        $.nominal_group,
      )),
    nominal_group: ($) => semicolonBody($,
      separated($.nominal_entry, repeat1($.separator_semicolon)), { runs: true }),
    nominal_entry: ($) => prec.right(seq(
      alias($.uppercase_identifier, $.entity_name_type),
      optional($.type_param_list),
      repeat($.existential_binder),
      alias(":", $.operator_builtin),
      $._type,
      optional($.nominal_members),
    )),
    nominal_members: ($) => semicolonBody($,
      separated($.nominal_member, repeat1($.separator_semicolon)), { runs: true }),
    nominal_member: ($) => seq(
      optional($._visibility_modifier),
      alias(kw(choice("mk", "get")), $.entity_name_function),
    ),

    keyword_literal: ($) => kw("lit"),

    function_definition: ($) =>
      choice(
        seq($.fn_decl_head, $._editor_boundary),
        prec.dynamic(1, seq($.fn_decl_head, $.expression_block)),
      ),

    recursive_function_definition: ($) =>
      seq(
        optional($._visibility_modifier),
        $.keyword_rec,
        $.recursive_capability,
        $.function_definition,
      ),

    recursive_function_group: ($) =>
      seq(
        $.keyword_rec,
        $.recursive_capability,
        semicolonBody($, separated($.function_definition, $.separator_semicolon)),
      ),

    recursive_capability: ($) =>
      prec.dynamic(10, seq($.bracket_lparen, $._capability_value, $.bracket_rparen)),
    _capability_value: ($) => choice($.expression_path, $.grouped_capability_value),
    grouped_capability_value: ($) => seq($.bracket_lparen, $._capability_value, $.bracket_rparen),

    expression_block: ($) => choice($._complete_expression_block, $.incomplete_expression_block),
    _complete_expression_block: ($) => seq(
      $.bracket_lbrace, repeat($.separator_semicolon),
      repeat(seq(choice($.let_statement, $._expression), repeat1($.separator_semicolon))),
      optional(choice($._expression, $.incomplete_numbered_binding)), repeat($.unowned_function), $.bracket_rbrace,
    ),
    incomplete_expression_block: ($) => seq(
      $.bracket_lbrace, repeat($.separator_semicolon),
      repeat(seq(choice($.let_statement, $._expression), repeat1($.separator_semicolon))),
      optional(choice($._expression, $.incomplete_numbered_binding)), repeat($.function_definition), $._editor_eof,
    ),
    unowned_function: ($) => seq(
      alias($.fn_decl_head, $.unowned_function_head),
      alias($._complete_expression_block, $.expression_block),
    ),
    let_statement: ($) => seq(
      $.keyword_let,
      choice($._local_let_pattern, seq($.separator_dot, $.grouped_existential_pattern)),
      alias("=", $.operator_builtin), $._expression,
    ),
    incomplete_numbered_binding: ($) => prec.dynamic(10, seq(
      $.keyword_let, $.numbered_binding,
      optional(choice(alias("=", $.operator_builtin), alias("<-", $.operator_run))),
    )),
    _local_let_pattern: ($) => choice(
      letBinder($),
      seq($.separator_dot, $.local_pattern_tuple),
      $.numbered_binding,
    ),
    numbered_binding: ($) => seq(
      alias($._placeholder_open, $.separator_dot),
      alias(token.immediate(PLACEHOLDER_STEM), $.variable_parameter),
      alias(token.immediate("."), $.separator_dot),
    ),
    grouped_existential_pattern: ($) => seq($.bracket_lparen,
      repeat1($.existential_binder),
      choice(letBinder($), alias($._typed_local_pattern_tuple, $.local_pattern_tuple)),
      $.bracket_rparen),
    local_binding_pattern: ($) => choice(
      $._local_binding_name, $._local_binding_type,
      $.local_pattern_tuple,
      seq(alias($._pattern_name, $.identifier), alias(":", $.operator_builtin),
        alias($._named_local_pattern_tuple, $.local_pattern_tuple)),
    ),
    _named_local_pattern_tuple: ($) => namedTuple($, $.local_binding_pattern, $._single_local_binding),
    _single_local_binding: ($) => choice(
      $._local_binding_type,
      nestedLocalPattern($, alias($._named_local_pattern_tuple, $.local_pattern_tuple)),
    ),
    _local_binding_name: ($) => choice(alias($._pattern_name, $.identifier), alias("_", $.slot)),
    _local_binding_type: ($) => seq(
      $._local_binding_name, alias(":", $.operator_builtin), $._type,
    ),
    local_pattern_tuple: ($) => seq($.bracket_lparen, sep1($.local_binding_pattern, $.separator_comma), $.bracket_rparen),
    // An existential opening needs an annotated leaf at any depth.
    _typed_local_pattern_tuple: ($) => seq(
      $.bracket_lparen, repeat($.separator_comma),
      repeat(seq($.local_binding_pattern, repeat1($.separator_comma))),
      alias($._typed_local_binding, $.local_binding_pattern),
      repeat(seq(repeat1($.separator_comma), $.local_binding_pattern)),
      repeat($.separator_comma), $.bracket_rparen,
    ),
    _typed_local_binding: ($) => prec(1, choice(
      $._local_binding_type,
      nestedLocalPattern($, alias($._typed_local_pattern_tuple, $.local_pattern_tuple)),
    )),
    keyword_let: ($) => kw("let"),
    existential_binder: ($) => seq(
      alias("<", $.operator_run), alias($._identifier_like, $.variable_parameter),
      alias(">", $.operator_run),
    ),
    binding_pattern: ($) => choice(
      alias($._pattern_name, $.variable_parameter), $.slot,
      $._parameter_annotation, $.pattern_tuple,
    ),
    _parameter_annotation: ($) => seq(
      choice(alias($._pattern_name, $.variable_parameter), $.slot), alias(":", $.operator_builtin),
      choice($._type, alias($._named_pattern_tuple, $.pattern_tuple)),
    ),
    _named_pattern_tuple: ($) => namedTuple($, $.binding_pattern, $._single_binding),
    _single_binding: ($) => choice(
      $._parameter_annotation, alias($._named_pattern_tuple, $.pattern_tuple),
    ),
    pattern_tuple: ($) => seq($.bracket_lparen, optional(sep1($.binding_pattern, $.separator_comma)), $.bracket_rparen),
    _expression: ($) => choice($.operator_expression, $._expression_atom),
    _expression_atom: ($) => choice(ordinaryAtoms($), $.block_call),
    // A complete native block call owns its body before the competing
    // name/operator/label interpretation of the same words.
    block_call: ($) => prec.dynamic(30, prec.right(seq(
      field('head', choice($.call_callee, $.grouped_expression)),
      repeat(field('prefix', $.block_value_arguments)),
      field('first', $.neutral_block),
      repeat(field('labelled', $.labelled_block)),
      optional(field('elided', $.elided_block)),
    ))),
    block_value_arguments: ($) => seq(
      $.bracket_lparen,
      repeat($.separator_comma),
      optional(seq($._expression,
        repeat(seq(repeat1($.separator_comma), $._expression)),
        repeat($.separator_comma))),
      $.bracket_rparen,
    ),
    labelled_block: ($) => seq(field('label', alias($.identifier, $.block_label)), field('body', $.neutral_block)),
    elided_block: ($) => prec.right(seq(field('label', alias($.identifier, $.block_label)), field('body', $.block_call))),
    // Retain suffix ownership while editing missing final-label braces. The
    // compiler rejects that combination and supplies the brace-insertion fix.
    block_ufcs_expr: ($) => prec.dynamic(1, choice(
      $._forward_block_ufcs_expr,
      prec.left(20, seq(
        field('call', $._grouped_block_call),
        alias($._left_ufcs_arrow, $.operator_arrow_ufcs),
        field('receiver', $._block_splice_receiver),
      )),
    )),
    _forward_block_ufcs_expr: ($) => prec.right(20, seq(
      field('receiver', choice($._expression_atom, alias($._closed_operator_expression, $.operator_expression))),
      alias($._right_ufcs_arrow, $.operator_arrow_ufcs),
      field('call', $.block_call),
    )),
    _grouped_block_call: ($) => choice($.block_call, $.grouped_block_call),
    grouped_block_call: ($) => seq($.bracket_lparen, $._grouped_block_call, $.bracket_rparen),
    _block_splice_receiver: ($) => choice(
      $.call_expr, $.expression_path, $.grouped_expression, $.unit_expression,
      $.variadic_expression, $.incomplete_variadic_expression,
      $.recursive_call_expression, $.incomplete_recursive_call_expression,
      $.bool_literal, $.number_literal, $.string_literal,
      $.fn_lambda_expr, $.placeholder_expression, $.block_call,
      alias($._closed_operator_expression, $.operator_expression),
      alias($.block_receiver_call, $.call_expr),
    ),
    block_receiver_call: ($) => prec.left(seq(
      choice($.block_call, $.unit_expression, $.placeholder_expression,
        $.recursive_call_expression, alias($.block_receiver_call, $.call_expr)),
      choice($.expression_arguments, $.call_type_arguments),
    )),
    block_ufcs_result_call: ($) => prec.left(seq(
      choice(alias($._forward_block_ufcs_expr, $.block_ufcs_expr), alias($.block_ufcs_result_call, $.call_expr)),
      choice($.expression_arguments, $.call_type_arguments),
    )),
    neutral_block: ($) => choice($._complete_neutral_block, $.incomplete_neutral_block),
    _complete_neutral_block: ($) => prec(2, seq(
      $.bracket_lbrace, repeat($.separator_semicolon),
      repeat(seq(choice($.neutral_bind, $.let_statement, $._expression),
        repeat1($.separator_semicolon))),
      optional(choice($._expression, $.incomplete_numbered_binding)), repeat($.unowned_function), $.bracket_rbrace,
    )),
    incomplete_neutral_block: ($) => prec(2, seq(
      $.bracket_lbrace, repeat($.separator_semicolon),
      repeat(seq(choice($.neutral_bind, $.let_statement, $._expression),
        repeat1($.separator_semicolon))),
      optional(choice($._expression, $.incomplete_numbered_binding)), repeat($.function_definition), $._editor_eof,
    )),
    neutral_bind: ($) => seq($.keyword_let, $._local_let_pattern,
      alias('<-', $.operator_run), $._expression),
    operator_expression: ($) => choice(
      prec.right(3, seq($._expression_operator, $._expression)),
      $._closed_operator_expression,
      prec.dynamic(1, seq($._expression, $._expression_operator, $._expression)),
    ),
    _closed_operator_expression: ($) => prec.dynamic(2, seq($._expression, $._expression_operator)),
    _expression_operator: ($) => choice($.operator_run, $.operator_builtin, $.operator_arrow_type),
    placeholder_expression: ($) => seq(
      alias($._placeholder_open, $.separator_dot),
      alias(token.immediate(PLACEHOLDER_STEM), $.variable_parameter),
      alias(token.immediate("."), $.separator_dot),
      $.expression_block,
    ),
    variadic_expression: ($) => prec.dynamic(60, seq(
      choice($.variadic_open, $.ambiguous_lbracket_star),
      optional($.variadic_elements), $.variadic_close)),
    incomplete_variadic_expression: ($) => prec.dynamic(30, prec.right(seq(
      choice($.variadic_open, $.ambiguous_lbracket_star), optional($.variadic_elements), $._editor_boundary,
    ))),
    variadic_head: ($) => seq(
      alias($._varop_head_open, $.bracket_lbracket),
      optional(seq($._expression_operator, optional($._expression_operator))),
      $.bracket_rbracket,
    ),
    variadic_head_gap: ($) => choice($.head_whitespace, $.comment_doc, $.comment_line),
    head_whitespace: ($) => token.immediate(/[ \t\r\n]+/),
    // Imported patterns determine association in the compiler. The editor owns
    // the structural frame and the lexical words inside its value region.
    variadic_elements: ($) => choice(
      // With a written ! marker, the final ! belongs to the frame, not the
      // preceding value name's adjacent operator.
      prec.dynamic(20, seq(alias("!", $.operator_builtin),
        sep1(alias($._bang_frame_element, $.variadic_element), $.separator_comma), alias("!", $.operator_builtin))),
      repeat1($._expression_operator),
      seq(repeat($._expression_operator), repeat1($.separator_comma), repeat($._expression_operator)),
      seq(repeat($._expression_operator), sep1($.variadic_element, $.separator_comma), repeat($._expression_operator)),
    ),
    variadic_element: ($) => $._expression,
    _bang_frame_element: ($) => prec(3, $._expression),
    variadic_star_close: ($) => $._varop_star_close,
    variadic_open: ($) => $.bracket_lbracket,
    variadic_close: ($) => $.bracket_rbracket,
    forall_type: ($) => prec.dynamic(65, seq($.type_param_list, $._type)),
    incomplete_forall_type: ($) => seq(
      $.type_param_list, optional($.operator_arrow_type), $._editor_boundary,
    ),
    _type: ($) => choice($._type_atom, $.forall_type, $.type_arrow, $.type_product),
    _type_atom: ($) => choice(
      $.type_path, $.type_group,
      alias(".", $.separator_dot), alias("!", $.operator_builtin), $.slot,
    ),
    type_path: ($) => prec.dynamic(1, prec.right(seq(
      repeat(seq(alias($._expression_name, $.identifier), $.separator_dot)),
      alias($.uppercase_identifier, $.entity_name_type),
      repeat(choice($.type_arguments, $.incomplete_type_arguments)),
    ))),
    type_arguments: ($) => seq($.bracket_lbracket, $._type, $.bracket_rbracket),
    incomplete_type_arguments: ($) => seq(
      $.bracket_lbracket, optional($._type), $._editor_block_boundary,
    ),
    type_group: ($) => seq($.bracket_lparen, $._type, $.bracket_rparen),
    type_arrow: ($) => prec.right(1, seq(
      $._type_atom, $.operator_arrow_type, choice($._type_atom, $.forall_type, $.type_arrow),
    )),
    type_product: ($) => typeChain($, 2, $._type_atom, choice($._type_atom, $.type_product)),
    _type_chain_operator: ($) => choice(
      alias(choice("&", "|"), $.operator_builtin), alias(choice(/&&+/, /\|\|+/), $.operator_run),
    ),

    _expression_name: ($) =>
      $._identifier_like,

    expression_path: ($) =>
      choice(
        prec.right(seq(
          alias($._identifier_like, $.identifier),
          repeat(seq($.separator_dot, alias($._expression_name, $.identifier))),
        )),
      ),

    expression_arguments: ($) => seq(
      $.bracket_lparen,
      optional(sep1($._expression, $.separator_comma)),
      $.bracket_rparen,
    ),
    call_type_arguments: ($) => seq(
      $.bracket_lbracket, choice($._type, $.incomplete_forall_type), $.bracket_rbracket,
    ),
    literal_annotation: ($) => prec(2, seq(
      choice($.number_literal, $.string_literal, $.bool_literal),
      $.bracket_lbracket, $._type, $.bracket_rbracket,
    )),

    recursive_call_expression: ($) =>
      prec.dynamic(10, seq(
        $.keyword_recur,
        optional($.recursive_call_annotations),
        alias($._expression_name, $.entity_name_function),
        $.expression_arguments,
      )),

    incomplete_recursive_call_expression: ($) => prec.dynamic(5, prec.right(choice(
      seq($.keyword_recur, optional($.recursive_call_annotations),
        alias($._expression_name, $.entity_name_function)),
      seq($.keyword_recur, $.bracket_lparen, optional($._recursive_call_annotation_sequence),
        $._editor_block_boundary),
    ))),

    recursive_call_annotations: ($) =>
      seq(
        $.bracket_lparen,
        optional($._recursive_call_annotation_sequence),
        $.bracket_rparen,
      ),

    _recursive_call_annotation_sequence: ($) => choice(
      sep1(choice($.recursive_call_annotation, $.invalid_recursive_call_annotation), $.separator_comma),
      repeat1($.separator_comma),
    ),

    recursive_call_annotation: ($) => choice(
      prec.dynamic(2, prec.right(seq(
        field("name", alias(choice("poly", "cont", "escape"), $.keyword_control)),
        repeat($._recursive_annotation_tail),
      ))),
      prec.dynamic(1, prec.right(seq(
        field("name", alias($._identifier_like, $.identifier)),
        repeat($._recursive_annotation_tail),
      ))),
    ),

    invalid_recursive_call_annotation: ($) => prec.right(repeat1($._recursive_annotation_tail)),

    recursive_recovery_group: ($) => choice(
      seq($.bracket_lparen, repeat(choice($._recursive_annotation_tail, $.separator_comma)), $.bracket_rparen),
      seq($.bracket_lbrace, repeat(choice($._recursive_annotation_tail, $.separator_comma)), $.bracket_rbrace),
      seq($.variadic_open, repeat(choice($._recursive_annotation_tail, $.separator_comma)), $.variadic_close),
      seq($.variadic_open,
        repeat(choice($._recursive_annotation_tail, $.separator_comma)), $._editor_boundary),
    ),

    _recursive_annotation_tail: ($) => choice(
      $.recursive_recovery_group, alias($._identifier_like, $.identifier),
      $.unowned_symbol_run,
      $.bool_literal, $.number_literal,
      $.string_literal, $.slot, $.operator_arrow_type, $.operator_arrow_ufcs,
      $.operator_builtin, $.module_path_sep, $.operator_run,
      $.separator_semicolon, $.separator_dot,
    ),

    grouped_expression: ($) => seq($.bracket_lparen, sep1($._expression, $.separator_comma), $.bracket_rparen),
    _parenthesized_unit: ($) => seq($.bracket_lparen, $.bracket_rparen),
    unit_expression: ($) => seq($.bracket_lparen, repeat($.separator_comma), $.bracket_rparen),

    type_alias_decl_head: ($) => seq($._type_alias_decl_body, $.separator_semicolon),
    incomplete_nominal_alias: ($) => prec.dynamic(-1, seq(
      optional($._visibility_modifier), optional($.keyword_rec), $.keyword_type,
      alias($.uppercase_identifier, $.entity_name_type), optional($.type_param_list),
      alias("=", $.operator_builtin), $.bracket_lbrace,
      choice($._editor_eof, $._editor_declaration_boundary),
    )),
    _type_alias_decl_body: ($) =>
      prec.dynamic(20, prec.right(
        seq(
          optional($._visibility_modifier),
          optional($.keyword_rec),
          $.keyword_type,
          alias($.uppercase_identifier, $.entity_name_type),
          optional($.type_param_list),
          seq(
            alias("=", $.operator_builtin),
            $._declaration_type,
          ),
        ),
      )),

    uppercase_identifier: ($) => token(prec(1, TYPE_REFERENCE_NAME)),
    lowercase_identifier: ($) => token(prec(1, LABEL_NAME)),
    type_param_list: ($) => prec.right(repeat1($.type_param_group)),

    type_param_group: ($) =>
      choice(
        seq(
          $.bracket_lbracket,
          $._type_param_group_after_open,
        ),
        seq(
          $.ambiguous_lbracket_star,
          $._star_type_param_binder,
          $._type_param_group_after_first_binder,
        ),
      ),

    _star_type_param_binder: ($) => alias($._identifier_like, $.variable_parameter),

    _type_param_group_after_open: ($) =>
      seq(
        $.type_param_binder,
        $._type_param_group_after_first_binder,
      ),

    _type_param_group_after_first_binder: ($) =>
      seq(
        $.bracket_rbracket,
      ),
    fn_lambda_expr: ($) => prec.dynamic(20, seq(
      $.separator_dot, optional(seq($.fn_signature, optional($._fn_return_type))), $.expression_block,
    )),

    body_block: ($) => $.expression_block,

    _raw_call_expr: ($) => prec.left(seq(
      choice($.call_callee, alias($._raw_call_expr, $.call_expr),
        alias($._raw_ufcs_expr, $.ufcs_expr), $.literal_annotation,
        $.grouped_expression, $.fn_lambda_expr, $.number_literal, $.string_literal, $.bool_literal),
      choice($.expression_arguments, $.call_type_arguments),
    )),
    _raw_native_atom: ($) => choice(
      $.variadic_expression, $.incomplete_variadic_expression,
      $.recursive_call_expression, $.incomplete_recursive_call_expression,
      alias($._raw_call_expr, $.call_expr), alias($._raw_ufcs_expr, $.ufcs_expr),
      $.expression_path, $.grouped_expression, $.unit_expression,
      $.bool_literal, $.number_literal, $.string_literal, $.literal_annotation, $.fn_lambda_expr,
      $.placeholder_expression,
    ),
    _raw_ufcs_expr: ($) => choice(
      prec.right(20, seq(field("receiver", $._raw_native_atom),
        alias($._right_ufcs_arrow, $.operator_arrow_ufcs),
        field("callee", $._ufcs_callable), optional($._call_args_group))),
      prec.left(20, seq(field("callee", choice($.call_callee, alias($._raw_call_expr, $.call_expr), $.grouped_expression)),
        alias($._left_ufcs_arrow, $.operator_arrow_ufcs), field("receiver", $._expression_atom))),
    ),
    call_expr: ($) => prec.left(seq(
      choice($.call_callee, $.call_expr,
        $.grouped_expression, $.fn_lambda_expr, $.number_literal, $.string_literal, $.bool_literal,
        $.literal_annotation, $.ufcs_expr,
        $.variadic_expression, alias($._closed_operator_expression, $.operator_expression)),
      choice($.expression_arguments, $.call_type_arguments),
    )),
    call_callee: ($) => choice(
      alias($._value_identifier_like, $.entity_name_function),
      seq(alias($._identifier_like, $.identifier), $.separator_dot,
        repeat(seq(alias($._expression_name, $.identifier), $.separator_dot)),
        alias($._expression_name, $.entity_name_function)),
    ),

    ufcs_expr: ($) =>
      choice(
        prec.right(
          20,
          seq(
            field("receiver", choice($._expression_atom, alias($._closed_operator_expression, $.operator_expression))),
            alias($._right_ufcs_arrow, $.operator_arrow_ufcs),
            field("callee", $._ufcs_callable),
            optional($._call_args_group),
          ),
        ),
        prec.left(
          20,
          seq(
            field("callee", choice($.call_callee, $.call_expr, $.grouped_expression)),
            alias($._left_ufcs_arrow, $.operator_arrow_ufcs),
            field("receiver", $._expression_atom),
          ),
        ),
      ),

    _ufcs_callable: ($) => choice($.call_callee, $.grouped_ufcs_callable, $.typed_ufcs_callable),
    typed_ufcs_callable: ($) => prec(2, seq(
      choice($.call_callee, $.grouped_ufcs_callable), repeat1($.call_type_arguments),
    )),
    grouped_ufcs_callable: ($) => seq($.bracket_lparen, $._ufcs_callable, $.bracket_rparen),

    _right_ufcs_arrow: ($) => token(prec(2, choice(".>", ".>>"))),
    _left_ufcs_arrow: ($) => token(prec(2, choice(".<", ".<<"))),
    _call_args_group: ($) => $.expression_arguments,

    _declaration_type: ($) => choice(
      // Ordinary grouped types keep their existing node shape; the declaration
      // grouping alternative is needed only when a nominal group occurs inside.
      prec(-1, $._type), $.nominal_group, $.nominal_type_group, $.nominal_type_product,
    ),
    nominal_type_group: ($) => seq(
      $.bracket_lparen, $._declaration_type, $.bracket_rparen,
    ),
    // Prefer type_product when both parses fit. A function in a chain
    // must be grouped, even when another operand declares a type.
    nominal_type_product: ($) => typeChain($, 1,
      choice($._type_atom, $.nominal_group, $.nominal_type_group),
      choice($._type_atom, $.type_product, $.nominal_group, $.nominal_type_group, $.nominal_type_product),
    ),

    keyword_pub: ($) => kw("pub"),
    keyword_fn: ($) => kw("fn"),
    keyword_rec: ($) => kw("rec"),
    keyword_recur: ($) => kw("recur"),
    keyword_equiv: ($) => kw("equiv"),

    _visibility_modifier: ($) => prec.dynamic(3, seq($.keyword_pub, optional(seq($.bracket_lparen, $.module_path, $.bracket_rparen)))),

    _fn_decl_modifiers: ($) =>
      prec(3, choice(
        $._visibility_modifier,
        $.keyword_pure,
        seq($._visibility_modifier, $.keyword_pure),
        seq($.keyword_pure, $._visibility_modifier),
      )),
    fn_decl_head: ($) =>
      prec.dynamic(20, prec.right(
        seq(
          optional($._fn_decl_modifiers),
          $.keyword_fn,
          alias($._identifier_like, $.entity_name_function),
          $.fn_signature,
          optional($._fn_return_type),
        ),
      )),

    equiv_definition: ($) => seq($.equiv_decl_head, $.expression_block),
    literal_definition: ($) => seq(
      optional($._visibility_modifier), $.keyword_literal, $.identifier,
      alias("=", $.operator_builtin),
      choice($.number_literal, $.string_literal, $.bool_literal), $.separator_semicolon,
    ),

    equiv_decl_head: ($) =>
      prec.dynamic(20, prec.right(
        seq(
          optional($.keyword_pub),
          $.keyword_equiv,
          alias($._identifier_like, $.entity_name_function),
          optional($.fn_signature),
          optional($._fn_return_type),
        ),
      )),
    op_decl: ($) =>
      prec.dynamic(50,
        seq(
          optional($._visibility_modifier),
          choice($.keyword_op, $.keyword_op_macro),
          repeat1($._op_pattern_token),
          $.callable_impl_block,
        ),
      ),
    incomplete_op_decl: ($) => prec.dynamic(10, prec.right(seq(choice($.keyword_op, $.keyword_op_macro), repeat1($._op_pattern_token), optional($.separator_dot)))),

    _op_pattern_token: ($) =>
      choice(
        $.comment_doc,
        $.comment_line,
        $.slot,
        $.delayed_slot,
        $.operator_builtin,
        $.operator_arrow_type,
        $._operator_run,
        $.import_pattern_group,
      ),

    callable_impl_block: ($) =>
      semicolonBody($, seq(
        repeat(choice($.comment_doc, $.comment_line)),
        alias(token(prec(3, "impl")), $.keyword_declaration),
        $._callable_value,
        repeat(choice($.comment_doc, $.comment_line)),
      )),

    variadic_decl: ($) =>
      prec.dynamic(50,
        seq(
          optional($._visibility_modifier),
          $.keyword_varop,
          $.variadic_head,
          $.variadic_callable_block,
        ),
      ),
    incomplete_variadic_decl: ($) => prec.dynamic(10, prec.right(seq(
      $.keyword_varop, alias($._malformed_varop_head_open, $.bracket_lbracket),
    ))),

    variadic_callable_block: ($) =>
      semicolonBody($, seq(
        repeat(choice($.comment_doc, $.comment_line)),
        fieldOrders([$._variadic_primary_clause], [$._variadic_finalize_clause], [], $.separator_semicolon),
      )),

    _variadic_primary_clause: ($) =>
      seq(
        alias(
          token(prec(3, choice("foldl", "foldr", "foldl1", "foldr1"))),
          $.keyword_declaration,
        ),
        $._callable_value,
        $._callable_value,
        repeat(choice($.comment_doc, $.comment_line)),
      ),
    _variadic_finalize_clause: ($) =>
      seq(
        alias(token(prec(3, "finalize")), $.keyword_declaration),
        $._optional_callable_value,
        repeat(choice($.comment_doc, $.comment_line)),
      ),

    macro_decl: ($) =>
      prec.dynamic(50,
        seq(
          optional($._visibility_modifier),
          $.keyword_declaration,
          alias($._callable_path_segment, $.entity_name_function),
          $.operator_builtin, // `:`
          $._type,
          $.macro_body,
        ),
      ),

    incomplete_macro_decl: ($) => prec.dynamic(-1, prec.right(seq(
      optional($._visibility_modifier), $.keyword_declaration,
      alias($._callable_path_segment, $.identifier),
      optional(seq(alias(":", $.operator_builtin), optional($._type))),
      choice($._editor_eof, $._editor_declaration_boundary),
    ))),

    macro_body: ($) =>
      semicolonBody($, seq(
        repeat(choice($.comment_doc, $.comment_line)),
        fieldOrders([$.macro_impl_clause], [$.macro_captures_clause], [$.trailing_block_clause], $.separator_semicolon),
        repeat(choice($.comment_doc, $.comment_line)),
      )),

    trailing_block_clause: ($) => seq(
      alias(kw("block"), $.keyword_declaration),
      alias(kw(choice("product", "thunk", "sequence")), $.keyword_declaration),
      optional(field("label", alias($.identifier, $.block_label))),
    ),

    macro_captures_clause: ($) =>
      seq(
        alias(token(prec(3, "captures")), $.keyword_declaration),
        choice(
          $.plain_value_path,
          seq(
            $.bracket_lparen,
            optional(sep1($._capture_value, $.separator_comma)),
            optional($.separator_comma),
            $.bracket_rparen,
          ),
        ),
        repeat(choice($.comment_doc, $.comment_line)),
      ),

    macro_impl_clause: ($) =>
      seq(
        alias(token(prec(3, "impl")), $.keyword_declaration),
        choice(
          $._callable_value,
          seq(
            repeat($._callable_path_comment),
            $.bracket_lparen,
            repeat($._callable_path_comment),
            alias(token(prec(3, "fills")), $.keyword_declaration),
            repeat($._callable_path_comment),
            $.bracket_rparen,
            $._callable_value,
          ),
        ),
      ),

    plain_value_path: ($) =>
      seq(
        alias($._callable_path_segment, $.identifier),
        repeat(seq($.separator_dot, alias($._callable_path_segment, $.identifier))),
      ),

    _capture_value: ($) => choice($.plain_value_path, $.grouped_capture_value),
    grouped_capture_value: ($) => seq($.bracket_lparen, $._capture_value, $.bracket_rparen),
    _callable_value: ($) => choice($.callable_path, $.grouped_callable_value),
    grouped_callable_value: ($) => seq($.bracket_lparen, $._callable_value, $.bracket_rparen),
    _optional_callable_value: ($) => choice($.callable_path, alias($._parenthesized_unit, $.unit_expression), $.grouped_optional_callable_value),
    grouped_optional_callable_value: ($) => seq($.bracket_lparen, $._optional_callable_value, $.bracket_rparen),

    callable_path: ($) =>
      seq(
        repeat($._callable_path_comment),
        repeat(
          seq(
            alias($._callable_path_segment, $.identifier),
            repeat($._callable_path_comment),
            $.separator_dot,
            repeat($._callable_path_comment),
          ),
        ),
        alias($._callable_path_segment, $.entity_name_function),
        repeat($._callable_path_comment),
      ),

    _callable_path_comment: ($) =>
      choice(
        $.comment_doc,
        $.comment_line,
      ),

    _callable_path_segment: ($) => choice($._identifier_like, token(prec(3, "fills"))),
    _fn_return_type: ($) =>
      prec.right(seq($.operator_arrow_type, $._type)),
    fn_signature: ($) =>
      prec.dynamic(30, prec.right(repeat1(choice($.type_param_group, $.value_param_group)))),

    value_param_group: ($) =>
      seq(
        $.bracket_lparen,
        optional(sep1($.value_param_binder, $.separator_comma)),
        $.bracket_rparen,
      ),

    type_param_binder: ($) =>
      seq(
        optional(
          choice(
            alias(token(/\*+/), $.operator_run),
          ),
        ),
        alias($._identifier_like, $.variable_parameter),
      ),

    value_param_binder: ($) => $.binding_pattern,

    _sig_type_token: ($) => $._type,

    separator_semicolon: ($) => ";",
    separator_comma: ($) => ",",
    separator_dot: ($) => ".",
    keyword_declaration: ($) => "macro",
    slot: ($) => choice("___", "__", "_"),
    delayed_slot: ($) => seq($.separator_dot, $.slot),

    comptime_literal: ($) => seq(
      alias("__", $.slot),
      choice(
        alias(token.immediate(choice(".t", ".f")), $.bool_literal),
        alias(token.immediate(seq('"', repeat(choice(/[^"\\\n]/, /\\(?:["\\\/bfnrt]|u[0-9A-Fa-f]{4})/)), '"')), $.string_literal),
      ),
      alias(token.immediate("__"), $.slot),
      $.bracket_lparen, repeat($.separator_comma), $._expression, repeat($.separator_comma), $.bracket_rparen,
    ),
    bool_literal: ($) => seq(alias($.separator_dot, $.bool_prefix), $.bool_value),
    bool_value: ($) => token.immediate(choice("t", "f")),
    number_literal: ($) => choice(token(NUMBER), prec(4, seq($._minus, token.immediate(NUMBER)))),
    // The lexical fallback also retains the native previous-token rule when
    // the surrounding text has no complete expression owner.
    lexical_binary_number: ($) => prec.dynamic(2, prec.left(2, seq(
      choice(alias($._identifier_like, $.identifier), $.number_literal, $.string_literal,
        $.bracket_rparen, $.bracket_rbrace, $.grouped_expression, $.unit_expression,
        alias($._raw_call_expr, $.call_expr), $.body_block, $.bool_literal,
        $.variadic_expression, $.bracket_rbracket, $.lexical_binary_number),
      alias($._minus, $.operator_run), alias(token(NUMBER), $.number_literal),
    ))),
    string_literal: ($) =>
      token(
        seq(
          '"',
          repeat(
            choice(
              /[^"\\\n]/,
              /\\(?:["\\\/bfnrt]|u[0-9A-Fa-f]{4})/,
            ),
          ),
          '"',
        ),
      ),
    comment_line: ($) =>
      token(seq("//", optional(seq(/[ \t\r]/, /[^\n]*/)))),
    bracket_lparen: ($) => "(",
    bracket_rparen: ($) => ")",
    bracket_lbrace: ($) => "{",
    bracket_rbrace: ($) => "}",
    bracket_lbracket: ($) => "[",
    bracket_rbracket: ($) => token(prec(3, "]")),
    _operator_run: ($) => $.operator_run,

    ambiguous_lbracket_star: ($) => seq(
      alias($._varop_star_open, $.star_open_prefix),
      alias(token.immediate(/\*+/), $.kind_annotation),
    ),
    operator_arrow_type: ($) => "->",
    operator_arrow_ufcs: ($) => token(prec(2, choice(".>", ".>>", ".<", ".<<"))),
    operator_builtin: ($) => choice("&", "|", "=", ":", "!"),
    operator_run: ($) => choice($._fixed_run, $._minus, "/"),
    unowned_symbol_run: ($) => $._unowned_bracket_run,
    identifier: ($) => token(choice(
      /[A-Za-z][A-Za-z0-9_]*/,
      /_+[A-Za-z0-9][A-Za-z0-9_]*/,
    )),
  },
});

use super::*;
use std::fmt::Write;
pub(super) const UNIT: &str = "__type_unit__(ct)";
pub(super) const ARROW: &str = "__type_arrow__(ct, __type_unit__(ct), __type_unit__(ct))";
pub(super) const INVOKE: &str =
    "__term_call__(ct, __term_type__(ct, callback), callback, __term_unit__(ct))";
pub(super) const UNIT_TERM: &str = "__term_unit__(ct)";
pub(super) const PAIR_TERM: &str = "__intrinsic_pair__(ct, __term_unit__(ct), __term_unit__(ct))";
pub(super) const PAIR: &str = "__type_product__(ct, __type_unit__(ct), __type_unit__(ct))";
pub(super) const SELECT_BY_VIEW: &str = "__either__(__type_view__(ct, target), .(_u: .) { __term_unit__(ct) }, .(_other) { __term_call__(ct, __term_type__(ct, callback), callback, __term_unit__(ct)) })";
const ID: &str = ".(x) { x }";
const ANNOTATED: &str = ".(x: .) -> . { x }";
const WHOLE: &str = "__type_product__(ct, __type_unit__(ct), __type_arrow__(ct, __type_unit__(ct), __type_unit__(ct)))";
const BOTH: &str = "__type_product__(ct, __type_arrow__(ct, __type_unit__(ct), __type_unit__(ct)), __type_arrow__(ct, __type_unit__(ct), __type_unit__(ct)))";
const PRODUCT: &str = "__type_product__(ct, a, b)";
const INVOKE_LEFT: &str = "__term_call__(ct, __term_type__(ct, left), left, __term_unit__(ct))";
const INVOKE_RIGHT: &str = "__term_call__(ct, __term_type__(ct, right), right, __term_unit__(ct))";
const SIMPLE: &[&str] = &[
    "anchored-identity",
    "discarded-identity-fill",
    "unanchored-identity",
    "strict-observation",
    "synthesized-observation",
    "known-observation",
    "context-observation",
    "unit-selects-constant",
    "arrow-selects-call",
    "ignored-bad-callback",
    "wrong-recipe",
    "self-then-ground",
    "ground-then-self",
    "conflict-forward",
    "conflict-reverse",
    "synthesized",
    "discard-callback",
    "build-pair",
];
const PAIRS: &[&str] = &[
    "sibling",
    "reverse-transcript",
    "reverse-link",
    "whole",
    "separate",
    "known-head",
    "unknown-child",
    "left-child",
    "right-child",
    "unanchored",
    "slot-only",
    "observe-independent",
    "observe-linked",
    "unlinked",
    "producer",
    "outer-header",
    "conflict",
    "same-closed",
];

pub(super) fn declarations(relations: &[&str], recipe: &str, observe: bool) -> String {
    let mut statements = String::new();
    let mut context = "fills".to_string();
    for (i, candidate) in relations.iter().enumerate() {
        let next = format!("fills{i}");
        statements += &format!("let {next} = __fill_result__(ct, {context}, {candidate});\n");
        context = next;
    }
    if observe {
        statements += "let _view = __type_view__(ct, target);\n";
    }
    with_body(&format!("{statements}({recipe}, {context})"))
}

fn with_body(body: &str) -> String {
    format!(
        "mod api;\nimport __comptime__;\nimport __intrinsics__;\npure fn expand(ct: __Comptime__, fills: __Fill_ctx__, target: __Type__, callback: __Checked_term__) -> (__Checked_term__ & __Fill_ctx__) {{\n{body}\n}}\nmacro choose : [T] (. -> T) -> T {{ impl(fills) expand }}\n"
    )
}

fn simple(name: &str, supplied: &[&str]) -> Result<String> {
    let arrow = "(. -> .)";
    let mut callback = "()";
    let mut result = ".";
    let mut call = "choose";
    let mut recipe = INVOKE;
    let mut relations: &[&str] = &[];
    let mut model_body = false;
    match name {
        "anchored-identity"
        | "discarded-identity-fill"
        | "strict-observation"
        | "unanchored-identity" => {
            callback = ID;
            result = arrow;
            model_body = name != "unanchored-identity";
        }
        "synthesized-observation" => model_body = true,
        "known-observation" => {
            model_body = true;
            call = "choose[.]";
        }
        "synthesized" | "context-observation" => {}
        "unit-selects-constant" => {
            callback = "action()";
            recipe = SELECT_BY_VIEW;
            call = "choose[.]";
        }
        "arrow-selects-call" => {
            callback = ID;
            result = arrow;
            recipe = SELECT_BY_VIEW;
            call = "choose[. -> .]";
        }
        "ignored-bad-callback" => {
            callback = ID;
            relations = &[UNIT];
            recipe = UNIT_TERM;
        }
        "wrong-recipe" => {
            callback = ID;
            relations = &[ARROW];
            recipe = UNIT_TERM;
            result = arrow;
        }
        "self-then-ground" => {
            callback = "action()";
            relations = &["target", UNIT];
        }
        "ground-then-self" => {
            callback = "action()";
            relations = &[UNIT, "target"];
        }
        "conflict-forward" => relations = &[UNIT, ARROW],
        "conflict-reverse" => relations = &[ARROW, UNIT],
        "discard-callback" => {
            relations = &[UNIT];
            callback = "action()";
            recipe = UNIT_TERM;
        }
        "build-pair" => {
            relations = &[PAIR];
            callback = "((), ())";
            recipe = PAIR_TERM;
            result = "(. & .)";
        }
        _ => return Err(format!("unknown macro sample {name}").into()),
    }
    let direct = name == "context-observation";
    let decl = match (model_body, supplied) {
        (true, [body]) => with_body(body),
        (false, []) => declarations(relations, recipe, direct),
        _ => return Err(format!("{name}: unexpected implementation columns").into()),
    };
    let app = format!("{call}(.{{ {callback} }})");
    let expr = if direct {
        app
    } else {
        format!("let result = {app}; result")
    };
    Ok(format!(
        "{decl}pub fn witness(action: . -> .) -> {result} {{ {expr} }}\n"
    ))
}

fn pair(name: &str) -> Result<String> {
    const ALIAS: (&str, &str) = ("a", "b");
    const FIX: (&str, &str) = ("b", ARROW);
    const SPLIT: (&str, &str) = ("whole", WHOLE);
    let mut left = ID;
    let mut right = ID;
    let mut observe = "";
    let mut projection = "";
    let relations: &[(&str, &str)] = match name {
        "sibling" => &[ALIAS, FIX],
        "reverse-transcript" => &[FIX, ALIAS],
        "reverse-link" => &[("b", "a"), ("a", ARROW)],
        "whole" => {
            left = "action()";
            &[SPLIT]
        }
        "separate" => {
            left = "action()";
            &[("a", UNIT), FIX]
        }
        "known-head" => {
            left = "action()";
            observe = PRODUCT;
            &[SPLIT]
        }
        "unknown-child" => {
            left = "action()";
            observe = "b";
            &[SPLIT]
        }
        "left-child" | "right-child" => {
            left = "action()";
            projection = if name == "left-child" {
                "__fst__"
            } else {
                "__snd__"
            };
            &[SPLIT]
        }
        "unanchored" | "outer-header" => &[ALIAS],
        "slot-only" => {
            right = ANNOTATED;
            &[ALIAS]
        }
        "observe-independent" => {
            right = ANNOTATED;
            observe = "b";
            &[ALIAS]
        }
        "observe-linked" => {
            right = ANNOTATED;
            observe = "a";
            &[ALIAS]
        }
        "unlinked" => {
            right = ANNOTATED;
            &[]
        }
        "producer" => {
            right = ANNOTATED;
            &[(
                "a",
                "__term_type__(ct, __term_call__(ct, __term_type__(ct, right), right, __term_unit__(ct)))",
            )]
        }
        "conflict" => {
            left = "()";
            &[SPLIT, ALIAS]
        }
        "same-closed" => &[("whole", BOTH), ALIAS],
        _ => return Err(format!("unknown pair {name}").into()),
    };
    let mut code = "mod api;\nimport __comptime__;\nimport __intrinsics__;\n".to_owned();
    let mut call = "combine";
    if !projection.is_empty() {
        code += &format!(
            "pure fn child(ct: __Comptime__, shape: __Type__) -> __Type__ {{\n  __either__(__type_view__(ct, shape), .(_unit) {{ __type_unit__(ct) }}, .(tail) {{\n    __either__(tail, .(_bottom) {{ __type_unit__(ct) }}, .(tail) {{\n      __either__(tail, .(fields) {{ {projection}(fields) }}, .(_other) {{ __type_unit__(ct) }})\n    }})\n  }})\n}}\n"
        );
        call = "combine[.][_]";
        observe = "child(ct, __type_product__(ct, a, b))";
    }
    code += "pure fn build(ct: __Comptime__, fills: __Fill_ctx__, a: __Type__, b: __Type__, left: __Checked_term__, right: __Checked_term__) -> (__Checked_term__ & __Fill_ctx__) {\n";
    let mut context = "fills".to_owned();
    for (i, &(slot, arg)) in relations.iter().enumerate() {
        let op = if slot == "whole" {
            format!("__fill_result__(ct, {context}, {arg})")
        } else {
            format!("__fill__(ct, {context}, {slot}, {arg})")
        };
        context = format!("f{i}");
        writeln!(code, "let {context} = {op};")?;
    }
    if !observe.is_empty() {
        writeln!(code, "let _view = __type_view__(ct, {observe});")?;
    }
    let cb = if name == "outer-header" {
        format!(".(_u: .) -> (. -> .) {{ {right} }}")
    } else {
        format!(".{{ {right} }}")
    };
    let result = if left == ID {
        "(. -> .) & (. -> .)"
    } else {
        ". & (. -> .)"
    };
    writeln!(
        code,
        "(__intrinsic_pair__(ct, {INVOKE_LEFT}, {INVOKE_RIGHT}), {context})\n}}\nmacro combine : [A][B] (. -> A) -> (. -> B) -> (A & B) {{ impl(fills) build }}\npub fn witness(action: . -> .) -> {result} {{ let result = {call}(.{{ {left} }})({cb}); result }}"
    )?;
    Ok(code)
}

pub(super) fn check(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    for (table, cases) in [("macro-examples", SIMPLE), ("macro-pairs", PAIRS)] {
        let data = read(w.table(table))?;
        sample_names(
            data.lines().map(|l| l.split('\t').next().unwrap()),
            cases.iter().copied(),
        )?;
        for line in data.lines() {
            let fields = line.split('\t').collect::<Vec<_>>();
            let &[name, code, predicted, ref extra @ ..] = fields.as_slice() else {
                return Err(format!("bad macro row {line}").into());
            };
            let src = match table {
                "macro-examples" => simple(name, extra)?,
                _ if extra.is_empty() => pair(name)?,
                _ => return Err("unexpected pair implementation".into()),
            };
            let case = program(w, name, &src)?;
            let diag: &[&str] = match code {
                "14" => match name {
                    "discarded-identity-fill" => &["cannot infer type argument `T`"],
                    "unanchored-identity" => &["cannot infer type argument `T`"],
                    "ignored-bad-callback" => &[
                        "src/api.kio:9:62: error[type-error]",
                        "a lambda requires a function type here",
                        "expected type is `.`",
                    ],
                    "conflict-forward" => &["type mismatch", "`. -> .`", "`.`"],
                    "conflict-reverse" => &["type mismatch", "`. -> .`", "`.`"],
                    "unanchored" => &["cannot infer type argument `A`"],
                    "unlinked" => &["cannot infer type argument `A`"],
                    "conflict" => &["type mismatch", "`. -> .`", "`.`"],
                    _ => return Err(format!("missing type error for {name}").into()),
                },
                "15" if name == "wrong-recipe" => &[
                    "error[macro-error]",
                    "Macro `api.choose` produced `.`",
                    "Its declaration requires `. -> .`",
                ],
                "15" => &["__type_view__", "inspected unresolved type information"],
                "0" => &[],
                _ => return Err(format!("unexpected status {code}").into()),
            };
            observe(bins.full, &case, BUILD, code.parse()?, "", diag)?;
            if code != "0" {
                continue;
            }
            let out = case.join("out/prime");
            observe(bins.prime, &out, CHECK, 0, "", &[])?;
            let actual = read(out.join("src/api.kio"))?;
            let claim = |term: &str| {
                format!(
                    "{actual}\nequiv same_result(action: . -> .) {{ witness(action); {term} }}\n"
                )
            };
            bins.residual(&out, &claim(predicted), 0, PASS)?;
            if name == "self-then-ground" {
                bins.residual(&out, &claim("()"), 50, FAIL)?;
            }
        }
        println!(
            "{table}: {} verdicts and accepted residuals matched",
            cases.len()
        );
    }
    Ok(())
}

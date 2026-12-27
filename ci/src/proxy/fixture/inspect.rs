mod go;
mod java;

use fancy_regex::{Captures, Regex};
use std::fs;

pub(super) fn run(args: &[String]) -> Result<(), String> {
    let [operation, inputs @ ..] = args else {
        return Err("inspect requires an operation and its inputs".into());
    };
    match (operation.as_str(), inputs) {
        ("go-boolean-control", [source]) => go::boolean_control(&read_text(source)?),
        ("go-build-failures", [log, diagnostic_file, expectations @ ..]) => {
            go::build_failures(log, &read_text(log)?, diagnostic_file, expectations)
        }
        ("go-generic-sum-payloads", [documentation]) => {
            go::generic_sum_payloads(&read_text(documentation)?)
        }
        ("go-written-row-signatures", [documentation]) => {
            go::written_row_signatures(&read_text(documentation)?)
        }
        ("haskell-boolean-control", [source]) => haskell_boolean_control(&read_text(source)?),
        (
            "java-bounded-callback-interfaces",
            [shapes, host, package, source, client, namespace],
        ) => java::bounded_callbacks(shapes, host, package, source, client, namespace),
        ("java-classfile-budget", [classes]) => java::classfile_budget(classes),
        ("java-classfile-identities", [classes]) => java::classfile_identities(classes),
        ("ts-named-product-representations", [declarations]) => {
            ts_named_product_representations(&read_text(declarations)?)
        }
        _ => Err(format!(
            "unknown inspect operation or invalid arguments: {operation}"
        )),
    }
}

fn read_text(path: &str) -> Result<String, String> {
    let text = fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
    if text.contains('\r') {
        Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Ok(text)
    }
}

fn require(condition: bool, message: impl Into<String>) -> Result<(), String> {
    if condition {
        Ok(())
    } else {
        Err(message.into())
    }
}

fn regex(pattern: &str) -> Result<Regex, String> {
    Regex::new(pattern).map_err(|error| format!("{pattern:?}: {error}"))
}

fn matches(pattern: &str, text: &str) -> Result<bool, String> {
    regex(pattern)?
        .is_match(text)
        .map_err(|error| error.to_string())
}

fn captures<'a>(pattern: &str, text: &'a str) -> Result<Option<Captures<'a, str>>, String> {
    regex(pattern)?
        .captures(text)
        .map_err(|error| error.to_string())
}

fn haskell_boolean_control(source: &str) -> Result<(), String> {
    let body = |name: &str| {
        let marker = format!("-- Module fn `{name}`");
        let mut subjects = source.split(&marker).skip(1);
        let tail = subjects
            .next()
            .ok_or_else(|| format!("{name}: missing subject"))?;
        require(
            subjects.next().is_none(),
            format!("{name}: ambiguous subject"),
        )?;
        // The marker, native signature and definition are consecutive.
        // A later function can have the same operators and parameters.
        let mut lines = tail.lines().skip(1);
        let native = lines
            .next()
            .and_then(|signature| signature.split_once(" :: "))
            .map(|(symbol, _)| symbol)
            .filter(|symbol| {
                !symbol.is_empty()
                    && !symbol.starts_with("--")
                    && !symbol.contains(char::is_whitespace)
            })
            .ok_or_else(|| format!("{name}: function signature absent"))?;
        lines
            .next()
            .and_then(|line| line.strip_prefix(native))
            .filter(|line| line.starts_with(" _pkg ") && line.contains(" = "))
            .ok_or_else(|| format!("{name}: function definition absent"))
    };

    for name in ["inline_calls", "inline_blocks", "inline_operators"] {
        let code = body(name)?;
        require(
            code.contains(" && ") && code.contains(" || "),
            format!("{name}: native Boolean operators absent"),
        )?;
        require(
            !code.contains('\\'),
            format!("{name}: inline branch lambda survived"),
        )?;
    }
    require(
        matches(r"\bnot\s*\(", body("not")?)?,
        "ordinary library NOT did not recover",
    )?;
    require(
        body("inline_effect")?.contains("if "),
        "effectful RHS needs native branch selection",
    )?;
    require(
        body("opaque")?.contains("if "),
        "opaque callback must remain conditional",
    )?;
    let staged = body("staged")?;
    let position = |operand: &str| {
        staged
            .find(operand)
            .ok_or_else(|| format!("staged: missing {operand:?}"))
    };
    let (condition, factory, dispatch) = (
        position("condition")?,
        position("factory")?,
        position("if ")?,
    );
    require(
        condition < factory && factory < dispatch,
        "strict factory staging changed",
    )
}

fn ts_named_product_representations(declarations: &str) -> Result<(), String> {
    let operations = |name: &str| {
        let (_, tail) = declarations
            .split_once(&format!("    {name}: {{"))
            .ok_or_else(|| format!("{name}: operation block absent"))?;
        Ok::<_, String>(tail.split_once("\n    };").map_or(tail, |(body, _)| body))
    };
    for (name, representation) in [
        (
            "HostContact",
            r#"NamedRowsApply<B["contacts"]["Box"], readonly [Contact]>"#,
        ),
        ("BoxedContact", r#"HostContact<B>["_1"]"#),
        (
            "AddressBook",
            "readonly entry: Contact; readonly tagged: Contact",
        ),
        ("CopiesRow", "readonly copies: PairData<T>"),
        ("Archive", "readonly packed: PackedValue<B>"),
        ("Packet", r#"readonly packed: Packet<B>["_1"]"#),
    ] {
        let count = operations(name)?.matches(representation).count();
        require(
            count == 2,
            format!("{name}: expected two uses of {representation:?}, found {count}"),
        )?;
    }
    let permissions = operations("Permissions")?;
    for field in [
        r#"readonly token: Permissions<B>["_0"]; readonly readable: string"#,
        r#"readonly token: string; readonly readable: Permissions<B>["_1"]"#,
    ] {
        require(
            permissions.contains(field),
            format!("Permissions: missing {field:?}"),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::haskell_boolean_control;

    #[test]
    fn haskell_boolean_check_uses_only_the_declared_body() {
        let mut source = String::new();
        for (name, body) in [
            ("inline_calls", "x && y || z"),
            ("inline_blocks", "x && y || z"),
            ("inline_operators", "x && y || z"),
            ("not", "not (x)"),
            ("inline_effect", "if x then y else z"),
            ("opaque", "if x then y else z"),
            (
                "staged",
                "let x = condition y; z = factory x in if x then y else z",
            ),
        ] {
            source.push_str(&format!(
                "-- Module fn `{name}` in `sample`\n{name} :: Bool\n{name} _pkg = {body}\n"
            ));
        }
        haskell_boolean_control(&source).unwrap();
        let body = "inline_calls :: Bool\ninline_calls _pkg = x && y || z\n";
        for replacement in [
            "inline_calls :: Bool\n",
            "inline_calls :: Bool\nanother _pkg = x && y || z\n",
            "-- inline_calls :: Bool\n-- inline_calls _pkg = x && y || z\n",
        ] {
            let error = haskell_boolean_control(&source.replace(body, replacement)).unwrap_err();
            assert!(error.contains("inline_calls"), "{error}");
        }
    }
}

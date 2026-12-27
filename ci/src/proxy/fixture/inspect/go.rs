use super::{captures, matches, regex, require};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn boolean_control(source: &str) -> Result<(), String> {
    for name in [
        "inline_calls",
        "inline_blocks",
        "inline_operators",
        "inline_effect",
    ] {
        let code = body(source, name)?;
        require(
            !matches(r"\bfunc\s*\([^)]*\)[^\n{}]*\{", code)?,
            format!("{name}: inline branch closure survived"),
        )?;
        require(
            code.contains("if ") || code.contains(" && "),
            format!("{name}: native control absent"),
        )?;
    }
    require(
        body(source, "inline_effect")?.contains("if "),
        "effectful RHS needs branch-local statements",
    )?;
    require(
        matches(r"right[^\n]*\(\)", body(source, "opaque")?)?,
        "opaque callback invocation disappeared",
    )?;
    let staged = body(source, "staged")?;
    let dispatch = staged.find("if ").ok_or("staged: native dispatch absent")?;
    let condition = host_call(staged, "Condition")?;
    let factory = host_call(staged, "Factory")?;
    require(
        condition < factory && factory < dispatch,
        "operand factories moved across dispatch",
    )
}

fn body<'a>(source: &'a str, name: &str) -> Result<&'a str, String> {
    let declaration = regex(&format!(
        r"(?m)^func \(pkg [^\n]+\) (\w+_{})\([^\n]*\) any \{{\n",
        fancy_regex::escape(name),
    ))?;
    let mut subjects = declaration.find_iter(source);
    let subject = subjects
        .next()
        .transpose()
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("{name}: missing subject"))?;
    require(
        subjects
            .next()
            .transpose()
            .map_err(|error| error.to_string())?
            .is_none(),
        format!("{name}: ambiguous subject"),
    )?;
    source[subject.end()..]
        .split_once("\n}\n")
        .map(|(body, _)| body)
        .ok_or_else(|| format!("{name}: missing end of body"))
}

fn host_call(staged: &str, name: &str) -> Result<usize, String> {
    let binding = captures(
        &format!(r"(\w+) = pkg\.host\.{}\b", fancy_regex::escape(name)),
        staged,
    )?
    .ok_or_else(|| format!("{name}: host operand absent"))?;
    let binding_end = binding.get(0).unwrap().end();
    let invocation = regex(&format!(r"\b{}\(", fancy_regex::escape(&binding[1])))?
        .find(&staged[binding_end..])
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("{name}: host operand not invoked"))?;
    Ok(binding_end + invocation.start())
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct BuildEvent {
    import_path: String,
    action: String,
    output: Option<String>,
}

pub(super) fn build_failures(
    log: &str,
    events: &str,
    diagnostic_file: &str,
    expectations: &[String],
) -> Result<(), String> {
    let (probes, remainder) = expectations.as_chunks::<2>();
    require(
        !probes.is_empty() && remainder.is_empty(),
        "Go build failure expectations require pairs of import paths and diagnostic patterns",
    )?;

    let mut failures = BTreeSet::new();
    let mut output = BTreeMap::<String, String>::new();
    for (index, line) in events.lines().enumerate() {
        let event: BuildEvent =
            serde_json::from_str(line).map_err(|error| format!("{log}:{}: {error}", index + 1))?;
        match event.action.as_str() {
            "build-fail" => {
                failures.insert(event.import_path);
            }
            "build-output" => output.entry(event.import_path).or_default().push_str(
                &event
                    .output
                    .ok_or_else(|| format!("{log}:{}: build-output lacks Output", index + 1))?,
            ),
            _ => {}
        }
    }
    for [package, pattern] in probes {
        require(
            failures.remove(package.as_str()),
            format!("expected a compile failure for {package}"),
        )?;
        let text = output.get(package.as_str()).map_or("", String::as_str);
        let diagnostic = regex(pattern)?;
        let mut found = false;
        for line in text.lines().filter(|line| line.contains(diagnostic_file)) {
            if diagnostic
                .is_match(line)
                .map_err(|error| error.to_string())?
            {
                found = true;
                break;
            }
        }
        require(
            found,
            format!("{package}: expected {pattern:?} in {diagnostic_file} diagnostics\n{text}"),
        )?;
    }
    if !failures.is_empty() {
        let mut message = format!(
            "unexpected failed packages: {}",
            failures
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", "),
        );
        for package in failures {
            if let Some(text) = output.get(&package) {
                message.push('\n');
                message.push_str(text);
            }
        }
        return Err(message);
    }
    Ok(())
}

pub(super) fn generic_sum_payloads(documentation: &str) -> Result<(), String> {
    for (constructor, template) in [
        ("NewReplyPair", "Pair[{i}, {t}]"),
        ("NewNestedPair", "Pair[{i}, Product[{t}, {t}]]"),
        (
            "NewCapturedPair",
            "Pair[{i}, func() func({t}) func(Value) {t}]",
        ),
        ("NewPhantomMarked", "Marked[Unit, {i}, {t}]"),
        ("NewPassResultPair", "Pair[{i}, Prepared[{t}]]"),
    ] {
        let declaration = captures(
            &format!(
                r"(?m)^func {constructor}\[(\w+) [^,]+, (\w+) [^\]]+\]\(value (.+)\) \w+\[[^\]]+\]$"
            ),
            documentation,
        )?
        .ok_or_else(|| format!("{constructor}: missing constructor signature"))?;
        let expected = template
            .replace("{t}", &declaration[1])
            .replace("{i}", &declaration[2]);
        let payload = &declaration[3];
        require(
            payload == expected,
            format!("{constructor} takes {payload}; expected {expected}"),
        )?;
    }
    println!("ok");
    Ok(())
}

pub(super) fn written_row_signatures(documentation: &str) -> Result<(), String> {
    for signature in [
        "EchoChoice(value Choice[Text]) Choice[Text]",
        "EchoRecord(value Record[Text]) Record[Text]",
        "Lookup(value Record[Text]) Choice[Text]",
        "Boxed(value Box[Record[Text]]) Box[Record[Text]]",
        "Envelope(value Envelope[Text]) Envelope[Text]",
        "Generic[A any](value Pair[Text, A]) Pair[Text, A]",
        "Anonymous(value AnonymousValue[Text]) AnonymousResult[Text]",
    ] {
        require(
            documentation.contains(signature),
            format!("missing signature {signature}"),
        )?;
    }
    let callback = "func(Record[Text]) Choice[Text]";
    if !documentation.contains(&format!("Callback(value {callback})")) {
        let signature = captures(r"\bCallback\(value (\w+)\[Text\]\)", documentation)?
            .ok_or("missing Callback signature")?;
        let alias = format!("type {}[Text any] = {callback}", &signature[1]);
        require(
            documentation.contains(&alias),
            format!("missing callback alias {alias}"),
        )?;
    }

    let redundant_prefixes = [
        "EchoChoiceValue",
        "EchoChoiceResult",
        "EchoRecordValue",
        "EchoRecordResult",
        "LookupValue",
        "LookupResult",
        "EnvelopeValue",
        "EnvelopeResult",
        "BoxedValue",
        "BoxedResult",
        "CallbackValueCallbackArg0",
        "CallbackValueCallbackResult",
    ];
    for (pattern, permits_index_aliases) in
        [(r"(?m)^type (\w+)", true), (r"(?m)^func New(\w+)", false)]
    {
        for matched in regex(pattern)?.captures_iter(documentation) {
            let matched = matched.map_err(|error| error.to_string())?;
            let name = &matched[1];
            // Index aliases preserve the exact Kio type even when the value has a written name.
            if permits_index_aliases && name.ends_with("Index") {
                continue;
            }
            require(
                !redundant_prefixes
                    .iter()
                    .any(|&prefix| name.starts_with(prefix)),
                format!("redundant value alias or constructor {name}"),
            )?;
        }
    }
    for name in [
        "NewChoiceRecord",
        "NewAnonymousValueRecord",
        "NewAnonymousResultRecord",
    ] {
        require(
            documentation.contains(&format!("func {name}[")),
            format!("missing constructor {name}"),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::build_failures;

    const EVENTS: &str = concat!(
        r#"{"ImportPath":"example/probe","Action":"build-output","Output":"negative.go:1: cannot "}"#,
        "\n",
        r#"{"ImportPath":"example/probe","Action":"build-output","Output":"use argument\n"}"#,
        "\n",
        r#"{"ImportPath":"example/probe","Action":"build-fail"}"#,
        "\n",
    );

    fn verify(events: &str) -> Result<(), String> {
        build_failures(
            "build log",
            events,
            "negative.go:",
            &["example/probe".into(), "cannot use argument".into()],
        )
    }

    #[test]
    fn go_build_failure_requires_the_expected_package_and_diagnostic() {
        assert_eq!(verify(EVENTS), Ok(()));
        let missing_failure = EVENTS.lines().take(2).collect::<Vec<_>>().join("\n");
        assert_eq!(
            verify(&missing_failure),
            Err("expected a compile failure for example/probe".into()),
        );
        for event_log in [
            EVENTS.replace("negative.go:", "main.go:"),
            EVENTS.replace("use argument", "convert argument"),
            EVENTS.replace("cannot ", r#"other error\ncannot "#),
        ] {
            assert!(
                verify(&event_log)
                    .unwrap_err()
                    .contains("expected \"cannot use argument\"")
            );
        }
    }

    #[test]
    fn go_build_failure_rejects_unexpected_failed_packages() {
        assert!(
            verify(&format!(
                "{EVENTS}{{\"ImportPath\":\"example/control\",\"Action\":\"build-fail\"}}\n"
            ))
            .unwrap_err()
            .contains("unexpected failed packages: example/control")
        );
    }
}

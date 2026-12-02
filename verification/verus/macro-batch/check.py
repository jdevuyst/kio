"""Verify the decisions and index updates of the deferred macro batch loop."""
from pathlib import Path
import subprocess
import sys
import tempfile

SUBJECT = Path(__file__).resolve().parent
REPO = SUBJECT.parents[2]
TYPER = REPO / "kio-rs/src/pass/typecheck_full.rs"


def once(text, old, new):
    if text.count(old) != 1:
        raise ValueError(f"review macro batch source change at {old!r}")
    return text.replace(old, new)


def section(text, start, end):
    if text.count(start) != 1 or text.count(end) != 1:
        raise ValueError(f"review macro batch source boundary at {start!r}")
    return text.split(start, 1)[1].split(end, 1)[0]


def check_consumers(function):
    # These are reviewed library/consumer premises, outside the index proof.
    # Exclude timing code; retain both computation orderings and error handling.
    compact = " ".join(function.split())
    empty = ("let mut unique_by_key = HashMap::new(); let mut unique = Vec::new(); "
             "let mut obligation_unique_indices = Vec::with_capacity(obligations.len());")
    compute = (".map(|(ob_index, key)| { Some(compute_user_macro_deferred_template( "
               "&obligations[*ob_index], key.clone(), env, elaborations, memo, )) }) .collect()")
    # The third replay iterator has one entry for each input, even when that
    # caller has no successful scheduled template to validate.
    validations = ("let validations: Vec<_> = obligations .iter() .zip(&obligation_unique_indices) "
                   ".map(|(ob, unique_index)| match unique_index { "
                   "Some(index) => match computed[*index] .as_ref() "
                   '.expect("unique macro template result missing") { '
                   "Ok(Ok(template)) => Some(validate_user_macro_template_result( "
                   "template, ob, env, elaborations, )), _ => None, }, "
                   "None => None, }) .collect();")
    replay = ("for ((ob, unique_index), validation) in obligations .into_iter() "
              ".zip(obligation_unique_indices) .zip(validations) "
              "{ let template = match (ob.precomputed_template.as_ref(), unique_index)")
    fault = ('Err(_) => { return Err(computed[unique_index] .take() '
             '.expect("unique macro template result missing") .expect_err("checked error arm above")); }')
    for snippet in (empty, "unique .iter() " + compute,
                    "crate::maybe_par_iter!(&unique) " + compute, validations, replay,
                    "(None, Some(unique_index)) => match computed[unique_index] .as_ref()",
                    fault, "if let Some(validation) = validation { validation?; } "
                           "let elaborated = user_macro_template_to_elaboration("):
        if compact.count(snippet) != 1:
            raise ValueError(f"review macro batch source correspondence at {snippet!r}")


def loop_body(source):
    function = section(source, "    fn discharge_user_macro_batch(",
                       "        if let Some(replay_loop_start)")
    check_consumers(function)
    return section(function, "        for (ob_index, ob) in obligations.iter().enumerate() {\n",
                   "        }\n        if let Some(key_start)").strip()


def project(body):
    # The prefix proof receives one obligation. Model the early continue with
    # an else, keeping its output entry and excluding all key/index processing.
    body = once(body, "ob.precomputed_template.is_some()", "ob.precomputed")
    body = once(body, "continue;\n            }", "} else {") + "\n}"
    body = once(body, "user_macro_template_memo_key(ob, env)", "ob.key")
    body = once(body, "unique_by_key.get_key_value(&key)", "get(unique_by_key, key)")
    body = once(body, "Some((stored, &index))", "Some((stored, index))")
    body = body.replace("key.reuse_matches(stored)", "guard(key, stored)")
    body = once(body, "unique_by_key.insert(key.clone(), index);",
                "unique_by_key = insert(unique_by_key, key, index);")
    body = body.replace("let index = unique.len();", "let index = unique.len() as int;")
    for vector in ("unique", "obligation_unique_indices"):
        body = body.replace(f"{vector}.push(", f"{vector} = {vector}.push(")
    return body


def verify(verus, template, root, name, body, valid):
    path = root / (name + ".rs")
    path.write_text(once(template, "INSERT_PRODUCTION_STEP", project(body)))
    run = subprocess.run([verus, "--triggers-mode", "silent", str(path)],
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    if valid:
        if run.returncode or " verified, 0 errors" not in run.stdout:
            raise SystemExit(f"{name}: proof failed\n{run.stdout}")
        summary = next(line for line in run.stdout.splitlines()
                       if line.startswith("verification results::"))
        print(f"{name}: {summary}")
    else:
        failed_obligation = any(text in run.stdout for text in
                                ("postcondition not satisfied", "assertion failed"))
        if run.returncode == 0 or not failed_obligation:
            raise SystemExit(f"{name}: expected a failed proof obligation\n{run.stdout}")
        print(f"{name}: rejected at proof obligation")


def main():
    verus, = sys.argv[1:]
    body = loop_body(TYPER.read_text())
    template = (SUBJECT / "plan.rs").read_text()
    with tempfile.TemporaryDirectory(prefix="kio-macro-batch-") as directory:
        root = Path(directory)
        verify(verus, template, root, "production", body, True)
        for name, old, new in (
            ("omit_guard", "if key.reuse_matches(stored)", "if true"),
            ("stale_index", "=> index,", "=> 0,"),
            ("replace_representative", "if existing.is_none()", "if true"),
            ("drop_precomputed", "obligation_unique_indices.push(None);", ""),
        ):
            verify(verus, template, root, name, once(body, old, new), False)


if __name__ == "__main__":
    main()

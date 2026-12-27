//! Identify stage factories by interface, independently of their assigned
//! names, plan indices and registration order.
use super::*;

fn java_stages(text: &str, java: &Serialized, signatures: &BTreeMap<String, usize>) -> Result {
    let stage = |params: &str, result: &str| -> Result<&str> {
        let [tag] = one(
            text,
            &format!(
                r"^  interface KioStage_(\w+){} \{{\n    public <KioType> {} advance\(\);",
                escape(params),
                escape(result)
            ),
        )?;
        Ok(tag)
    };
    let simple = stage("", "Shapes.Fn1<KioType, KioType>")?;
    let nested = stage(
        "<KioCaptured_0, KioCaptured_1>",
        "Shapes.Fn1<Shapes.Product<KioCaptured_0, KioType>, KioCaptured_1>",
    )?;
    let outer = stage("", &format!("Shapes.KioStage_{nested}<KioType, KioType>"))?;
    for tag in [simple, nested, outer] {
        let suffix = if tag == nested {
            "<java.lang.Object, java.lang.Object>"
        } else {
            ""
        };
        let carrier = format!("KioStage_{tag}{suffix}");
        let [factory] = one(
            text,
            &format!(
                r"^  private static final class Factory_{tag} implements KioRuntime\.StageFactory \{{\n((?:    .*\n)+)  \}}"
            ),
        )?;
        require(
            factory.contains(&format!("return new {carrier}() {{"))
                && factory.contains(&format!(
                    "return (({carrier}) value).<java.lang.Object>advance();"
                )),
            tag,
        )?;
    }
    require(
        java.functions.keys().eq(signatures.keys()),
        "unexpected stage declarations",
    )?;
    let mut expected = BTreeMap::new();
    for (name, arity) in signatures {
        let i = number(&java.functions[name]["value_plan"])?;
        let plan = java.plans.get(i).ok_or("Java stage plan")?;
        let mut node = number(&plan["root"])?;
        let uses = array(&plan["uses"])?;
        let tags = if *arity == 1 {
            &[simple][..]
        } else {
            &[outer, nested][..]
        };
        for (binder, &tag) in tags.iter().enumerate() {
            let step = uses.get(node).ok_or("Java stage edge")?;
            require(
                step["kind"] == "forall" && step["binder"] == binder,
                "Java stage binder",
            )?;
            require(
                *expected.entry((i, node)).or_insert(tag) == tag,
                "inconsistent shared stage",
            )?;
            node = number(&step["result"])?;
        }
        require(
            uses.get(node).is_some_and(|s| s["kind"] == "function"),
            "missing Java value stage",
        )?;
    }
    let [calls] = one(
        text,
        r"var stages = new java\.util\.HashMap.*;\n((?:    .*\n)+?)    return java\.util\.Map\.copyOf\(stages\);",
    )?;
    for call in calls.lines() {
        let [block] = one(call, r"^    registerStages(\d+)\(stages\);$")?;
        let [rows] = one(
            text,
            &format!(
                r"^  private static void registerStages{block}\(.*\) \{{\n((?:    .*\n)+)  \}}"
            ),
        )?;
        for row in rows.lines() {
            let [i, j, tag] = one(
                row,
                r"^    stages\.put\(KioRuntime\.stageKey\((\d+), (\d+)\), Factory_(\w+)\.INSTANCE\);$",
            )?;
            require(
                expected.remove(&(decimal(i)?, decimal(j)?)) == Some(tag),
                row,
            )?;
        }
    }
    require(expected.is_empty(), "missing Java stage registrations")
}

pub(in super::super) fn check_java_stages(w: &Workspace<'_>, bin: &Path) -> Result {
    // Cross a 128-entry registration block and exercise shared factories.
    let dir = w.build.join("java-stages");
    fs::create_dir(&dir)?;
    fs::create_dir(dir.join("src"))?;
    let mut program = "mod api;\npub fn alias[A0](x: A0) -> A0 { x }\n".to_owned();
    let mut signatures = BTreeMap::from([("alias".to_owned(), 1)]);
    for i in 0..132 {
        program += &format!("pub fn keep{i}[A{i}](x: A{i}) -> A{i} {{ x }}\n");
        signatures.insert(format!("keep{i}"), 1);
        if i % 9 == 0 {
            program += &format!("pub fn other{i}[A{i}][B](x: A{i}, _y: B) -> A{i} {{ x }}\n");
            signatures.insert(format!("other{i}"), 2);
        }
    }
    fs::write(dir.join("src/api.kio"), program)?;
    fs::write(
        dir.join("probe.pkg.kio"),
        "pkg probe; build { target java { out \"out/\"; }; } bridge { api; }\n",
    )?;
    success(
        Command::new(bin)
            .args(["build", "--no-cache"])
            .current_dir(&dir),
    )?;
    let root = dir.join("out/src/main/java/probe");
    let java = java_ir(
        w,
        &read(root.join("Probe.java"))?,
        &read(root.join("KioRuntime.java"))?,
    )?;
    require(
        java.functions["alias"]["value_plan"] == java.functions["keep0"]["value_plan"],
        "expected shared Java body plan",
    )?;
    let text = read(root.join("Shapes.java"))?;
    java_stages(&text, &java, &signatures)?;
    let octal = text.replacen("KioRuntime.stageKey(10, ", "KioRuntime.stageKey(010, ", 1);
    require(octal != text, "missing Java stage 10")?;
    require(
        java_stages(&octal, &java, &signatures).is_err(),
        "accepted octal Java stage key",
    )?;
    let mut rows = text
        .split_inclusive('\n')
        .filter(|line| line.contains("stages.put("));
    let first = rows.next().ok_or("no stage registrations")?;
    let (key, value) = split(first, ", Factory_")?;
    let other = rows
        .find(|line| !line.ends_with(value))
        .ok_or("missing alternate stage")?;
    let wrong = format!("{key}, Factory_{}", split(other, ", Factory_")?.1);
    for replacement in ["", &wrong, other] {
        let bad = once(&text, first, replacement)?;
        require(
            java_stages(&bad, &java, &signatures).is_err(),
            "accepted missing, misdirected or repeated Java stage",
        )?;
    }
    println!(
        "Checked Java stage factories for {} exports and {} plans.",
        signatures.len(),
        java.plans.len()
    );
    Ok(())
}

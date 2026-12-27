//! Check both the serialized layout and the callee for each wrapper.
use super::*;
use std::fmt::Write;

struct Site {
    module: &'static str,
    arity: usize,
    owner: Vec<&'static str>,
}

type Sites = BTreeMap<String, Site>;

fn plan(uses: Vec<Value>) -> Value {
    json!({"binders":[],"uses":uses,"root":uses.len()-1})
}

fn verify(checks: &Value, expected: &Sites) -> Result {
    let sites = checks["sites"].as_object().ok_or("missing sites")?;
    let payloads = checks["payloads"].as_object().ok_or("missing payloads")?;
    if checks["hosts"] != json!({}) || sites.len() != expected.len() || payloads.len() != 4 {
        return Err("unexpected hosts, payloads or sites".into());
    }
    for (key, site) in expected {
        let Site {
            module,
            arity,
            owner,
        } = site;
        let arity = *arity;
        let projector = owner[0] == "projector";
        let slots = if projector {
            vec![0]
        } else {
            (0..arity).collect()
        };
        let units = vec![json!({"kind":"unit"}); arity];
        let mut uses = units.clone();
        if owner.len() == 3 {
            let name = owner[1];
            let frame = format!("M1_C{}_{module}N{}_{name}", module.len(), name.len());
            let nominal =
                json!({"kind":"nominal","name":{"frame":frame,"module":[module],"name":name}});
            let payload = payloads
                .get(&frame)
                .ok_or_else(|| format!("missing payload {frame}"))?;
            let shell = payload["plan"]["uses"][arity]["shell"]["name"]
                .as_str()
                .filter(|n| !n.is_empty())
                .ok_or("missing product shell")?;
            let keys = (0..arity).map(|i| format!("_{i}")).collect::<Vec<_>>();
            let product = |start: usize| json!({"kind":"product","args":(start..start+arity).collect::<Vec<_>>(),"shell":{"kind":"product","name":shell,"keys":keys}});
            let mut body = units;
            body.push(product(0));
            if *payload != json!({"binders":[],"plan":plan(body),"root":arity}) {
                return Err(format!("wrong nominal payload {frame}").into());
            }
            if projector {
                uses.insert(0, nominal);
                uses.push(product(1));
            } else {
                uses.push(nominal);
            }
        } else {
            uses.push(json!({"kind":"unit"}));
        }
        let result = uses.len() - 1;
        uses.push(json!({"kind":"function","slots":slots,"result":result}));
        let label = format!("{module}.{}", owner[1..].join("."));
        if sites.get(key)
            != Some(&json!({"domains":[slots],"result":result,"label":label,"plan":plan(uses)}))
        {
            return Err(format!("incorrect layout for {key}").into());
        }
    }
    Ok(())
}

fn check_plan(checks: &Value, expected: &Sites) -> Result {
    verify(checks, expected)?;
    for table in ["payloads", "sites"] {
        let mut damaged = checks.clone();
        let entry = damaged[table]
            .as_object_mut()
            .and_then(|v| v.values_mut().next())
            .ok_or("empty plan")?;
        let root = if table == "payloads" {
            entry
        } else {
            &mut entry["plan"]
        };
        root["root"] = json!(-1);
        if verify(&damaged, expected).is_ok() {
            return Err(format!("accepted a negative root in {table}").into());
        }
    }
    Ok(())
}

fn wrappers(source: &str, expected: &Sites) -> Result {
    if source.matches("__kioCheck(").count() != expected.len() {
        return Err("wrong checked wrapper count".into());
    }
    for (key, site) in expected {
        let module = site.module;
        let check = format!("__kioCheck({}, ", serde_json::to_string(key)?);
        let wrapper = if site.owner[0] == "host" {
            let matched = unique(
                source,
                &format!(r#"const (__kioProvider\d+) = __kioHostOwner\(host, "{module}"\);"#),
            )?;
            let provider = &matched[1];
            format!(
                "Object.freeze({{ touch: {check}__kioHostItem({provider}, \"touch\", \"{module}.touch\"))"
            )
        } else {
            let callee = format!("{}.{}", module.to_uppercase(), site.owner[1..].join("."));
            let matched = unique(
                source,
                &format!(
                    r"function (\w+)\(\w+\) \{{ return \({}\)\(\w+\); \}}",
                    callee.replace('.', r"\.")
                ),
            )?;
            let name = &matched[1];
            format!("{name} = {check}{name});")
        };
        if !source.contains(&wrapper) {
            return Err(format!("wrong callee for {key}").into());
        }
    }
    Ok(())
}

pub(super) fn check(w: &Workspace<'_>, bins: &Compilers<'_>) -> Result {
    let dir = w.build.join("boundary-sites");
    fs::create_dir(&dir)?;
    fs::create_dir(dir.join("src"))?;
    fs::write(
        dir.join("probe.pkg.kio"),
        r#"pkg probe;
build {
  cache ();
  target js { out "out/js/"; baseline es2020; runtime_checks host_boundary; };
  target ts { out "out/ts/"; baseline v5_0; runtime_checks host_boundary; };
  target python { out "out/python/"; baseline v3_10; runtime_checks host_boundary; };
}
bridge { api; peer; }
"#,
    )?;
    let mut sites = Sites::new();
    for (module, arity) in [("api", 2), ("peer", 3)] {
        let domain = vec!["."; arity].join(" & ");
        let mut source = format!(
            "mod {module};\nhost fn touch(x: {domain}) -> .;\npub fn see(x: {domain}) -> . {{ touch(x) }}\n"
        );
        let mut owners = vec![vec!["host", "touch"], vec!["export", "see"]];
        for name in ["Other", "Visible"] {
            writeln!(
                source,
                "pub type {{ {name}: {domain} {{ pub mk; pub get }} }}"
            )?;
            owners.push(vec!["constructor", name, "mk"]);
            owners.push(vec!["projector", name, "get"]);
        }
        fs::write(dir.join(format!("src/{module}.kio")), source)?;
        for owner in owners {
            sites.insert(
                json!([[module], owner]).to_string(),
                Site {
                    module,
                    arity,
                    owner,
                },
            );
        }
    }
    success(Command::new(bins.full).arg("build").current_dir(&dir))?;
    for target in ["js", "ts"] {
        let script = read(dir.join(format!("out/{target}/probe.js")))?;
        let tail = split(&script, "const __kioCheck = __kioHostChecks(")?.1;
        let checks = serde_json::Deserializer::from_str(tail)
            .into_iter::<Value>()
            .next()
            .ok_or("missing host checks")??;
        check_plan(&checks, &sites)?;
        wrappers(&script, &sites)?;
    }
    let host = python(
        w,
        "sites",
        dir.join("out/python/src/probe/__init__.py")
            .to_str()
            .ok_or("invalid host path")?,
    )?;
    check_plan(&host["checks"], &sites)?;
    if host["reads"] != json!(sites.keys().collect::<Vec<_>>()) {
        return Err("wrong Python checked sites".into());
    }
    println!("Matched all 12 checked sites in JS, TS and Python");
    Ok(())
}

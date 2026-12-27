//! A successful guide alone cannot show that its check would catch a bad
//! example. Exercise the actual checkers in independent scratch packages.
use super::{
    Client, Page, Path, Result, Selection, Snapshot, Tools, Verdict, Work, page::Snippet,
    schedule_root, write,
};

pub(in crate::checks) const HOSTS: [&str; 2] = ["ts", "python"];

fn rejects<T>(label: &str, result: Result<T>, diagnostic: &str) -> Result<()> {
    match result {
        Ok(_) => Err(format!("{label}: accepted an invalid example")),
        Err(message) if message.contains(diagnostic) => Ok(()),
        Err(message) => Err(format!("{label}: expected {diagnostic}, got {message}")),
    }
}

fn example(text: &str) -> Page {
    Page {
        examples: vec![Snippet {
            line: 1,
            text: text.to_owned(),
        }],
        ..Page::default()
    }
}

fn python(client: &Client<'_>, path: &Path) -> Result<()> {
    // A type exists in the stub only. Pyright must accept this use, then
    // Python must observe the invalid import when it executes the example.
    write(
        path,
        "out/python/src/greeter/__init__.pyi",
        "class GreeterHost: ...\ndef create(host: object) -> object: ...\n",
    )?;
    write(
        path,
        "out/python/src/greeter/__init__.py",
        "def create(host): return host\n",
    )?;
    let typed = example(
        "from greeter import GreeterHost\nclass Host: pass\ndef run(host: Host) -> None:\n    print(GreeterHost)\nrun(Host())\n",
    );
    rejects(
        "stub-only runtime import",
        client.python(&typed, path),
        "ImportError",
    )?;
    let dynamic = example(
        "import types\nimport greeter as mod\nhost = types.SimpleNamespace(\n)\npkg = mod.create(host)\nprint('wrong greeting')\n",
    );
    rejects(
        "dynamic greeting",
        client.python(&dynamic, path),
        "wrong greeting",
    )?;

    let callback = |extra: &str| {
        let mut page = example(&format!(
            "from callback_probe import kio_lift_stage\nassert callable(kio_lift_stage)\n{extra}"
        ));
        page.callback = Some("mod api;\npub type Identity = [T] T -> T;\n".into());
        page
    };
    // Leave out just one greeting at a time. The other greeting and the
    // callback must both run before the checker reports the omission.
    for (label, greeting, counts) in [
        (
            "missing typed greeting",
            "import types\nimport greeter as mod\nhost = types.SimpleNamespace(\n)\npkg = mod.create(host)\nprint('hello from kio')\n",
            "found 0, 1, 1",
        ),
        (
            "missing dynamic greeting",
            "import greeter as mod\nclass Host: pass\ndef run(host: Host) -> None:\n    assert mod.create(host) is host\n    print('hello from kio')\nrun(Host())\n",
            "found 1, 0, 1",
        ),
    ] {
        let mut page = callback("");
        page.examples.push(Snippet {
            line: 2,
            text: greeting.to_owned(),
        });
        rejects(label, client.python(&page, path), counts)?;
    }
    rejects(
        "callback execution",
        client.python(
            &callback("raise AssertionError('incorrect result')\n"),
            path,
        ),
        "AssertionError: incorrect result",
    )?;

    // A client can print both expected lines and still fail the type check.
    let contacts = Page {
        contacts:
            "bad: int = 'wrong'\nprint('Ada <ada@example.test>')\nprint('Contact not found')\n"
                .into(),
        ..Page::default()
    };
    rejects(
        "contacts client type",
        client.contacts(
            &contacts,
            &path.join("contacts"),
            "mod contacts;\npub fn unit() { () }\n",
        ),
        "reportAssignmentType",
    )?;
    Ok(())
}

pub(in crate::checks) fn check(root: &Path, tools: &Snapshot, selected: &Tools) -> Verdict {
    let work = Work::acquire(&schedule_root(root)?)?;
    let dir = tools.directory().join("guide-controls");
    for lang in HOSTS {
        let Selection { baseline, tool } = &selected.0[lang];
        let tool = tool
            .as_ref()
            .ok_or_else(|| format!("missing required {lang} toolchain"))?;
        let client = Client {
            work: &work,
            tools,
            lang,
            env: tool.environment(),
            baseline,
        };
        if lang == "ts" {
            let bad = example(
                "export interface Greeter { missing: UndefinedType; }\nexport function create(): Greeter;\n",
            );
            rejects(
                "declaration type",
                client.typescript(&bad, &dir.join(lang)),
                "TS2304",
            )?;
        } else {
            python(&client, &dir.join(lang))?;
        }
    }
    Ok("rejected a bad TypeScript declaration, stub-only import, wrong greeting, missing typed and dynamic greetings, callback failure and ill-typed contacts client".into())
}

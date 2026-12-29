use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kio_lang::cmd::check::AnalysisFailure;
use kio_lang::repl_core::Prompt;
use kio_lang::repl_core::commands::{Command, parse_command};
use kio_lang::repl_core::completion::{self, AstScopeProvider, NameSet};
use kio_lang::repl_core::highlight::Palette;
use kio_lang::repl_core::session::Session;
use serde::Serialize;
use wasm_bindgen::prelude::*;

include!(concat!(env!("OUT_DIR"), "/poc_sources.rs"));

#[derive(Serialize)]
struct Turn {
    output: String,
    keep_running: bool,
    is_error: bool,
}

#[derive(Serialize)]
struct JsError {
    message: String,
}

#[derive(Serialize)]
struct PocInfo {
    id: String,
}

/// The candidates and replacement span for a completion request, shaped
/// for the browser dropdown. `replace_start` / `replace_end` are byte
/// offsets into the input line an accepted candidate replaces.
#[derive(Serialize)]
struct CompletionResult {
    suffix: Option<String>,
    #[serde(rename = "replaceStart")]
    replace_start: usize,
    #[serde(rename = "replaceEnd")]
    replace_end: usize,
    candidates: Vec<CandidateInfo>,
}

/// One completion candidate for the browser dropdown: the text an accept
/// inserts, a short kind badge, and the optional menu detail column.
#[derive(Serialize)]
struct CandidateInfo {
    label: String,
    kind: String,
    detail: Option<String>,
}

#[wasm_bindgen]
extern "C" {
    pub type PreviewProgress;
    #[wasm_bindgen(method)]
    fn checking(this: &PreviewProgress);
}

/// A preview worker owns one frozen view of the prompt. Only source inputs
/// cross the worker boundary, so each check still starts without typed facts.
#[wasm_bindgen]
pub struct Preview {
    scope: kio_lang::repl_core::expr_query::PreviewScope,
}

#[wasm_bindgen]
impl Preview {
    #[wasm_bindgen(constructor)]
    pub fn new(scope: JsValue) -> Result<Preview, JsValue> {
        let scope = serde_wasm_bindgen::from_value(scope).map_err(|e| js_error(e.to_string()))?;
        Ok(Self { scope })
    }

    pub fn check(&self, input: &str, progress: Option<PreviewProgress>) -> Option<String> {
        self.scope
            .check_with_progress(input, browser_palette(), || {
                if let Some(progress) = progress {
                    progress.checking();
                }
                true
            })
    }
}

#[wasm_bindgen]
pub struct Repl {
    poc_id: String,
    session: Session,
    prompt: Prompt,
    init_banner: String,
    completion_names: OnceCell<NameSet>,
}

#[wasm_bindgen]
impl Repl {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Result<Repl, JsValue> {
        console_error_panic_hook::set_once();
        Self::for_poc(default_poc_id())
    }

    pub fn init_banner(&self) -> JsValue {
        to_js(Turn {
            output: self.init_banner.clone(),
            keep_running: true,
            is_error: false,
        })
    }

    pub fn current_poc(&self) -> String {
        self.poc_id.clone()
    }

    pub fn pocs(&self) -> JsValue {
        let pocs: Vec<PocInfo> = poc_ids().into_iter().map(|id| PocInfo { id }).collect();
        to_js(pocs)
    }

    pub fn switch_poc(&mut self, id: &str) -> Result<JsValue, JsValue> {
        let next = Self::for_poc(id)?;
        *self = next;
        Ok(self.init_banner())
    }

    /// Interactive Enter may continue the line. A direct eval request
    /// always submits its input, including incomplete syntax.
    pub fn input_is_complete(&self, input: &str) -> bool {
        kio_lang::repl_core::expr_query::input_is_complete(input)
    }

    pub fn eval(&mut self, input: &str) -> Result<JsValue, JsValue> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Ok(to_js(Turn {
                output: String::new(),
                keep_running: true,
                is_error: false,
            }));
        }

        let command = parse_command(trimmed).map_err(|error| js_error(error.0))?;
        let outcome = self.run_command(command);
        Ok(to_js(Turn {
            output: outcome.output,
            keep_running: outcome.keep_running,
            is_error: false,
        }))
    }

    pub fn preview_scope(&self) -> JsValue {
        to_js(self.prompt.preview_scope(&self.session))
    }

    /// Highlight input using the current loaded module's lexical scope.
    pub fn highlight(&self, input: &str, pos: usize) -> String {
        kio_lang::repl_core::highlight::highlight_input_in_session(
            input,
            pos,
            browser_palette(),
            self.names(),
        )
    }

    /// The completion candidates for the cursor at byte `pos` in `input`
    /// — the browser dropdown's candidate source, matching the terminal
    /// `kio repl`'s completion. Requests share the current session's
    /// name set until a command replaces that session snapshot.
    pub fn complete(&self, input: &str, pos: usize) -> JsValue {
        let completion = self.complete_core(input, pos).for_menu(input);
        to_js(CompletionResult {
            suffix: completion.inline_suffix(input, pos).map(str::to_owned),
            replace_start: completion.replace.start,
            replace_end: completion.replace.end,
            candidates: completion
                .candidates
                .into_iter()
                .map(|candidate| CandidateInfo {
                    label: candidate.label,
                    kind: candidate.kind.tag().to_owned(),
                    detail: candidate.description,
                })
                .collect(),
        })
    }
}

impl Repl {
    fn names(&self) -> &NameSet {
        self.completion_names
            .get_or_init(|| NameSet::from_session(self.prompt.scope(&self.session)))
    }

    fn complete_core(&self, input: &str, pos: usize) -> completion::Completion {
        let names = self.names();
        completion::complete(names, &AstScopeProvider::new(names), input, pos)
    }

    fn run_command(&mut self, command: Command) -> kio_lang::repl_core::commands::Outcome {
        let outcome = command.run(&mut self.session, &mut self.prompt, browser_palette());
        self.completion_names.take();
        outcome
    }

    fn for_poc(id: &str) -> Result<Self, JsValue> {
        Self::try_for_poc(id).map_err(js_error)
    }

    fn try_for_poc(id: &str) -> Result<Self, String> {
        let id = id.trim();
        if !poc_ids().iter().any(|known| known == id) {
            return Err(format!("unknown example `{id}`"));
        }

        let root = poc_root(id);
        let files = source_map_for(id, &root)?;
        let mut session = Session::new_in_memory(root, files);
        session
            .refresh()
            .map_err(|failure| render_failure(&failure))?;
        Ok(Self {
            poc_id: id.to_owned(),
            session,
            prompt: Prompt::default(),
            init_banner: format!("Kio REPL\nExample: {id}"),
            completion_names: OnceCell::new(),
        })
    }
}

fn default_poc_id() -> &'static str {
    "list"
}

fn poc_ids() -> Vec<String> {
    let mut ids: Vec<String> = POC_SOURCES
        .iter()
        .filter_map(|(rel, _)| rel.split_once("/workdir/").map(|(id, _)| id.to_owned()))
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

fn poc_root(id: &str) -> PathBuf {
    PathBuf::from(format!("/kio-wasm/{id}"))
}

fn source_map_for(id: &str, root: &Path) -> Result<BTreeMap<PathBuf, String>, String> {
    let mut files = BTreeMap::new();
    let prefix = format!("{id}/workdir/");
    for (rel, text) in POC_SOURCES {
        if let Some(workdir_rel) = rel.strip_prefix(&prefix) {
            files.insert(root.join(workdir_rel), (*text).to_owned());
        }
    }
    if files.is_empty() {
        Err(format!("example `{id}` has no sources"))
    } else {
        Ok(files)
    }
}

fn browser_palette() -> Palette {
    Palette::truecolor()
}

fn render_failure(failure: &AnalysisFailure) -> String {
    let located = failure.primary_error();
    let (span, message) = located.error.diag();
    if let Some(src) = failure.sources.get(&located.file_path) {
        let (line, col) = line_col(src, span.start);
        format!("{}:{line}:{col}: {message}", located.file_path.display())
    } else {
        format!("{}: {message}", located.file_path.display())
    }
}

fn line_col(source: &str, offset: u32) -> (usize, usize) {
    let off = (offset as usize).min(source.len());
    let mut line = 1;
    let mut col = 1;
    for ch in source[..off].chars() {
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

fn to_js<T: Serialize>(value: T) -> JsValue {
    serde_wasm_bindgen::to_value(&value).expect("serializing wasm response succeeds")
}

fn js_error(message: String) -> JsValue {
    to_js(JsError { message })
}

#[cfg(test)]
fn literal_types_repl() -> Repl {
    let root = PathBuf::from("/kio-wasm-tests/literal-inference");
    let files = [
        (
            "app.pkg.kio",
            include_str!("../../kio-rs/tests/fixtures/literal-inference/app.pkg.kio"),
        ),
        (
            "src/app.kio",
            include_str!("../../kio-rs/tests/fixtures/literal-inference/src/app.kio"),
        ),
        (
            "src/provider.kio",
            include_str!("../../kio-rs/tests/fixtures/literal-inference/src/provider.kio"),
        ),
    ]
    .into_iter()
    .map(|(path, source)| (root.join(path), source.to_owned()))
    .collect();
    Repl {
        poc_id: "literal-inference".to_owned(),
        prompt: Prompt::default(),
        session: Session::new_in_memory(root, files),
        init_banner: String::new(),
        completion_names: OnceCell::new(),
    }
}

#[cfg(all(test, target_arch = "wasm32"))]
fn inspection_repl() -> Repl {
    let root = PathBuf::from("/kio-wasm-tests/inspection");
    let files = BTreeMap::from([(
        root.join("app.kio"),
        "mod app; import __comptime__; pub pure fn identity(x: .) -> . { x } host fn emit(); host type Text role(str); pure fn macro_impl(_ct: __Comptime__, _source: __Type__, value: __Checked_term__) -> __Checked_term__ { value } pub macro inspect : [Source] Source -> Source { impl macro_impl; };"
            .to_owned(),
    )]);
    Repl {
        poc_id: "inspection".to_owned(),
        prompt: Prompt::default(),
        session: Session::new_in_memory(root, files),
        init_banner: String::new(),
        completion_names: OnceCell::new(),
    }
}

#[cfg(test)]
fn trailing_blocks_repl() -> Repl {
    let root = PathBuf::from("/kio-wasm-tests/trailing-blocks");
    let files = BTreeMap::from([
        (
            root.join("app.pkg.kio"),
            "pkg app; bridge { app; provider; }".to_owned(),
        ),
        (
            root.join("src/app.kio"),
            include_str!("../../kio-rs/tests/fixtures/trailing-blocks/app.kio").to_owned(),
        ),
        (
            root.join("src/provider.kio"),
            include_str!("../../kio-rs/tests/fixtures/trailing-blocks/provider.kio").to_owned(),
        ),
    ]);
    Repl {
        poc_id: "trailing-blocks".to_owned(),
        prompt: Prompt::default(),
        session: Session::new_in_memory(root, files),
        init_banner: String::new(),
        completion_names: OnceCell::new(),
    }
}

#[cfg(all(test, target_arch = "wasm32"))]
pub mod wasm_tests;

#[cfg(test)]
fn type_only_values_repl() -> Repl {
    let root = PathBuf::from("/kio-wasm-tests/type-only-values");
    let files = BTreeMap::from([
        (
            root.join("app.pkg.kio"),
            "pkg app; bridge { app; }".to_owned(),
        ),
        (
            root.join("src/app.kio"),
            "mod app; type Existing = .; fn mark[A] { () } fn delayed[A]() { () }".to_owned(),
        ),
    ]);
    Repl {
        poc_id: "type-only-values".to_owned(),
        prompt: Prompt::default(),
        session: Session::new_in_memory(root, files),
        init_banner: String::new(),
        completion_names: OnceCell::new(),
    }
}

#[cfg(test)]
fn reference_ownership_repl() -> Repl {
    let root = PathBuf::from("/kio-wasm-tests/reference-ownership");
    let files = [
        (
            "demo/a.kio",
            include_str!(
                "../../test-data/goldens/00_success/repl_reference_ownership/workdir/demo/a.kio"
            ),
        ),
        (
            "demo/b.kio",
            include_str!(
                "../../test-data/goldens/00_success/repl_reference_ownership/workdir/demo/b.kio"
            ),
        ),
        (
            "demo/main.kio",
            include_str!(
                "../../test-data/goldens/00_success/repl_reference_ownership/workdir/demo/main.kio"
            ),
        ),
    ]
    .into_iter()
    .map(|(path, source)| (root.join(path), source.to_owned()))
    .collect();
    Repl {
        poc_id: "reference-ownership".to_owned(),
        prompt: Prompt::default(),
        session: Session::new_in_memory(root, files),
        init_banner: String::new(),
        completion_names: OnceCell::new(),
    }
}

#[cfg(test)]
fn declaration_selectors_repl() -> Repl {
    let root = PathBuf::from("/kio-wasm-tests/selectors");
    let files = [
        ("demo/main.kio", include_str!("../../test-data/goldens/00_success/repl_declaration_selectors/workdir/demo/main.kio")),
        ("demo/ops.kio", include_str!("../../test-data/goldens/00_success/repl_declaration_selectors/workdir/demo/ops.kio")),
        ("demo/other.kio", include_str!("../../test-data/goldens/00_success/repl_declaration_selectors/workdir/demo/other.kio")),
    ]
    .into_iter()
    .map(|(path, source)| {
        let mut source = source.to_owned();
        if path == "demo/ops.kio" {
            source.push_str(
                "\npub fn choose_three(left: ., _middle: ., _right: .) { left }\n\
                 pub op _ ? __ : ___ { impl choose_three }\n\
                 pub op_var [] { foldr choose empty }\n",
            );
        } else if path == "demo/main.kio" {
            let import = "op_var [* *]";
            assert_eq!(source.matches(import).count(), 1, "selector fixture import changed");
            source = source.replace(
                import,
                "op_var [* *]; op_var [* *] as [% %]",
            );
            source.push_str("\npub fn browser_alias_use() { [% () %] }\n");
        } else if path == "demo/other.kio" {
            source.push_str(
                "\npub fn empty() { () }\n\
                 pub op_var [* *] { foldr choose empty }\n\
                 pub fn foreign_marked_use() { [* () *] }\n",
            );
        }
        (root.join(path), source)
    })
    .collect();
    Repl {
        poc_id: "selectors".to_owned(),
        prompt: Prompt::default(),
        session: Session::new_in_memory(root, files),
        init_banner: String::new(),
        completion_names: OnceCell::new(),
    }
}

#[cfg(test)]
#[path = "../../kio-rs/tests/fixtures/macro_rejection.rs"]
mod macro_rejection;

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn browser_macro_rejection_agrees_in_preview_and_on_submission() {
        use macro_rejection::{APP, CALL, REPORT, TOOLS};

        let root = PathBuf::from("/kio-wasm-tests/macro-rejection");
        let files = BTreeMap::from([
            (root.join("app.pkg.kio"), "pkg app;\n".to_owned()),
            (root.join("src/tools.kio"), TOOLS.to_owned()),
            (root.join("src/app.kio"), APP.to_owned()),
        ]);
        let mut repl = Repl {
            poc_id: "macro-rejection".to_owned(),
            prompt: Prompt::default(),
            session: Session::new_in_memory(root, files),
            init_banner: String::new(),
            completion_names: OnceCell::new(),
        };
        repl.run_command(Command::Enter("app".to_owned()));
        let expected = format!("error[macro-rejected]  {REPORT}");
        let preview = Preview {
            scope: repl.prompt.preview_scope(&repl.session).unwrap(),
        };
        let hint = preview.check(CALL, None).unwrap();
        assert_eq!(strip_ansi(&hint), expected);
        let turn = repl.run_command(parse_command(CALL).unwrap());
        assert_eq!(
            strip_ansi(&turn.output).lines().next(),
            Some(expected.as_str())
        );
    }

    #[test]
    fn browser_highlight_uses_loaded_module_and_retracts_after_leave() {
        let root = PathBuf::from("/kio-wasm-tests/macro-highlighting");
        let mut repl = Repl {
            poc_id: "macro-highlighting".to_owned(),
            prompt: Prompt::default(),
            session: Session::new_in_memory(root.clone(), std::collections::BTreeMap::from([
                (root.join("app.pkg.kio"), "pkg app; bridge { app; }".to_owned()),
                (root.join("src/app.kio"), "mod app; import provider {macro identity as selected}".to_owned()),
                (root.join("src/provider.kio"), "mod provider; import __comptime__; pure fn implementation(_ct: __Comptime__, _source: __Type__, value: __Checked_term__) -> __Checked_term__ { value } pub macro identity : [Source] Source -> Source { impl implementation; };".to_owned()),
            ])),
            init_banner: String::new(),
            completion_names: OnceCell::new(),
        };
        repl.run_command(Command::Enter("app".to_owned()));
        let style = Palette::truecolor()
            .style_for_kind(kio_lang::tokens::TokenKind::EntityNameMacro)
            .unwrap();
        let line = ":normalize selected(())";
        assert!(
            repl.highlight(line, 0)
                .contains(&format!("{style}selected"))
        );
        repl.run_command(Command::Leave);
        assert!(
            !repl
                .highlight(line, 0)
                .contains(&format!("{style}selected"))
        );
    }

    #[test]
    fn numbered_binding_browser_completion_and_normalization() {
        let mut repl = trailing_blocks_repl();
        repl.run_command(Command::Enter("app".to_owned()));
        let expression = ".() { let .x. = ((), ()); x2 }()";
        let output = strip_ansi(
            &repl
                .run_command(Command::Normalize(expression.to_owned()))
                .output,
        );
        assert_eq!(output.trim(), "()", "{output}");
        let input = ".() { let .x. = (); x3; let .x. = (); x";
        let completion = repl.complete_core(input, input.len());
        let numbered: Vec<_> = completion
            .candidates
            .iter()
            .filter(|item| item.label.starts_with('x'))
            .collect();
        assert_eq!(numbered.len(), 1, "{completion:?}");
        assert_eq!(numbered[0].label, "x1");
        assert_eq!(completion.replace, input.len() - 1..input.len());
    }

    #[test]
    fn reference_ownership_uses_the_in_memory_snapshot() {
        let mut repl = reference_ownership_repl();
        let loaded = repl.run_command(Command::Enter("demo/main".to_owned()));
        assert!(strip_ansi(&loaded.output).contains("entered demo/main"));
        let refs = strip_ansi(&repl.run_command(Command::Refs("truth".to_owned())).output);
        assert!(
            refs.contains("demo/a:") && refs.contains("in fn literal_use"),
            "{refs}"
        );
        assert!(
            !refs.contains("demo/b:") && !refs.contains("shadow"),
            "{refs}"
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn embedded_packages_match_the_compiler_on_disk() {
        let poc = Path::new(env!("CARGO_MANIFEST_DIR")).join("../test-data/poc");
        let mut expected = Vec::new();
        for entry in std::fs::read_dir(poc).unwrap() {
            let entry = entry.unwrap();
            let root = entry.path().join("workdir");
            if !root.is_dir() {
                continue;
            }
            let id = entry.file_name().into_string().unwrap();
            let walk = kio_lang::package_collection::walk(&root)
                .unwrap_or_else(|(error, _)| panic!("{id}: {error:?}"));
            let files = source_map_for(&id, &walk.root.canonical_dir).unwrap();
            let disk = &walk.packages[&walk.root].sources;
            assert_eq!(
                files.keys().collect::<Vec<_>>(),
                disk.keys().collect::<Vec<_>>(),
                "{id}"
            );
            for (path, text) in files {
                assert_eq!(text, disk[&path], "{id}: {}", path.display());
            }
            expected.push(id);
        }
        expected.sort();
        assert_eq!(poc_ids(), expected);
    }

    #[test]
    fn default_poc_is_list() {
        assert_eq!(default_poc_id(), "list");
    }

    #[test]
    fn inferred_scratch_headers_keep_their_private_qualifiers_out_of_prompts() {
        let root = PathBuf::from("/kio-wasm-tests/qualifiers");
        let files = BTreeMap::from([(
            root.join("sample.kio"),
            r#"mod sample;
            pub host type Text role(str);
            pub pure fn greet() -> Text { "one" }"#
                .to_owned(),
        )]);
        let mut repl = Repl {
            poc_id: "qualifiers".to_owned(),
            prompt: Prompt::default(),
            session: Session::new_in_memory(root, files),
            init_banner: String::new(),
            completion_names: OnceCell::new(),
        };
        repl.session.refresh().unwrap();
        for line in [
            "import sample {fn greet}",
            "let g = greet();",
            "pure fn _q0() { () }",
        ] {
            let out = repl.run_command(parse_command(line).unwrap());
            assert!(out.output.is_empty(), "{line} produced {}", out.output);
        }

        // Probe the actual generated qualifier even if its spelling changes.
        let scope = repl.prompt.scope(&repl.session);
        let path = scope.module_file(scope.current().unwrap()).unwrap();
        let checked = kio_lang::pass::parser::parse(scope.source_of(&path).unwrap()).unwrap();
        let hidden = checked
            .imports
            .iter()
            .find_map(|import| match &import.kind {
                kio_lang::ast::ImportKind::Qualified { alias, .. } => Some(alias),
                _ => None,
            })
            .expect("the inferred type needs a private import");
        assert_ne!(hidden, "_q0");
        let visible = ":normalize gre";
        assert!(
            repl.complete_core(visible, visible.len())
                .candidates
                .iter()
                .any(|item| item.label == "greet")
        );
        let probe = format!(":normalize {hidden}.gre");
        let completion = repl.complete_core(&probe, probe.len());
        assert!(
            !completion
                .candidates
                .iter()
                .any(|item| item.label.contains("greet")),
            "{completion:?}"
        );
        for line in [
            format!(":normalize {hidden}.greet()"),
            format!(":pure {hidden}.greet()"),
            format!("let h = {hidden}.greet();"),
        ] {
            let out = strip_ansi(&repl.run_command(parse_command(&line).unwrap()).output);
            assert!(
                out.contains(&format!("unbound name `{hidden}`")),
                "{line} produced {out}"
            );
        }
        for (line, expected) in [
            (":normalize _q0()", "()"),
            (":normalize g", r#""one""#),
            (":t g", "g : sample.Text"),
            (":sig g", "let g: sample.Text"),
        ] {
            let out = strip_ansi(&repl.run_command(parse_command(line).unwrap()).output);
            assert_eq!(out.trim(), expected, "{line}");
        }
    }

    #[test]
    fn browser_prompt_accepts_multiline_let_with_or_without_a_semicolon() {
        let mut repl = declaration_selectors_repl();
        repl.session.refresh().unwrap();
        for line in [
            "let one = ();",
            "let two =\n  one",
            "let .(a, b) = (one, two)",
        ] {
            let out = repl.run_command(parse_command(line).unwrap());
            assert!(out.output.is_empty(), "{line} produced {}", out.output);
        }
        for (line, expected) in [(":source two", "let two =\n  one"), (":normalize b", "()")] {
            let answer = repl.run_command(parse_command(line).unwrap());
            assert_eq!(strip_ansi(&answer.output).trim(), expected);
        }
    }

    #[test]
    fn scratch_declarations_and_bindings_use_selected_operator_grammar() {
        let mut repl = declaration_selectors_repl();
        repl.session.refresh().unwrap();
        for line in [
            "import demo/ops {op _ + _ as _ %% _}",
            "fn select() { () %% () }",
            "let picked = select() %% ();",
        ] {
            let out = repl.run_command(parse_command(line).unwrap());
            assert!(out.output.is_empty(), "{line} produced {}", out.output);
        }
        let query = parse_command(":normalize picked").unwrap();
        assert_eq!(strip_ansi(&repl.run_command(query).output).trim(), "()");
    }

    #[test]
    fn declaration_selectors_preserve_browser_rendering_and_insertion() {
        let mut repl = declaration_selectors_repl();
        let loaded = repl.run_command(Command::Enter("demo/main".to_owned()));
        assert!(
            strip_ansi(&loaded.output).contains("entered demo/main"),
            "{}",
            loaded.output
        );
        let listing = repl
            .run_command(Command::Ls {
                module: Some("demo/ops".to_owned()),
                verbose: false,
            })
            .output;
        for keyword in ["op", "op_var"] {
            assert!(
                listing.contains(&format!(
                    "\x1b[38;2;229;192;123mpub\x1b[0m \x1b[38;2;229;192;123m{keyword}\x1b[0m"
                )),
                "{listing:?}"
            );
        }
        for (line, label, expected) in [
            (
                ":sig arithmetic.(op _ +",
                "arithmetic.(op _ + _)",
                "pub op _ + _ { impl choose }",
            ),
            (
                ":sig arithmetic.(op_var [*",
                "arithmetic.(op_var [* *])",
                "pub op_var [* *] { foldr choose empty }",
            ),
            (
                ":sig arithmetic.(op_var []",
                "arithmetic.(op_var [])",
                "pub op_var [] { foldr choose empty }",
            ),
            (
                ":sig arithmetic.(op _ ?",
                "arithmetic.(op _ ? __ : ___)",
                "pub op _ ? __ : ___ { impl choose_three }",
            ),
        ] {
            let completion = repl.complete_core(line, line.len());
            assert_eq!(completion.replace, 5..line.len());
            let selected = completion
                .candidates
                .iter()
                .find(|item| item.label == label)
                .unwrap();
            let inserted = format!(
                "{}{}{}",
                &line[..completion.replace.start],
                selected.label,
                &line[completion.replace.end..]
            );
            let command = parse_command(&inserted).unwrap();
            assert_eq!(
                strip_ansi(&repl.run_command(command).output).trim(),
                expected
            );
        }
        let command = parse_command(":sig arithmetic.(op_var [**])").unwrap();
        assert_eq!(
            strip_ansi(&repl.run_command(command).output).trim(),
            "pub op_var [* *] { foldr choose empty }"
        );
        repl.run_command(Command::Reset);
        let line = ":sig arithmetic.(op _ +";
        assert!(
            !repl
                .complete_core(line, line.len())
                .candidates
                .iter()
                .any(|item| item.label == "arithmetic.(op _ + _)")
        );
    }

    #[test]
    fn browser_literal_inference_keeps_categories_and_ordinary_default_names() {
        let mut repl = literal_types_repl();
        assert!(
            repl.run_command(Command::Enter("app".to_owned()))
                .output
                .contains("entered app")
        );
        let completion = repl.complete_core("def", 3);
        let ordinary = completion
            .candidates
            .iter()
            .find(|candidate| candidate.label == "default")
            .unwrap();
        assert_eq!(ordinary.kind.tag(), "fn");
        for expression in [
            "42[Int]",
            "42.0e0[Float]",
            "42.0E+3[Float]",
            "42.0[Float]",
            "42.0e-3[Float]",
            ".t[Bool]",
            "default()",
            "same(42, default())",
            "same(42.0, floating())",
            "choose(.t)",
        ] {
            let output = strip_ansi(
                &repl
                    .run_command(Command::Type(expression.to_owned()))
                    .output,
            );
            assert!(
                output.starts_with(&format!("{expression} : ")),
                "{expression}: {output}"
            );
        }
        for expression in [
            "42",
            "42.0",
            ".t",
            "same(42.0, 42)",
            "same(42, 42.0)",
            "42[Float]",
        ] {
            let output = strip_ansi(
                &repl
                    .run_command(Command::Type(expression.to_owned()))
                    .output,
            );
            assert!(
                output.contains(if matches!(expression.trim(), "42" | "42.0" | ".t") {
                    "error[literal-type-needed]  "
                } else {
                    "error[type-error]  "
                }),
                "{expression}: {output}"
            );
        }
        let missing = strip_ansi(
            &repl
                .run_command(Command::Type("same(1, 2)".to_owned()))
                .output,
        );
        assert!(
            missing.contains("cannot infer type argument `A` for `same`"),
            "{missing}"
        );
        assert_eq!(
            missing
                .matches("fn same[A](left: A, _right: A) -> A")
                .count(),
            1,
            "{missing}"
        );
        for literal in ["1e12", "42e0", "42E+3", "-4_2E-0"] {
            let output = repl.run_command(Command::Type(literal.to_owned())).output;
            assert!(
                output.contains("exponent notation is not supported for integer literals"),
                "{literal}: {output}"
            );
        }
        for (expression, expected) in [("choose(.t)", "42"), ("choose(.f)", "0")] {
            let output = strip_ansi(
                &repl
                    .run_command(Command::Normalize(expression.to_owned()))
                    .output,
            );
            assert!(
                output == expected || output.starts_with(&format!("{expected}[")),
                "{expression}: {output}"
            );
        }
        repl.run_command(Command::Reset);
        assert!(
            !repl
                .complete_core("def", 3)
                .candidates
                .iter()
                .any(|candidate| candidate.label == "default")
        );
    }

    #[test]
    fn block_ufcs_normalizes_through_the_browser_session() {
        let mut repl = trailing_blocks_repl();
        repl.run_command(Command::Enter("app".to_owned()));
        for source in [
            "box_bind.>sequence { box_pure(()) }",
            "box_bind.>>sequence { box_pure(()) }",
            "sequence { box_pure(()) }.<<box_bind",
            "sequence { box_pure(()) }.<box_bind",
        ] {
            let output = strip_ansi(
                &repl
                    .run_command(Command::Normalize(source.to_owned()))
                    .output,
            );
            assert_eq!(output.trim(), "Box.mk(())", "{source}: {output}");
        }
    }

    #[test]
    fn trailing_blocks_preserve_browser_command_and_completion_scope() {
        let mut repl = trailing_blocks_repl();
        assert!(
            strip_ansi(&repl.run_command(Command::Enter("app".to_owned())).output)
                .contains("entered app")
        );
        for source in ["packet { () }", "enter { let value = (); value }"] {
            let output = strip_ansi(
                &repl
                    .run_command(Command::Normalize(source.to_owned()))
                    .output,
            );
            assert_eq!(output.trim(), "()", "{source}: {output}");
        }
        for (source, present, absent) in [
            ("enter { let local = (); loc", "local", "other"),
            ("enter { let other = (); ", "other", "local"),
        ] {
            let completion = repl.complete_core(source, source.len());
            assert!(
                completion
                    .candidates
                    .iter()
                    .any(|item| item.label == present),
                "{source}: {completion:?}"
            );
            assert!(
                !completion
                    .candidates
                    .iter()
                    .any(|item| item.label == absent),
                "{source}: {completion:?}"
            );
        }
        repl.run_command(Command::Reset);
        assert!(
            !repl
                .complete_core("packet", 6)
                .candidates
                .iter()
                .any(|item| item.label == "packet")
        );
    }

    #[test]
    fn each_browser_module_keeps_its_own_literal_aliases() {
        let mut repl = literal_types_repl();
        repl.session.refresh().unwrap();
        for (input, expected) in [
            ("lit fee = 10;", ""),
            (":enter app", "entered app"),
            ("lit fee = 3;", ""),
            (":type fee", "fee[Type]"),
            ("fn cost() -> Int { fee[Int] }", ""),
            ("lit fee = 4;", ""),
            (":normalize cost()", "4[Int]"),
            (":leave", "back in scratch"),
            (":source fee", "lit fee = 10;"),
            (":enter app", "entered app"),
            (":undef -r fee", "removed fee, cost"),
        ] {
            let out = strip_ansi(&repl.run_command(parse_command(input).unwrap()).output);
            if expected.is_empty() {
                assert!(out.trim().is_empty(), "{input}: {out}");
            } else {
                assert!(out.contains(expected), "{input}: {out}");
            }
        }
    }

    #[test]
    fn recursive_annotations_have_no_owner_in_browser_prompts() {
        let mut repl = trailing_blocks_repl();
        repl.run_command(Command::Enter("app".to_owned()));
        for source in ["recur(", "recur(cont, ", ".() { recur(", "enter { recur("] {
            let result = repl.complete_core(source, source.len());
            assert!(result.candidates.is_empty(), "{source}: {result:?}");
        }
    }

    #[test]
    fn type_only_values_preserve_browser_stages_and_binder_edits() {
        let mut repl = type_only_values_repl();
        let loaded = repl.run_command(Command::Enter("app".to_owned()));
        assert!(strip_ansi(&loaded.output).contains("entered app"));
        for (input, expected) in [
            (":type mark", "mark : [A] ."),
            (":type .[B] { () }", ".[B] { () } : [B] ."),
            (":normalize mark[.]", "()"),
            (":normalize .[B] { () }[.]", "()"),
            (":type delayed[.]", "delayed[.] : . -> ."),
            (":normalize delayed[.](())", "()"),
        ] {
            let outcome = repl.run_command(parse_command(input).unwrap());
            assert!(outcome.keep_running, "{input}: {outcome:?}");
            assert_eq!(strip_ansi(&outcome.output).trim(), expected, "{input}");
        }
        for input in [":normalize mark", ":normalize delayed[.]"] {
            let output = strip_ansi(&repl.run_command(parse_command(input).unwrap()).output);
            let residual = output.trim();
            assert!(
                residual.starts_with("<closure ") && residual.ends_with('>'),
                "{input}: {residual}"
            );
        }
        for input in [":normalize .[", ":normalize .[Sco"] {
            let result = repl.complete_core(input, input.len());
            assert!(result.candidates.is_empty(), "{input}: {result:?}");
        }
        for (binder, prefix) in [("Scoped", "Sco"), ("Other", "Ot")] {
            let input = format!(":normalize .[{binder}] {{ .(value: {prefix}");
            let result = repl.complete_core(&input, input.len());
            assert_eq!(result.replace, input.len() - prefix.len()..input.len());
            assert_eq!(result.candidates.len(), 1, "{input}: {result:?}");
            let selected = &result.candidates[0];
            assert_eq!(selected.label, binder);
            assert_eq!(selected.kind.tag(), "type-param");
            let outside = format!(":normalize .(value: {prefix}");
            assert!(
                repl.complete_core(&outside, outside.len())
                    .candidates
                    .is_empty(),
                "{binder}: binding leaked outside its scope"
            );
            let inserted = format!(
                "{}{}{}) {{ value }} }}[.](())",
                &input[..result.replace.start],
                selected.label,
                &input[result.replace.end..]
            );
            let outcome = repl.run_command(parse_command(&inserted).unwrap());
            assert_eq!(strip_ansi(&outcome.output).trim(), "()", "{inserted}");
        }
    }

    #[test]
    fn browser_comptime_literal_completion_tracks_loaded_module() {
        let root = PathBuf::from("/kio-wasm-tests/comptime-literal-completion");
        let files = BTreeMap::from([
            (
                root.join("app.pkg.kio"),
                "pkg app; bridge { app/**; }".to_owned(),
            ),
            (
                root.join("src/app/first.kio"),
                "mod app/first; import __comptime__;".to_owned(),
            ),
            (
                root.join("src/app/second.kio"),
                "mod app/second;".to_owned(),
            ),
        ]);
        let mut repl = Repl {
            poc_id: "completion".to_owned(),
            prompt: Prompt::default(),
            session: Session::new_in_memory(root, files),
            init_banner: String::new(),
            completion_names: OnceCell::new(),
        };
        for (module, expected) in [
            ("app/first", true),
            ("app/second", false),
            ("app/first", true),
        ] {
            let loaded = repl.run_command(Command::Enter(module.to_owned()));
            assert!(
                strip_ansi(&loaded.output).contains(&format!("entered {module}")),
                "{}",
                loaded.output
            );
            let completion = repl.complete_core("__", 2);
            assert_eq!(
                completion
                    .candidates
                    .iter()
                    .any(|candidate| candidate.label == "__.t__"),
                expected,
                "{completion:?}"
            );
            if expected {
                assert_eq!(completion.replace, 0..2);
            }
        }
    }

    #[test]
    fn completion_snapshot_is_reused_and_invalidated_by_commands() {
        let root = PathBuf::from("/kio-wasm-tests/completion");
        let files = BTreeMap::from([
            (
                root.join("app.pkg.kio"),
                "pkg app; bridge { app/**; }".to_owned(),
            ),
            (
                root.join("src/app/first.kio"),
                "mod app/first; fn first() { () }".to_owned(),
            ),
            (
                root.join("src/app/second.kio"),
                "mod app/second; fn second() { () }".to_owned(),
            ),
        ]);
        let mut repl = Repl {
            poc_id: "completion".to_owned(),
            prompt: Prompt::default(),
            session: Session::new_in_memory(root, files),
            init_banner: String::new(),
            completion_names: OnceCell::new(),
        };
        for (selected, absent) in [("first", "second"), ("second", "first")] {
            let loaded = repl.run_command(Command::Enter(format!("app/{selected}")));
            assert!(
                strip_ansi(&loaded.output).contains(&format!("entered app/{selected}")),
                "{}",
                loaded.output
            );
            assert!(repl.completion_names.get().is_none());
            let snapshot = repl.names() as *const NameSet;
            for _ in 0..3 {
                let result = repl.complete_core(selected, selected.len());
                assert!(result.candidates.iter().any(|item| item.label == selected));
                assert!(!result.candidates.iter().any(|item| item.label == absent));
                assert!(std::ptr::eq(repl.names(), snapshot));
            }
        }
        repl.run_command(Command::Enter("app/missing".to_owned()));
        assert!(repl.completion_names.get().is_none());
        assert!(
            repl.complete_core("second", 6)
                .candidates
                .iter()
                .any(|item| item.label == "second")
        );
        repl.run_command(Command::Reset);
        assert!(repl.completion_names.get().is_none());
        assert!(
            !repl
                .complete_core("second", 6)
                .candidates
                .iter()
                .any(|item| item.label == "second")
        );
    }

    #[test]
    fn list_starts_in_scratch_until_the_demo_enters_it() {
        std::thread::Builder::new()
            .stack_size(64 * 1024 * 1024)
            .spawn(|| {
                let mut repl = Repl::try_for_poc("list").expect("list POC loads");
                let banner = strip_ansi(&repl.init_banner);
                assert_eq!(banner, "Kio REPL\nExample: list");
                let entered = repl.run_command(parse_command(":enter list").unwrap());
                assert!(strip_ansi(&entered.output).starts_with("entered list"));
                let listing = repl.run_command(parse_command(":ls -v").unwrap());
                let signatures = strip_ansi(&listing.output);
                assert!(signatures.contains("pub fn filter[A]"), "{signatures}");
                assert!(!signatures.contains("keep(x)"), "{signatures}");
            })
            .expect("spawn startup test")
            .join()
            .expect("startup test passes");
    }

    /// Strip every ANSI SGR escape (`\x1b[…m`) from `s`, leaving the
    /// visible text so an assertion can match a multi-token span the
    /// palette split into separately-coloured runs.
    fn strip_ansi(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                for e in chars.by_ref() {
                    if e == 'm' {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn browser_palette_enables_ansi_highlighting() {
        let highlighted =
            kio_lang::repl_core::highlight::highlight("fn run() -> . { () }", browser_palette());
        assert!(
            highlighted.contains("\x1b["),
            "browser palette should emit ANSI escapes for the highlighted browser transcript"
        );
    }
}

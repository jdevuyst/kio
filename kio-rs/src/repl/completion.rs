//! reedline line-editor glue for the `kio repl` inspector.
//!
//! reedline takes each line-editor behaviour as a separate boxed trait
//! object, so the helper bundle is split into four small types:
//! [`ReplCompleter`] (context-aware, fuzzy-ranked completion),
//! [`ReplHighlighter`] (live input highlighting), [`ReplHinter`] (inline
//! ghost-text prediction) and [`ReplValidator`] (the multi-line
//! continuation gate). The REPL loop boxes each into
//! `Reedline::with_completer` / `with_highlighter` / `with_hinter` /
//! `with_validator`.
//!
//! The candidate set, fuzzy ranking, shape routing, and bracket-balance
//! predicate all live in the terminal-free
//! [`crate::repl_core::completion`] core so the browser wasm wrapper
//! offers the same candidates; this module only renders that core's
//! output into the reedline shapes.
//!
//! The terminal and browser share the prefix prediction in
//! [`crate::repl_core::completion::Completion::inline_suffix`]. The
//! terminal displays the shortcut separately from the insertable text.
//!
//! ## Live input highlighting
//!
//! [`ReplHighlighter`] colours the line at the prompt as the user types,
//! using the same [`crate::repl_core::highlight`] classifier the printed
//! output uses. A [`Palette::Plain`] palette emits a single unstyled
//! segment carrying the raw line.

use std::sync::{Arc, Mutex};

use reedline::{Completer, Highlighter, Hinter, Span, StyledText, Suggestion, Validator};
use reedline::{History, ValidationResult};

use crate::pass::lexer::TokenKind;
#[cfg(test)]
use crate::pass::lexer::lex;
use crate::repl_core::completion::{AstScopeProvider, Candidate, complete};
use crate::repl_core::expr_query::input_is_complete;
use crate::repl_core::highlight::{self, Palette};

pub use crate::repl_core::completion::NameSet;

/// Render one core [`Candidate`] into a reedline [`Suggestion`] replacing
/// `span`. No trailing whitespace is appended: a completed module path
/// or name is typically the end of the argument, and the user adds their
/// own separator when chaining.
fn to_suggestion(candidate: Candidate, span: Span) -> Suggestion {
    Suggestion {
        value: candidate.label,
        display_override: None,
        description: candidate.description,
        style: None,
        extra: None,
        span,
        append_whitespace: false,
        match_indices: Some(candidate.match_indices),
    }
}

/// The reedline [`Completer`] for the REPL line reader. Holds a shared
/// handle to the [`NameSet`] the REPL keeps current.
pub struct ReplCompleter {
    names: Arc<Mutex<NameSet>>,
}

impl ReplCompleter {
    /// Construct a completer backed by `names`. The REPL keeps a clone of
    /// the same `Arc` and overwrites the inner [`NameSet`] after each
    /// state-changing command.
    pub fn new(names: Arc<Mutex<NameSet>>) -> Self {
        Self { names }
    }

    /// The completion routing, factored out of the trait method so it is
    /// callable from unit tests without the `&mut self` the trait
    /// requires (the routing reads, never mutates).
    fn route(&self, line: &str, pos: usize) -> Vec<Suggestion> {
        let names = self.names.lock().expect("name-set mutex not poisoned");
        let provider = AstScopeProvider::new(&names);
        let completion = complete(&names, &provider, line, pos).for_menu(line);
        let span = Span::new(completion.replace.start, completion.replace.end);
        completion
            .candidates
            .into_iter()
            .map(|candidate| to_suggestion(candidate, span))
            .collect()
    }
}

impl Completer for ReplCompleter {
    fn complete(&mut self, line: &str, pos: usize) -> reedline::CompletionResult {
        reedline::CompletionResult::fresh(self.route(line, pos))
    }
}

/// The reedline [`Highlighter`] for the REPL line reader. Holds the
/// active [`Palette`] the live input highlighter renders under.
pub struct ReplHighlighter {
    palette: Palette,
    names: Arc<Mutex<NameSet>>,
}

impl ReplHighlighter {
    /// Construct a highlighter rendering under `palette` — the
    /// [`Palette::detect`] result the REPL loop computed at startup.
    pub fn new(palette: Palette, names: Arc<Mutex<NameSet>>) -> Self {
        Self { palette, names }
    }
}

impl Highlighter for ReplHighlighter {
    /// Colour the live input line under the active palette. A plain
    /// palette yields a single unstyled segment; any colour palette runs
    /// the shared [`highlight::styled_input`] classifier, which also
    /// overlays the cursor's bracket match.
    fn highlight(&self, line: &str, cursor: usize) -> StyledText {
        let names = self.names.lock().expect("name-set mutex not poisoned");
        highlight::styled_input_with_context(
            line,
            cursor,
            self.palette,
            names.expression_parse_context.as_deref(),
            names.expression_module.as_deref(),
        )
    }
}

/// Show a dim continuation. Right and Tab accept it. Tab opens the menu when a choice remains.
pub struct ReplHinter {
    names: Arc<Mutex<NameSet>>,
    /// The unformatted hint computed by the last [`Hinter::handle`] call
    /// — the text reedline commits when the user accepts the hint.
    current_hint: String,
}

impl ReplHinter {
    /// Construct a hinter backed by `names`. The REPL keeps a clone of
    /// the same `Arc` (shared with the completer).
    pub fn new(names: Arc<Mutex<NameSet>>) -> Self {
        Self {
            names,
            current_hint: String::new(),
        }
    }

    fn predict(&self, line: &str, pos: usize) -> Option<String> {
        if pos != line.len() || line.trim().is_empty() {
            return None;
        }
        let names = self.names.lock().expect("name-set mutex not poisoned");
        complete(&names, &AstScopeProvider::new(&names), line, pos)
            .inline_suffix(line, pos)
            .map(str::to_owned)
    }
}

/// Supply just the missing delimiters for the parser, retaining every
/// written byte. The placeholder represents the argument being started.
fn call_prefix(prefix: &str) -> Option<(String, u32)> {
    use crate::pass::tree_skeleton::{GroupKind, SkeletonNode};
    let file = crate::pass::parser::lex_and_build(prefix).ok()?;
    if file
        .trailing_trivia
        .last()
        .is_some_and(|t| !matches!(t, crate::pass::lexer::Trivia::Newline))
    {
        return None;
    }
    let mut nodes = file.children.as_slice();
    let mut closers = Vec::new();
    let mut paren = None;
    while let Some(SkeletonNode::Group {
        open,
        kind,
        children,
        close: None,
        ..
    }) = nodes.last()
    {
        paren = (*kind == GroupKind::Paren).then_some(open.span.start);
        closers.push(match kind {
            GroupKind::Paren => ')',
            GroupKind::Brace => '}',
            GroupKind::Square => ']',
        });
        nodes = children;
    }
    let open = paren?;
    let mut text = prefix.to_owned();
    if nodes.is_empty()
        || matches!(nodes.last(), Some(SkeletonNode::Leaf(t)) if t.kind == TokenKind::Comma)
    {
        text.push_str("()");
    }
    text.extend(closers.into_iter().rev());
    Some((text, open))
}

fn call_hint(names: &NameSet, line: &str, pos: usize, color: bool) -> Option<String> {
    use crate::pass::parser::{KeywordRole, probe_prompt, probe_tooling};

    let start = crate::repl_core::completion::expression_input_start(line)?;
    let prefix = line.get(start..pos)?;
    let (text, open) = call_prefix(prefix)?;
    let cursor = Some(prefix.len() as u32);
    let context = names.expression_parse_context.as_deref();
    let inspect = |source| {
        if start == 0 {
            probe_prompt(source, cursor, context)
        } else {
            probe_tooling(source, None, cursor, context)
        }
    };
    let mut statement;
    let mut probe = inspect(text.as_str());
    // A let initializer needs a following statement, even in a function
    // body. Supply it only at the end or a brace added for display.
    if let Some(at) = probe
        .parse_error
        .as_ref()
        .map(|e| e.diag().0.start as usize)
        && at >= prefix.len()
        && (at == text.len() || text.as_bytes().get(at) == Some(&b'}'))
        && probe.facts.keywords.iter().any(|keyword| {
            keyword.role == KeywordRole::Declaration
                && prefix.get(keyword.span.start as usize..keyword.span.end as usize) == Some("let")
        })
    {
        statement = text.clone();
        statement.insert_str(at, "\n;\n()");
        probe = inspect(statement.as_str());
    }
    let hint = crate::lsp::signature_help::prompt_signature(
        &probe,
        open,
        names.expression_module.as_deref(),
        &|name| names.expression_provider(name),
        &names.expression_values,
        |head| AstScopeProvider::new(names).call_signature(probe.source, head, start == 0),
    )?;
    let label = hint.signature.label.as_str();
    let Some(active) = hint.active else {
        return Some(if color {
            format!("  {}", nu_ansi_term::Style::new().dimmed().paint(label))
        } else {
            format!("  {label}")
        });
    };
    let before = &label[..active.start];
    let after = &label[active.end..];
    let param = &label[active];
    Some(if color {
        let faint = nu_ansi_term::Style::new().dimmed();
        let focus = nu_ansi_term::Style::new().bold().underline();
        format!(
            "  {}{}{}",
            faint.paint(before),
            focus.paint(param),
            faint.paint(after)
        )
    } else {
        format!("  {before}⟨{param}⟩{after}")
    })
}

impl Hinter for ReplHinter {
    fn handle(
        &mut self,
        line: &str,
        pos: usize,
        _history: &dyn History,
        use_ansi_coloring: bool,
        _cwd: &str,
    ) -> String {
        let hint = self.predict(line, pos);
        let offer_menu = hint.is_some();
        self.current_hint = hint.unwrap_or_default();
        // Signature help is display-only. Never put it in the insertion
        // buffer consumed by complete_hint or next_hint_token.
        if self.current_hint.is_empty()
            && line.get(..pos).is_some_and(|s| s.contains('('))
            && let Some(hint) = call_hint(
                &self.names.lock().expect("name-set mutex not poisoned"),
                line,
                pos,
                use_ansi_coloring,
            )
        {
            return hint;
        }

        if !offer_menu {
            return String::new();
        }
        let shown = if self.current_hint.is_empty() {
            "  [Tab for completions]".to_owned()
        } else {
            format!("{}  [Tab to complete]", self.current_hint)
        };
        if use_ansi_coloring {
            nu_ansi_term::Style::new().dimmed().paint(shown).to_string()
        } else {
            shown
        }
    }

    fn complete_hint(&self) -> String {
        self.current_hint.clone()
    }

    fn next_hint_token(&self) -> String {
        self.current_hint.clone()
    }
}

/// The reedline [`Validator`] for the REPL — the multi-line gate.
///
/// reedline calls [`Validator::validate`] on every `Enter`. An
/// [`ValidationResult::Incomplete`] keeps the buffer open and renders the
/// continuation prompt for the next line; a [`ValidationResult::Complete`]
/// submits the whole (possibly multi-line) buffer in one go.
///
/// The continuation decision is exactly [`input_is_complete`], the
/// bracket / string-literal balance predicate the [`ReplHinter`] also
/// consults to suppress speculative ghost text. Sharing the one
/// predicate keeps the validator and the hinter from drifting on what
/// "complete" means. A well-formed single-line command (`:t foo`) has
/// balanced brackets, so it reports complete and submits on the first
/// `Enter`; only a command whose argument genuinely opens a bracket —
/// `:normalize if(true) {` — continues.
pub struct ReplValidator;

impl Validator for ReplValidator {
    fn validate(&self, line: &str) -> ValidationResult {
        if input_is_complete(line) {
            ValidationResult::Complete
        } else {
            ValidationResult::Incomplete
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repl_core::completion::{ItemEntry, ItemKind, ModuleEntry};

    fn completer_with(set: NameSet) -> ReplCompleter {
        ReplCompleter::new(Arc::new(Mutex::new(set)))
    }

    #[test]
    fn recursive_annotations_have_no_owner_in_terminal_prompts() {
        let mut completer = completer_with(NameSet::default());
        for input in [
            "recur(",
            "recur(cont, ",
            ".() { recur(",
            ":normalize recur(",
        ] {
            assert!(
                completer
                    .complete(input, input.len())
                    .suggestions()
                    .is_empty(),
                "{input}"
            );
        }
    }

    #[test]
    fn numbered_binding_completion_shadows_the_entire_earlier_family() {
        let mut completer = completer_with(NameSet::default());
        for prefix in ["", ":normalize "] {
            let input = format!("{prefix}.() {{ let .x. = (); x3; let .x. = (); x");
            let result = completer.complete(&input, input.len());
            let suggestions = result.suggestions();
            let numbered: Vec<_> = suggestions
                .iter()
                .filter(|item| item.value.starts_with('x'))
                .collect();
            assert_eq!(numbered.len(), 1, "{suggestions:?}");
            assert_eq!(numbered[0].value, "x1");
            assert_eq!(numbered[0].span, Span::new(input.len() - 1, input.len()));
            assert!(!validates_complete(&input));
            assert!(validates_complete(&format!("{input}1 }}")));
        }
    }

    #[test]
    fn type_only_lambda_completion_and_validation_keep_written_binders() {
        let mut completer = completer_with(NameSet {
            current_module_src: Some("mod app; type Existing = .;".to_owned()),
            ..NameSet::default()
        });
        for prefix in ["", ":normalize "] {
            for (expression, expected) in [
                (".[", vec![]),
                (".[B", vec![]),
                (".[B] -> ", vec!["B", "Existing"]),
                (".[B] { .(value: ", vec!["B", "Existing"]),
            ] {
                let input = format!("{prefix}{expression}");
                let result = completer.complete(&input, input.len());
                let suggestions = result.suggestions();
                let mut labels: Vec<_> =
                    suggestions.iter().map(|item| item.value.as_str()).collect();
                labels.sort_unstable();
                assert_eq!(labels, expected, "{input}: {suggestions:?}");
                for suggestion in suggestions {
                    assert_eq!(suggestion.span, Span::new(input.len(), input.len()));
                }
            }
        }
        assert!(!validates_complete(":type .[B"));
        assert!(!validates_complete(":type .[B] {"));
        assert!(validates_complete(":type .[B] { () }"));
        assert!(validates_complete(":normalize .[B] { () }(.)"));
    }

    #[test]
    fn route_preserves_trailing_label_replacement_and_keyword_description() {
        let completer = completer_with(NameSet {
            current_module_src: Some("mod app; macro choose : (. & .) -> . { block product; block product otherwise; impl implementation }".to_owned()),
            ..NameSet::default()
        });
        let input = "choose { () } oth";
        let suggestions = completer.route(input, input.len());
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].value, "otherwise");
        assert_eq!(suggestions[0].span, Span::new(input.len() - 3, input.len()));
        assert_eq!(
            suggestions[0].description.as_deref(),
            Some("trailing block label")
        );
    }

    /// A one-item name set for the reedline-mapping assertions: a public
    /// `fn add_i32` in `demo/main`, plus an unloaded module `demo/main`.
    fn mapping_set() -> NameSet {
        NameSet {
            modules: vec![ModuleEntry {
                path: "demo/main".to_owned(),
                item_count: 1,
                import_count: 0,
                is_loaded: true,
            }],
            items: vec![ItemEntry {
                short_name: "add_i32".to_owned(),
                fqn: "demo/main.add_i32".to_owned(),
                kind: ItemKind::Fn,
                source_module: "demo/main".to_owned(),
                vis_pub: true,
            }],
            ..NameSet::default()
        }
    }

    #[test]
    fn route_maps_span_and_description() {
        // The reedline `Suggestion` carries the core candidate's
        // replacement span and description column verbatim.
        let completer = completer_with(mapping_set());
        let suggestion = completer
            .route(":t add", ":t add".len())
            .into_iter()
            .find(|s| s.value == "add_i32")
            .expect("add_i32 offered");
        assert_eq!(suggestion.span, Span::new(":t ".len(), ":t add".len()));
        assert_eq!(
            suggestion.description,
            Some("pub fn — demo/main".to_owned())
        );
        assert!(!suggestion.append_whitespace);
    }

    #[test]
    fn route_maps_match_indices() {
        // The fuzzy match's char positions reach the reedline suggestion,
        // for the menu's underline.
        let completer = completer_with(mapping_set());
        let suggestion = completer
            .route(":t i32", ":t i32".len())
            .into_iter()
            .find(|s| s.value == "add_i32")
            .expect("add_i32 offered as a substring match");
        assert_eq!(suggestion.match_indices, Some(vec![4, 5, 6]));
    }

    #[test]
    fn route_command_at_line_start_maps_span() {
        let completer = completer_with(NameSet::default());
        let suggestions = completer.route(":en", 3);
        assert_eq!(suggestions[0].span.start, 0);
        assert!(suggestions.iter().any(|s| s.value == ":enter"));
    }

    #[test]
    fn highlighter_styles_colored_segments_for_truecolor_palette() {
        let hl = ReplHighlighter::new(
            Palette::truecolor(),
            Arc::new(Mutex::new(NameSet::default())),
        );
        let styled = hl.highlight("scope { () }", 0);
        assert!(
            styled
                .buffer
                .iter()
                .any(|(style, _)| *style != nu_ansi_term::Style::new()),
            "expected a coloured segment: {:?}",
            styled.buffer
        );
        let declaration = hl.highlight("fn x", 0);
        assert!(
            declaration
                .buffer
                .iter()
                .any(|(style, text)| text == "fn" && *style != nu_ansi_term::Style::new())
        );
        let ordinary = hl.highlight("fn", 0);
        assert!(
            ordinary
                .buffer
                .iter()
                .all(|(style, _)| *style == nu_ansi_term::Style::new())
        );
        assert_eq!(
            ordinary
                .buffer
                .iter()
                .map(|(_, text)| text.as_str())
                .collect::<String>(),
            "fn"
        );
        let joined: String = styled.buffer.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(joined, "scope { () }");
    }

    #[test]
    fn highlighter_uses_session_scope_and_retracts_after_module_change() {
        let names = Arc::new(Mutex::new(NameSet {
            expression_module: Some(Arc::new(
                crate::pass::parser::parse("mod app; import provider {macro build as selected}")
                    .unwrap(),
            )),
            ..Default::default()
        }));
        let highlighter = ReplHighlighter::new(Palette::truecolor(), names.clone());
        let macro_style = Palette::truecolor()
            .style_for_kind_reedline(crate::tokens::TokenKind::EntityNameMacro)
            .unwrap();
        let line = ":normalize .() { selected(()); (.(selected: . -> .) { selected(()) })(.(x: .) { x }) }()";
        let styled = highlighter.highlight(line, 0);
        assert_eq!(
            styled
                .buffer
                .iter()
                .filter(|(style, text)| text == "selected" && *style == macro_style)
                .count(),
            1,
            "{:?}",
            styled.buffer
        );
        let incomplete = highlighter.highlight(":normalize .(selected: . -> .) { selected(", 0);
        assert!(
            !incomplete
                .buffer
                .iter()
                .any(|(style, text)| text == "selected" && *style == macro_style),
            "{:?}",
            incomplete.buffer
        );
        names.lock().unwrap().expression_module = Some(Arc::new(
            crate::pass::parser::parse("mod app; fn selected(x: .) { x }").unwrap(),
        ));
        let styled = highlighter.highlight(":normalize selected(())", 0);
        assert!(
            !styled
                .buffer
                .iter()
                .any(|(style, text)| text == "selected" && *style == macro_style),
            "{:?}",
            styled.buffer
        );
        names.lock().unwrap().expression_module = None;
        let styled = highlighter.highlight(":normalize selected(())", 0);
        assert!(
            !styled
                .buffer
                .iter()
                .any(|(style, text)| text == "selected" && *style == macro_style),
            "{:?}",
            styled.buffer
        );
    }

    #[test]
    fn highlighter_unstyled_for_plain_palette() {
        let hl = ReplHighlighter::new(Palette::plain(), Arc::new(Mutex::new(NameSet::default())));
        let styled = hl.highlight("fn x", 0);
        assert_eq!(styled.buffer.len(), 1);
        assert_eq!(styled.buffer[0].0, nu_ansi_term::Style::new());
        assert_eq!(styled.buffer[0].1, "fn x");
    }

    fn hinter_with(set: NameSet) -> ReplHinter {
        ReplHinter::new(Arc::new(Mutex::new(set)))
    }

    #[test]
    fn qualified_operator_completion_and_hint_insert_the_whole_selector() {
        let names = imported_bracket_operator_names();
        let shared = Arc::new(Mutex::new(names));
        let completer = ReplCompleter::new(shared.clone());
        let hinter = ReplHinter::new(shared);
        let line = ":sig app/syntax.(op_var [*";
        let choices = completer.route(line, line.len());
        let selected = choices
            .iter()
            .find(|choice| choice.value == "app/syntax.(op_var [* *])")
            .unwrap();
        assert_eq!(selected.span, Span::new(5, line.len()));
        assert_eq!(hint_for(&hinter, line), " *])");
        assert_eq!(
            format!("{line}{}", hint_for(&hinter, line)),
            format!(":sig {}", selected.value)
        );
    }

    fn hint_for(hinter: &ReplHinter, line: &str) -> String {
        hinter.predict(line, line.len()).unwrap_or_default()
    }

    fn validates_complete(line: &str) -> bool {
        matches!(ReplValidator.validate(line), ValidationResult::Complete)
    }

    fn imported_bracket_operator_names() -> NameSet {
        let root = std::path::PathBuf::from("/kio-repl-tests/bracket-operator-context");
        let mut files = std::collections::BTreeMap::new();
        files.insert(
            root.join("app.pkg.kio"),
            "pkg app;\n\nbridge {\n  app/**;\n}\n".to_owned(),
        );
        files.insert(
            root.join("src/app/syntax.kio"),
            "mod app/syntax;\n\
             import __comptime__;\n\
             pure fn implementation(_ct: __Comptime__, _source: __Type__, value: __Checked_term__) -> __Checked_term__ { value }\n\
             pub macro identity : [Source] Source -> Source { impl implementation; };\n\
             pub fn bracket(left: ., right: .) -> . { left }\n\
             pub fn empty() -> . { () }\n\
             pub op_var [* *] { foldl bracket empty }\n"
                .to_owned(),
        );
        files.insert(
            root.join("src/app/main.kio"),
            "mod app/main;\n\
             import app/syntax {op_var [* *]; macro identity as selected}\n\
             pub fn run() -> . { [* (), () *] }\n"
                .to_owned(),
        );
        let mut session = crate::repl_core::session::Session::new_in_memory(root, files);
        let loaded = crate::repl_core::commands::Command::Enter("app/main".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(
            loaded.output.contains("entered app/main"),
            "{}",
            loaded.output
        );
        let names = NameSet::from_session(&session);
        assert!(names.expression_parse_context.is_some());
        names
    }

    #[test]
    fn highlighter_preserves_imported_operator_context_with_macro_scope() {
        let names = Arc::new(Mutex::new(imported_bracket_operator_names()));
        let highlighter = ReplHighlighter::new(Palette::truecolor(), names);
        let input = ":normalize selected([* (), () *])";
        let styled = highlighter.highlight(input, 0);
        let expected = Palette::truecolor()
            .style_for_kind_reedline(crate::tokens::TokenKind::EntityNameMacroReference)
            .unwrap();
        assert!(
            styled
                .buffer
                .iter()
                .any(|(style, text)| text == "selected" && *style == expected)
        );
    }

    #[test]
    fn validator_completes_single_line_command() {
        assert!(validates_complete(":t foo"));
        assert!(validates_complete(":enter pkg/a"));
        assert!(validates_complete(":source run"));
    }

    #[test]
    fn validator_completes_single_line_expression() {
        assert!(validates_complete("1 + 2"));
        assert!(validates_complete("factorial(3)"));
    }

    #[test]
    fn validator_marks_unclosed_brace_incomplete() {
        assert!(!validates_complete("if(true) {"));
        assert!(!validates_complete(":normalize if(true) {"));
    }

    #[test]
    fn validator_marks_unclosed_paren_incomplete() {
        assert!(!validates_complete("factorial(3"));
        assert!(!validates_complete(":t foo(x"));
    }

    #[test]
    fn validator_balances_source_local_square_frames() {
        for input in ["[", "[*", "[* value", "[* [**]", "[value,", "xs[0"] {
            assert!(!validates_complete(input), "{input}");
        }
        for input in ["[]", "[**]", "[* [**] *]", "[value, other]", "[* -1 *]"] {
            assert!(validates_complete(input), "{input}");
        }
        assert!(validates_complete(":normalize \"[*\""));
        assert!(validates_complete(":normalize () // [*"));
        assert!(!validates_complete("[* // ]\n value"));
        assert!(validates_complete("[* // ]\n value *]"));
    }

    #[test]
    fn validator_square_balance_is_independent_of_operator_context() {
        for line in [":t value + .[A", ":t lhs $ .[A", ":t [* .[A"] {
            assert!(!validates_complete(line), "{line}");
        }
    }

    #[test]
    fn highlighter_keeps_structural_brackets_distinct_from_operator_markers() {
        let highlighter = ReplHighlighter::new(
            Palette::truecolor(),
            Arc::new(Mutex::new(imported_bracket_operator_names())),
        );
        let styled = highlighter.highlight(":t [* .[A", 0);
        let bracket_styles: Vec<_> = styled
            .buffer
            .iter()
            .filter_map(|(style, text)| text.starts_with('[').then_some(*style))
            .collect();
        assert_eq!(bracket_styles.len(), 2, "{:?}", styled.buffer);
        let bracket_style = Palette::truecolor()
            .style_for_kind_reedline(crate::tokens::TokenKind::PunctuationBracket)
            .expect("structural bracket style");
        assert_eq!(bracket_styles, [bracket_style, bracket_style]);
        let marker_style = Palette::truecolor()
            .style_for_kind_reedline(crate::tokens::TokenKind::OperatorUser)
            .expect("operator marker style");
        assert!(
            styled
                .buffer
                .iter()
                .any(|(style, text)| text.contains('*') && *style == marker_style),
            "{:?}",
            styled.buffer
        );

        let fqn_command = highlighter.highlight(":enter .[A", 0);
        let fqn_bracket = fqn_command
            .buffer
            .iter()
            .find_map(|(style, text)| text.contains('[').then_some(*style))
            .expect("bracket segment");
        assert_eq!(fqn_bracket, bracket_styles[0]);
    }

    #[test]
    fn validator_completes_balanced_multiline() {
        let balanced = ":normalize if(true) {\n  ()\n} else {\n  ()\n}";
        assert!(validates_complete(balanced));
        let long = format!(":t {}", "wrap(".repeat(8) + "x" + &")".repeat(8));
        assert!(validates_complete(&long));
    }

    #[test]
    fn validator_completes_unlexable_input() {
        assert!(validates_complete("\x07"));
    }

    #[test]
    fn validator_marks_unterminated_string_incomplete() {
        assert!(!validates_complete(":normalize \"foo"));
        assert!(validates_complete(":normalize \"foo {\""));
    }

    #[test]
    fn hinter_returns_suffix_for_single_match() {
        let set = NameSet {
            items: vec![ItemEntry {
                short_name: "factorial".to_owned(),
                fqn: "exec_factorial/main.factorial".to_owned(),
                kind: ItemKind::Fn,
                source_module: "exec_factorial/main".to_owned(),
                vis_pub: true,
            }],
            ..NameSet::default()
        };
        let hinter = hinter_with(set);
        assert_eq!(hint_for(&hinter, ":t fac"), "torial");
    }

    #[test]
    fn hinter_returns_longest_common_suffix() {
        let set = NameSet {
            items: vec![
                ItemEntry {
                    short_name: "add_i32".to_owned(),
                    fqn: "demo/main.add_i32".to_owned(),
                    kind: ItemKind::Fn,
                    source_module: "demo/main".to_owned(),
                    vis_pub: true,
                },
                ItemEntry {
                    short_name: "add_f32".to_owned(),
                    fqn: "demo/main.add_f32".to_owned(),
                    kind: ItemKind::Fn,
                    source_module: "demo/main".to_owned(),
                    vis_pub: true,
                },
            ],
            ..NameSet::default()
        };
        let hinter = hinter_with(set);
        assert_eq!(hint_for(&hinter, ":t add_"), "");
        assert_eq!(hint_for(&hinter, ":t demo/main.a"), "dd_");
    }

    #[test]
    fn hinter_empty_above_threshold() {
        let items = (0..10)
            .map(|i| ItemEntry {
                short_name: format!("f{i}_helper"),
                fqn: format!("demo/main.f{i}_helper"),
                kind: ItemKind::Fn,
                source_module: "demo/main".to_owned(),
                vis_pub: true,
            })
            .collect();
        let hinter = hinter_with(NameSet {
            items,
            ..NameSet::default()
        });
        assert!(hint_for(&hinter, ":t f").is_empty());
    }

    #[test]
    fn hinter_empty_for_incomplete_input() {
        let set = NameSet {
            items: vec![ItemEntry {
                short_name: "xenon".to_owned(),
                fqn: "demo/main.xenon".to_owned(),
                kind: ItemKind::Fn,
                source_module: "demo/main".to_owned(),
                vis_pub: true,
            }],
            ..NameSet::default()
        };
        let hinter = hinter_with(set);
        assert!(hint_for(&hinter, ":normalize if(.t) {").is_empty());
        assert!(hint_for(&hinter, ":t foo(x").is_empty());
    }

    #[test]
    fn hinter_keeps_alias_names_in_declared_entity_commands() {
        let hinter = hinter_with(NameSet {
            items: vec![ItemEntry {
                short_name: "Field".to_owned(),
                fqn: "pkg/api.Field".to_owned(),
                kind: ItemKind::TypeAlias,
                source_module: "pkg/api".to_owned(),
                vis_pub: true,
            }],
            ..NameSet::default()
        });
        for command in [
            "t",
            "type",
            "pure",
            "doc",
            "signature",
            "source",
            "refs",
            "which",
        ] {
            assert_eq!(hint_for(&hinter, &format!(":{command} pkg/api.")), "Field");
        }
        assert_eq!(hint_for(&hinter, ":normalize pkg/api."), "");
        assert_eq!(hint_for(&hinter, "fi"), "");
    }

    #[test]
    fn hinter_respects_shape() {
        let set = NameSet {
            modules: vec![ModuleEntry {
                path: "other/main".to_owned(),
                item_count: 0,
                import_count: 0,
                is_loaded: false,
            }],
            items: vec![ItemEntry {
                short_name: "factorial".to_owned(),
                fqn: "exec_factorial/main.factorial".to_owned(),
                kind: ItemKind::Fn,
                source_module: "exec_factorial/main".to_owned(),
                vis_pub: true,
            }],
            ..NameSet::default()
        };
        let hinter = hinter_with(set);
        assert!(hint_for(&hinter, ":enter fac").is_empty());
    }

    #[test]
    fn hinter_empty_for_empty_word() {
        let set = NameSet {
            items: vec![ItemEntry {
                short_name: "foobar".to_owned(),
                fqn: "demo/main.foobar".to_owned(),
                kind: ItemKind::Fn,
                source_module: "demo/main".to_owned(),
                vis_pub: true,
            }],
            ..NameSet::default()
        };
        let hinter = hinter_with(set);
        assert!(hint_for(&hinter, ":t foo +").is_empty());
        assert!(hint_for(&hinter, "").is_empty());
    }

    #[test]
    fn hinter_predicts_command_spelling_at_line_start() {
        let hinter = hinter_with(NameSet::default());
        assert_eq!(hint_for(&hinter, ":en"), "ter");
    }

    #[test]
    fn hinter_predicts_in_scope_identifier_for_bare_expression() {
        // A bare expression line ghost-texts the in-scope identifier: one
        // matching item `factorial`, typing `1 + fac` predicts `torial`.
        let set = NameSet {
            current_module_src: Some("mod demo/main; fn factorial(x: .) -> . { x } fn add(x: ., y: .) -> . { x } op _ + _ { impl add; };".to_owned()),
            items: vec![ItemEntry {
                short_name: "factorial".to_owned(),
                fqn: "demo/main.factorial".to_owned(),
                kind: ItemKind::Fn,
                source_module: "demo/main".to_owned(),
                vis_pub: true,
            }],
            ..NameSet::default()
        };
        let hinter = hinter_with(set);
        assert_eq!(hint_for(&hinter, "1 + fac"), "torial");
    }

    #[test]
    fn hinter_predicts_in_scope_identifier_for_normalize_argument() {
        let set = NameSet {
            current_module_src: Some("mod demo/main; fn factorial(x: .) -> . { x }".to_owned()),
            items: vec![ItemEntry {
                short_name: "factorial".to_owned(),
                fqn: "demo/main.factorial".to_owned(),
                kind: ItemKind::Fn,
                source_module: "demo/main".to_owned(),
                vis_pub: true,
            }],
            ..NameSet::default()
        };
        let hinter = hinter_with(set);
        assert_eq!(hint_for(&hinter, ":normalize fac"), "torial");
    }

    #[test]
    fn hinter_predicts_module_path_under_load_shape() {
        let set = NameSet {
            modules: vec![ModuleEntry {
                path: "demo/main".to_owned(),
                item_count: 0,
                import_count: 0,
                is_loaded: false,
            }],
            ..NameSet::default()
        };
        let hinter = hinter_with(set);
        assert_eq!(hint_for(&hinter, ":enter demo/"), "main");
        assert_eq!(hint_for(&hinter, ":enter demo."), "");
    }

    #[test]
    fn hinter_stores_hint_for_accept_path() {
        let set = NameSet {
            items: vec![ItemEntry {
                short_name: "factorial".to_owned(),
                fqn: "demo/main.factorial".to_owned(),
                kind: ItemKind::Fn,
                source_module: "demo/main".to_owned(),
                vis_pub: true,
            }],
            ..NameSet::default()
        };
        let mut hinter = hinter_with(set);
        let shown = handle_no_color(&mut hinter, ":t fac");
        assert_eq!(shown, "torial  [Tab to complete]");
        assert_eq!(hinter.complete_hint(), "torial");
        assert_eq!(hinter.next_hint_token(), "torial");
    }

    #[test]
    fn hinter_dims_the_shown_hint_under_colour() {
        let set = NameSet {
            items: vec![ItemEntry {
                short_name: "factorial".to_owned(),
                fqn: "demo/main.factorial".to_owned(),
                kind: ItemKind::Fn,
                source_module: "demo/main".to_owned(),
                vis_pub: true,
            }],
            ..NameSet::default()
        };
        let mut hinter = hinter_with(set);
        let history = hinter_history();
        let shown = hinter.handle(":t fac", ":t fac".len(), &history, true, "");
        assert!(
            shown.contains("\x1b["),
            "shown hint should be styled: {shown:?}"
        );
        assert!(
            shown.contains("torial"),
            "shown hint should carry the text: {shown:?}"
        );
        assert_eq!(hinter.complete_hint(), "torial");
    }

    /// A throwaway in-memory reedline history for driving `Hinter::handle`
    /// in a test (the trait method needs a `&dyn History`; the REPL's
    /// hinter never reads it, but the signature requires one).
    fn hinter_history() -> reedline::FileBackedHistory {
        reedline::FileBackedHistory::new(10).expect("in-memory history")
    }

    fn call_hinter() -> ReplHinter {
        let root = std::path::PathBuf::from("/kio-repl-tests/signature");
        let files = std::collections::BTreeMap::from([
            (
                root.join("demo.pkg.kio"),
                "pkg demo; bridge { demo/**; }".to_owned(),
            ),
            (
                root.join("src/demo/helpers.kio"),
                "mod demo/helpers; pub fn pick(first: ., second: .) { first }".to_owned(),
            ),
            (
                root.join("src/demo/main.kio"),
                "mod demo/main; import demo/helpers as h; import demo/helpers { fn pick as select }
              fn pair(left: ., right: .) { left }
              fn triple(first: ., middle: ., last: .) -> . { first }
              fn packed(value: . & .) -> . & . { value }
              fn tail(x: ., rest: . & .) { x }
              fn both(x: . & ., rest: . & .) -> . & . { x }
              type { Box: . { mk; get; }; };
              type Alias = Box;
              fn mk(channel: ., code: .) { channel }
              fn pattern((left: ., right: .), more: .) { left }
              fn named(item: (left: ., right: .), more: .) { right }
              host fn linked[A](value: A, fallback: A) -> A;
              pub(demo) fn scoped(one: ., two: .) { one }
              fn noted(first: . // note
                  , second: .) { first }
              fn units() -> . & . { ((), ()) }
              fn longer(first_long_symbol_for_head: ., second_long_symbol_for_body: ., third_long_symbol_for_tail: ., fourth_long_symbol_for_very_last: .) { fourth_long_symbol_for_very_last }
              fn chain(a: ., b: .)(c: .) -> . { c }
              fn staged[A](x:A)[B](y:B) -> B { y }
              fn nested(point: . & ., next: .) { next }"
                    .to_owned(),
            ),
        ]);
        let mut session = crate::repl_core::session::Session::new_in_memory(root, files);
        let entered = crate::repl_core::commands::Command::Enter("demo/main".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            crate::repl_core::highlight::Palette::plain(),
        );
        assert!(
            entered.output.contains("entered demo/main"),
            "{}",
            entered.output
        );
        hinter_with(NameSet::from_session(&session))
    }

    #[test]
    fn call_hints_highlight_arguments_without_committing_display_text() {
        let mut hinter = call_hinter();
        for (line, label) in [
            ("pair(", "⟨left: .⟩"),
            ("longer(", "⟨first_long_symbol_for_head: .⟩"),
            (
                "longer((), (), (), ",
                "⟨fourth_long_symbol_for_very_last: .⟩",
            ),
            ("().>chain(())(", "⟨c: .⟩"),
            ("pair((), ", "⟨right: .⟩"),
            ("pair // note\n((), ", "⟨right: .⟩"),
            ("fn examine(input: .) { pair(input, ", "⟨right: .⟩"),
            ("let selected = pair((), ", "⟨right: .⟩"),
            ("fn examine(input: .) { let v = pair(input, ", "⟨right: .⟩"),
            (".() { let v = pair((), ", "⟨right: .⟩"),
            (":t .() { let v = pair((), ", "⟨right: .⟩"),
            ("scoped(", "⟨one: .⟩"),
            ("scoped((), ", "⟨two: .⟩"),
            ("noted((), ", "⟨second: .⟩"),
            (":norm pair((), pair(", "⟨left: .⟩"),
            ("pair(pair((),()),", "⟨right: .⟩"),
            ("pair(\"a,b\", ", "⟨right: .⟩"),
            ("staged[.](())[.](", "⟨y: B⟩"),
            ("nested(((),()), ", "⟨next: .⟩"),
            ("select((), ", "⟨second: .⟩"),
            ("h.pick(", "⟨first: .⟩"),
            ("().>pair(", "⟨right: .⟩"),
            ("().>>pair(", "⟨left: .⟩"),
            ("pair((), // argument\n ", "⟨right: .⟩"),
            ("pair(\"λ,α\", ", "⟨right: .⟩"),
        ] {
            let shown = handle_no_color(&mut hinter, line);
            assert!(shown.contains(label), "{line} gave {shown:?}");
            assert_eq!(hinter.complete_hint(), "");
            assert_eq!(hinter.next_hint_token(), "");
        }
        let painted = hinter.handle("pair(", 5, &hinter_history(), true, "");
        assert!(
            painted.contains("\x1b[") && painted.contains("left: ."),
            "{painted:?}"
        );
        assert!(hinter.complete_hint().is_empty());
    }

    #[test]
    fn call_hints_compact_wrapped_parameters_and_stop_at_the_closer() {
        let mut hinter = call_hinter();
        assert_eq!(
            handle_no_color(&mut hinter, "noted((), "),
            "  fn noted(first: ., ⟨second: .⟩)"
        );
        assert_eq!(
            handle_no_color(&mut hinter, "units("),
            "  fn units() -> . & ."
        );
        assert_eq!(hinter.complete_hint(), "");
        assert_eq!(hinter.next_hint_token(), "");
        assert_eq!(handle_no_color(&mut hinter, "units()"), "");
        assert_eq!(handle_no_color(&mut hinter, "units((), "), "");
    }

    #[test]
    fn call_hints_follow_the_selected_declaration_and_its_parameter_groups() {
        let mut hinter = call_hinter();
        for (input, expected) in [
            ("mk(", "fn mk(⟨channel: .⟩, code: .)"),
            ("pattern(", "fn pattern(⟨(left: ., right: .)⟩, more: .)"),
            (
                "pattern(((), ()), ",
                "fn pattern((left: ., right: .), ⟨more: .⟩)",
            ),
            ("named(", "fn named(⟨item: (left: ., right: .)⟩, more: .)"),
            (
                "linked[.](",
                "host fn linked[A](⟨value: A⟩, fallback: A) -> A;",
            ),
        ] {
            assert_eq!(
                handle_no_color(&mut hinter, input).trim(),
                expected,
                "{input}"
            );
        }
        for input in ["Box.mk(", "Alias.mk("] {
            let hint = handle_no_color(&mut hinter, input);
            assert!(
                !hint.contains("channel"),
                "{input} borrowed the free function: {hint}"
            );
        }
    }

    #[test]
    fn call_hints_do_not_assign_a_product_tail_to_one_parameter() {
        let mut hinter = call_hinter();
        for input in [
            ".(rest: . & .) { triple((), rest",
            "fn grouped(rest: . & .) { triple((), rest",
            "triple((), units()",
            "triple((), unknown",
            "().>triple(unknown",
        ] {
            let shown = handle_no_color(&mut hinter, input);
            assert!(shown.contains("triple("), "{input} gave {shown:?}");
            assert!(!shown.contains('⟨'), "{input} gave {shown:?}");
            assert_eq!(hinter.complete_hint(), "");
        }
        for (input, expected) in [
            ("triple((), ", "⟨middle: .⟩"),
            ("triple((), ()", "⟨middle: .⟩"),
            ("().>triple(", "⟨middle: .⟩"),
            ("().>>triple(", "⟨first: .⟩"),
            (".(value: .) { triple((), value", "⟨middle: .⟩"),
            ("fn separate(value: .) { triple((), value", "⟨middle: .⟩"),
            ("triple((), triple((), (), ())", "⟨middle: .⟩"),
            ("triple((), (), unknown", "⟨last: .⟩"),
            ("().>>triple((), unknown", "⟨middle: .⟩"),
            ("packed((), ", "⟨value: . & .⟩"),
            ("tail((), (), ", "⟨rest: . & .⟩"),
            ("both(((), ()), (), ", "⟨rest: . & .⟩"),
            ("().>tail((), ", "⟨rest: . & .⟩"),
        ] {
            let shown = handle_no_color(&mut hinter, input);
            assert!(shown.contains(expected), "{input} gave {shown:?}");
        }
    }

    #[test]
    fn call_hints_follow_temporary_imports_and_scratch() {
        use crate::repl_core::{Prompt, commands::parse_command, session::Session};
        let root = std::path::PathBuf::from("/kio-repl-tests/signature-visit");
        let files = std::collections::BTreeMap::from([
            (
                root.join("demo.pkg.kio"),
                "pkg demo; bridge { demo/**; }".to_owned(),
            ),
            (
                root.join("src/demo/helpers.kio"),
                "mod demo/helpers; pub fn pick(first: ., second: .) { first }".to_owned(),
            ),
            (root.join("src/demo/main.kio"), "mod demo/main;".to_owned()),
        ]);
        let mut session = Session::new_in_memory(root, files);
        session
            .refresh()
            .unwrap_or_else(|e| panic!("{}", e.primary_error().error.diag().1));
        let mut prompt = Prompt::default();
        for input in [
            "fn alpha(one: ., two: .) { one }",
            "let beta = (((), ()), ());",
            "let duo = ((), ());",
            "let single = ();",
            ":enter demo/main",
            "import demo/helpers as z;",
            "import __scratch__ as s;",
        ] {
            let response =
                parse_command(input)
                    .unwrap()
                    .run(&mut session, &mut prompt, Palette::plain());
            assert!(
                !response.output.contains("error"),
                "{input}: {}",
                response.output
            );
        }
        let mut hinter = hinter_with(NameSet::from_session(prompt.scope(&session)));
        for (input, active) in [("z.pick(", "⟨first: .⟩"), ("s.alpha((), ", "⟨two: .⟩")] {
            let hint = handle_no_color(&mut hinter, input);
            assert!(hint.contains(active), "{input} gave {hint:?}");
        }
        assert!(!handle_no_color(&mut hinter, "s.beta(").contains('⟨'));
        let grouped = handle_no_color(&mut hinter, "s.alpha(s.duo");
        assert!(
            grouped.contains("alpha(") && !grouped.contains('⟨'),
            "{grouped}"
        );
        assert!(handle_no_color(&mut hinter, "s.alpha(s.single").contains("⟨one: .⟩"));
        parse_command(":leave")
            .unwrap()
            .run(&mut session, &mut prompt, Palette::plain());
        let mut hinter = hinter_with(NameSet::from_session(prompt.scope(&session)));
        assert!(!handle_no_color(&mut hinter, "beta(").contains('⟨'));
        assert!(handle_no_color(&mut hinter, "alpha(").contains("⟨one: .⟩"));
        let grouped = handle_no_color(&mut hinter, "alpha(duo");
        assert!(
            grouped.contains("alpha(") && !grouped.contains('⟨'),
            "{grouped}"
        );
        assert!(handle_no_color(&mut hinter, "alpha(single").contains("⟨one: .⟩"));
        assert!(!handle_no_color(&mut hinter, "z.pick(").contains('⟨'));
    }

    #[test]
    fn call_hints_respect_scope_and_input_boundaries() {
        let mut hinter = call_hinter();
        for line in [
            ":source pair(",
            "missing(",
            "pair((),())",
            "pair((), // pair(",
            "pair(((), ",
            "pair(((), ()",
            "pair(((), ())",
            ".(pair:. -> .) { pair(",
            "fn shadow(pair: . -> .) { pair(",
            ":norm fn examine(input: .) { pair(",
            "let pair = .(pair: . -> .) { pair(",
            "\"pair(",
            "pair(/*",
            "pair((), (), ",
            "packed((), (), ",
            "tail((), (), (), ",
            "nested(((), ()), (), ",
        ] {
            let hint = handle_no_color(&mut hinter, line);
            assert!(!hint.contains('⟨'), "{line} gave {hint:?}");
        }
    }

    /// Drive `Hinter::handle` with colour off and return the shown hint.
    fn handle_no_color(hinter: &mut ReplHinter, line: &str) -> String {
        let history = hinter_history();
        hinter.handle(line, line.len(), &history, false, "")
    }

    #[test]
    fn hinter_strict_prefix_command_pool_rejects_fuzzy() {
        // The completion *menu* fuzzy-matches (`:srce` finds `:source`),
        // but the hinter's strict-prefix pool does not — the asymmetry is
        // intentional.
        let hinter = hinter_with(NameSet::default());
        assert_eq!(hint_for(&hinter, ":srce"), "");
        assert_eq!(hint_for(&hinter, ":en"), "ter");
    }

    #[test]
    fn menu_cue_is_display_only_even_without_a_shared_suffix() {
        let mut hinter = hinter_with(NameSet::default());
        assert_eq!(handle_no_color(&mut hinter, ":"), "  [Tab for completions]");
        assert_eq!(hinter.complete_hint(), "");
        assert_eq!(hinter.next_hint_token(), "");
        assert_eq!(handle_no_color(&mut hinter, ""), "");
        assert_eq!(handle_no_color(&mut hinter, "  "), "");
    }

    #[test]
    fn input_is_complete_balances_brackets() {
        assert!(input_is_complete(""));
        assert!(input_is_complete(":t foo"));
        assert!(input_is_complete(":t foo(x)"));
        assert!(input_is_complete(":normalize if(true) { a } else { a }"));
        assert!(input_is_complete(
            ":normalize if(true) {\n  ()\n} else {\n  ()\n}"
        ));
        assert!(!input_is_complete(":normalize if(true) {"));
        assert!(!input_is_complete(":t foo("));
        assert!(!input_is_complete(":t a[b"));
        assert!(input_is_complete(":t foo)"));
    }

    #[test]
    fn input_is_complete_balances_frames_and_forall_binders() {
        assert!(input_is_complete(":t .[A](x) { x }"));
        assert!(input_is_complete(":t .[*F][**G](f) { f }"));
        assert!(!input_is_complete(":t .["));
        assert!(!input_is_complete(":t .[A"));
        assert!(!input_is_complete(":t .[*F"));
        assert!(!input_is_complete(":t value + .[A"));
        assert!(!input_is_complete(":t a [ B"));
        assert!(!input_is_complete(":t a [! b"));
        assert!(!input_is_complete(":t ["));
        assert!(!input_is_complete(":t .[! { [!1 }"));
        assert!(!input_is_complete(":t .[ { [1 }"));
        assert!(!input_is_complete(":enter .[A"));
        assert!(!input_is_complete(":source .[A"));
        assert!(!input_is_complete(":type .[A"));
        assert!(!input_is_complete(":norm .[A"));
    }

    #[test]
    fn input_is_complete_handles_string_literals() {
        assert!(input_is_complete(":normalize \"foo {\""));
        assert!(input_is_complete(":normalize \"((([\""));
        assert!(!input_is_complete(":normalize \"foo"));
        assert!(input_is_complete(":normalize \"foo\nbar"));
    }

    #[test]
    fn input_is_complete_treats_unlexable_as_complete() {
        assert!(input_is_complete("\x07"));
    }

    #[test]
    fn is_unterminated_string_at_eof_distinguishes_lex_errors() {
        let eof = lex("\"foo").expect_err("unterminated string at EOF errors");
        assert!(eof.is_unterminated_string_at_eof());
        let (span, message) = eof.diag();
        assert!(!crate::error::Error::parse(span, message).is_unterminated_string_at_eof());
        let nl = lex("\"foo\nbar").expect_err("newline-broken string errors");
        assert!(!nl.is_unterminated_string_at_eof());
        let other = lex("\x07").expect_err("control byte errors");
        assert!(!other.is_unterminated_string_at_eof());
    }
}

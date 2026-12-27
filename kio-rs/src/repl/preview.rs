//! One checker per terminal. Edits replace the pending input while an
//! in-flight check finishes. Neither typing nor submitting waits for it.

use crate::repl_core::{expr_query::PreviewScope, highlight::Palette};
use std::{
    sync::{
        Arc, Mutex,
        mpsc::{self, RecvTimeoutError},
    },
    time::Duration,
};

#[derive(Clone)]
pub(super) struct Preview {
    state: Arc<Mutex<State>>,
    changed: mpsc::SyncSender<()>,
}

#[derive(Default)]
struct State {
    revision: u64,
    scope: Option<Arc<PreviewScope>>,
    input: String,
    answer: Option<String>,
}

impl State {
    fn edit(&mut self, input: &str) {
        self.revision += 1;
        self.answer = None;
        self.input.clear();
        self.input.push_str(input);
    }

    fn accept(&mut self, revision: u64, answer: String) -> bool {
        if self.revision != revision {
            return false;
        }
        self.answer = Some(answer);
        true
    }
}

impl Preview {
    pub(super) fn start(repaint: reedline::RepaintSignal, palette: Palette) -> Option<Self> {
        Self::spawn(palette, move || repaint.request_repaint())
    }

    fn spawn(palette: Palette, mut repaint: impl FnMut() + Send + 'static) -> Option<Self> {
        let state = Arc::new(Mutex::new(State::default()));
        let (changed, events) = mpsc::sync_channel(1);
        let worker = Arc::clone(&state);
        std::thread::Builder::new()
            .name("repl-preview".into())
            .stack_size(crate::worker_stack_bytes())
            .spawn(move || {
                while events.recv().is_ok() {
                    loop {
                        match events.recv_timeout(Duration::from_millis(300)) {
                            Ok(()) => continue,
                            Err(RecvTimeoutError::Disconnected) => return,
                            Err(RecvTimeoutError::Timeout) => break,
                        }
                    }
                    let (revision, scope, input) = {
                        let state = worker.lock().unwrap();
                        (state.revision, state.scope.clone(), state.input.clone())
                    };
                    let Some(scope) = scope else { continue };
                    let mut started = false;
                    let answer = scope.check_with_progress(&input, palette, || {
                        started = worker
                            .lock()
                            .unwrap()
                            .accept(revision, "Checking…".to_owned());
                        if started {
                            repaint();
                        }
                        started
                    });
                    // Syntax errors can be ready before type checking starts.
                    if (started || answer.is_some())
                        && worker
                            .lock()
                            .unwrap()
                            .accept(revision, answer.unwrap_or_default())
                    {
                        repaint();
                    }
                }
            })
            .ok()?;
        Some(Self { state, changed })
    }

    pub(super) fn begin(&self, scope: Option<PreviewScope>) {
        let mut state = self.state.lock().unwrap();
        state.edit("");
        state.scope = scope.map(Arc::new);
    }
}

impl reedline::StatusLine for Preview {
    fn status(&mut self, input: &str, _pos: usize, _columns: u16, _color: bool) -> String {
        let mut state = self.state.lock().unwrap();
        if state.input != input {
            state.edit(input);
            if !input.trim().is_empty() && !input.trim_start().starts_with(':') {
                // One notification suffices: the worker reads the newest text.
                let _ = self.changed.try_send(());
            }
        }
        state.answer.clone().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_while_the_background_check_is_busy_keeps_only_the_latest_input() {
        use crate::repl_core::{Prompt, session::Session};
        use reedline::StatusLine;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut session = Session::new_in_memory(
            root.to_owned(),
            [
                (
                    root.join("demo.pkg.kio"),
                    "pkg demo; bridge { main; }".to_owned(),
                ),
                (
                    root.join("src/main.kio"),
                    "mod main; fn pair(a: ., b: .) { () }".to_owned(),
                ),
                (
                    root.join("src/other.kio"),
                    "mod other; fn pair(a: .) -> . & . { (a, a) }".to_owned(),
                ),
            ]
            .into(),
        );
        session.refresh().unwrap();
        let mut prompt = Prompt::default();
        crate::repl_core::commands::parse_command(":enter main")
            .unwrap()
            .run(&mut session, &mut prompt, Palette::plain());
        assert_eq!(session.current(), Some("main"));
        let (paint, painted) = mpsc::channel();
        let (resume, wait) = mpsc::channel();
        let mut preview = Preview::spawn(Palette::plain(), move || {
            let _ = paint.send(std::thread::current().id());
            // Hold every repaint so a stale answer cannot be overwritten
            // by a newer one before the test observes it.
            let _ = wait.recv();
        })
        .unwrap();
        preview.begin(prompt.preview_scope(&session));
        let next = || {
            painted
                .recv_timeout(Duration::from_secs(30))
                .expect("worker notification")
        };
        assert_eq!(preview.status("pair(())", 8, 80, false), "");
        let worker = next();
        assert_ne!(worker, std::thread::current().id());
        assert_eq!(preview.status("pair(())", 0, 80, false), "Checking…");
        assert_eq!(preview.status("()", 2, 80, false), "");
        assert_eq!(preview.status("((), ())", 8, 80, false), "");
        resume.send(()).unwrap();
        assert_eq!(next(), worker);
        assert_eq!(preview.status("((), ())", 2, 80, false), "Checking…");
        resume.send(()).unwrap();
        assert_eq!(next(), worker);
        assert_eq!(preview.status("((), ())", 2, 80, false), "type  . & .");
        resume.send(()).unwrap();

        // The same text is an arity error in main and a pair in other.
        // Change modules while the old check is blocked at its first repaint.
        let input = "pair(())";
        assert_eq!(preview.status(input, input.len(), 80, false), "");
        assert_eq!(next(), worker);
        assert_eq!(preview.status(input, input.len(), 80, false), "Checking…");
        preview.begin(None);
        crate::repl_core::commands::parse_command(":enter other")
            .unwrap()
            .run(&mut session, &mut prompt, Palette::plain());
        assert_eq!(session.current(), Some("other"));
        preview.begin(prompt.preview_scope(&session));
        assert_eq!(preview.status(input, input.len(), 80, false), "");
        resume.send(()).unwrap();
        assert_eq!(next(), worker);
        assert_eq!(preview.status(input, input.len(), 80, false), "Checking…");
        resume.send(()).unwrap();
        assert_eq!(next(), worker);
        assert_eq!(preview.status(input, input.len(), 80, false), "type  . & .");
        resume.send(()).unwrap();

        // Parsing alone can publish a diagnosis without a Checking… repaint.
        let syntax = "pair() foo";
        assert_eq!(preview.status(syntax, syntax.len(), 80, false), "");
        assert_eq!(next(), worker);
        assert_eq!(
            preview.status(syntax, syntax.len(), 80, false),
            "error[parse-error]  unexpected token after the expression"
        );
        resume.send(()).unwrap();
    }

    #[test]
    fn editing_back_to_the_same_input_does_not_revalidate_a_stale_answer() {
        let mut state = State::default();
        state.edit("f(())");
        let first = state.revision;
        state.edit("");
        state.edit("f(())");
        assert!(!state.accept(first, "wrong".into()));
        assert!(state.answer.is_none());
        assert!(state.accept(state.revision, "type  .".into()));
        state.edit("");
        assert!(state.answer.is_none());
    }
}

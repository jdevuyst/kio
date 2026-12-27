//! Reedline draws the menu. A first Tab can finish the
//! current prefix without opening a menu or consuming the following Enter.
use reedline::{
    Completer, Editor, IdeMenu, InputMode, LineBuffer, Menu, MenuBuilder, MenuEvent, MenuSettings,
    Painter, Suggestion, UndoBehavior,
};

use super::COMPLETION_MENU_NAME;
use crate::repl_core::completion::inline_suffix;

pub(super) fn completion_menu() -> impl Menu {
    CompletionMenu {
        selected: 0,
        menu: IdeMenu::default()
            .with_correct_cursor_pos(true)
            .with_min_description_width(0)
            .with_default_border()
            .with_padding(1)
            .with_max_completion_height(MENU_HEIGHT)
            .with_max_description_height(8)
            .with_max_description_width(62)
            .with_text_style(nu_ansi_term::Style::new())
            .with_selected_text_style(nu_ansi_term::Style::new().reverse().bold())
            .with_description_text_style(nu_ansi_term::Style::new())
            .with_name(COMPLETION_MENU_NAME)
            .with_marker("")
            .with_input_mode(InputMode::FullBuffer),
    }
}

const MENU_HEIGHT: u16 = 10;

struct CompletionMenu {
    menu: IdeMenu,
    selected: usize,
}

// edit_buffer snapshots before its closure. Record the completed edit
// and its final cursor position together, including for a one-Tab suffix.
fn commit(editor: &mut Editor, edit: impl FnOnce(&mut LineBuffer)) {
    editor.edit_buffer(edit, UndoBehavior::NoOp);
    editor.edit_buffer(|_| {}, UndoBehavior::CreateUndoPoint);
}

impl Menu for CompletionMenu {
    fn can_quick_complete(&self) -> bool {
        false
    }

    fn can_partially_complete(
        &mut self,
        _updated: bool,
        editor: &mut Editor,
        completer: &mut dyn Completer,
    ) -> bool {
        // Opening clears the results. Subsequent Tabs navigate the open menu.
        if !self.get_values().is_empty() {
            return false;
        }
        self.update_values(editor, completer);
        let Some(first) = self.get_values().first() else {
            self.menu_event(MenuEvent::Deactivate);
            return false;
        };
        // Compute from the actual buffer, even if Tab arrived before repaint.
        let Some(suffix) = inline_suffix(
            editor.get_buffer(),
            editor.line_buffer().insertion_point(),
            first.span.start..first.span.end,
            self.get_values().iter().map(|s| s.value.as_str()),
        )
        .filter(|s| !s.is_empty()) else {
            return false;
        };
        commit(editor, |b| b.insert_str(suffix));
        self.menu_event(MenuEvent::Deactivate);
        true
    }

    fn menu_event(&mut self, event: MenuEvent) {
        // Reedline can batch several keys before the next paint. Apply
        // navigation now so Enter accepts the last choice in the batch.
        let len = self.get_values().len();
        let page = MENU_HEIGHT as usize - 2; // exclude the borders
        match event {
            // Opening requests partial completion, which fills the menu.
            MenuEvent::Activate(_) => self.menu.handle_menu_event(&event),
            // Invalidate the old replacement range before the next key.
            MenuEvent::Edit(_) | MenuEvent::Deactivate => {
                self.menu.handle_menu_event(&MenuEvent::Deactivate);
            }
            _ if len == 0 => {}
            MenuEvent::NextElement | MenuEvent::MoveDown => {
                self.set_selection((self.selected + 1) % len)
            }
            MenuEvent::PreviousElement | MenuEvent::MoveUp => {
                self.set_selection((self.selected + len - 1) % len)
            }
            MenuEvent::NextPage => self.set_selection((self.selected + page).min(len - 1)),
            MenuEvent::PreviousPage => self.set_selection(self.selected.saturating_sub(page)),
            MenuEvent::MoveLeft | MenuEvent::MoveRight => {}
        }
    }

    fn update_working_details(
        &mut self,
        editor: &mut Editor,
        completer: &mut dyn Completer,
        painter: &Painter,
    ) {
        self.menu = std::mem::take(&mut self.menu)
            .with_max_completion_width(painter.screen_width().saturating_sub(2).min(50));
        self.menu.update_working_details(editor, completer, painter);
        if self.get_values().is_empty() {
            self.menu_event(MenuEvent::Deactivate);
        }
    }

    fn settings(&self) -> &MenuSettings {
        self.menu.settings()
    }
    fn is_active(&self) -> bool {
        self.menu.is_active()
    }
    fn set_active(&mut self, active: bool) {
        self.menu.set_active(active);
    }
    fn clear_input(&mut self) {
        self.menu.clear_input();
    }
    fn update_values(&mut self, editor: &mut Editor, completer: &mut dyn Completer) {
        self.menu.update_values(editor, completer);
        self.selected = 0;
    }
    fn reset_position(&mut self) {
        self.menu.reset_position();
        self.selected = 0;
    }
    fn replace_in_buffer(&self, editor: &mut Editor) {
        let Some(first) = self.get_values().first() else {
            return;
        };
        if first.span.end <= editor.line_buffer().insertion_point() {
            return self.menu.replace_in_buffer(editor);
        }
        // The menu owns selection and stale-input checks. Its default
        // replacement moves the caret by the change in length, which
        // assumes the old caret was at the end of the replaced word.
        // All choices replace the same range. Keep the text after it
        // intact and commit only the final, UTF-8-aligned position.
        let Some(tail) = editor.get_buffer().get(first.span.end..) else {
            return;
        };
        let mut selected = Editor::default();
        selected.edit_buffer(|b| *b = editor.line_buffer().clone(), UndoBehavior::NoOp);
        self.menu.replace_in_buffer(&mut selected);
        let result = selected.get_buffer();
        if selected.line_buffer() == editor.line_buffer() {
            return;
        }
        let end = result
            .strip_suffix(tail)
            .expect("completion preserves the suffix")
            .len();
        commit(editor, |b| {
            b.clear_selection();
            b.set_buffer(result.to_owned());
            b.set_insertion_point(end);
        });
    }
    fn menu_required_lines(&self, columns: u16) -> u16 {
        self.menu.menu_required_lines(columns)
    }
    fn menu_string(&self, lines: u16, ansi: bool) -> String {
        self.menu.menu_string(lines, ansi)
    }
    fn min_rows(&self) -> u16 {
        self.menu.min_rows()
    }
    fn get_values(&self) -> &[Suggestion] {
        self.menu.get_values()
    }
    fn set_cursor_pos(&mut self, pos: (u16, u16)) {
        self.menu.set_cursor_pos(pos);
    }
    fn selection_at(&self, col: u16, row: u16, columns: u16, lines: u16) -> Option<usize> {
        self.menu.selection_at(col, row, columns, lines)
    }
    fn set_selection(&mut self, index: usize) {
        if index < self.get_values().len() {
            self.selected = index;
            self.menu.set_selection(index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repl::completion::{NameSet, ReplCompleter};
    use std::sync::{Arc, Mutex};

    #[test]
    fn accepting_in_the_middle_replaces_one_token_and_moves_after_it() {
        for (input, cursor, expected, after) in [
            (":entex pkg/a", 3, ":enter pkg/a", 6),
            (":enter pkg/a", 3, ":enter pkg/a", 6),
            (":ls -verbose pkg/a", 5, ":ls -v pkg/a", 6),
            (":ls　-verbose pkg/a", 7, ":ls　-v pkg/a", 8),
        ] {
            let mut menu = completion_menu();
            let mut completer = ReplCompleter::new(Arc::new(Mutex::new(NameSet::default())));
            let mut editor = Editor::default();
            editor.edit_buffer(
                |b| {
                    b.set_buffer(input.to_owned());
                    b.set_insertion_point(cursor);
                    b.set_selection_anchor(Some(input.len()));
                },
                UndoBehavior::CreateUndoPoint,
            );
            menu.menu_event(MenuEvent::Activate(false));
            menu.can_partially_complete(false, &mut editor, &mut completer);
            assert!(menu.is_active(), "{input}");
            menu.replace_in_buffer(&mut editor);
            assert_eq!(editor.get_buffer(), expected);
            assert_eq!(editor.line_buffer().insertion_point(), after);
            assert_eq!(editor.line_buffer().selection_anchor(), None);
        }
    }

    #[test]
    fn navigation_before_repaint_selects_the_requested_entry() {
        for (steps, index) in [(1, 1), (2, 2)] {
            let mut menu = completion_menu();
            let mut completer = ReplCompleter::new(Arc::new(Mutex::new(NameSet::default())));
            let mut editor = Editor::default();
            editor.edit_buffer(|b| b.set_buffer(":".into()), UndoBehavior::CreateUndoPoint);
            menu.menu_event(MenuEvent::Activate(false));
            menu.can_partially_complete(false, &mut editor, &mut completer);
            let expected = menu.get_values()[index].value.clone();
            for _ in 0..steps {
                menu.menu_event(MenuEvent::NextElement);
            }
            menu.replace_in_buffer(&mut editor);
            assert_eq!(editor.get_buffer(), expected);
        }
    }

    #[test]
    fn first_tab_uses_the_current_input_and_only_leaves_a_real_choice_open() {
        let mut menu = completion_menu();
        let mut completer = ReplCompleter::new(Arc::new(Mutex::new(NameSet::default())));
        let mut editor = Editor::default();
        for (input, expected, open) in [
            (":en", ":enter", false),
            (":quit", ":quit", false),
            (":zzzzzzz", ":zzzzzzz", false),
            (":", ":", true),
        ] {
            editor.edit_buffer(
                |b| b.set_buffer(input.to_owned()),
                UndoBehavior::CreateUndoPoint,
            );
            menu.menu_event(MenuEvent::Activate(false));
            menu.can_partially_complete(false, &mut editor, &mut completer);
            assert_eq!(editor.get_buffer(), expected);
            assert_eq!(menu.is_active(), open);
        }
        menu.menu_event(MenuEvent::Edit(false));
        assert!(
            !menu.is_active(),
            "a changed line cannot use the previous menu"
        );
    }
}

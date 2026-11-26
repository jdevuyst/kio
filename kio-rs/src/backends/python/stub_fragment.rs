//! The Python stub writer's name-bearing syntax. Static Python syntax, member
//! names and authored strings are opaque text. Generated module-level names
//! retain the backend's exact identity until the output namespace is known.

use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Piece {
    Text(Rc<str>),
    Reference(Rc<str>),
    Definition(Rc<str>),
    Registration(Rc<str>),
}

#[derive(Clone, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Fragment(Vec<Piece>);

impl Fragment {
    pub(super) fn reference(key: impl Into<Rc<str>>) -> Self {
        Self(vec![Piece::Reference(key.into())])
    }

    pub(super) fn definition(key: impl Into<Rc<str>>) -> Self {
        Self(vec![Piece::Definition(key.into())])
    }

    pub(super) fn registration(key: impl Into<Rc<str>>) -> Self {
        Self(vec![Piece::Registration(key.into())])
    }

    pub(super) fn append(&mut self, fragment: impl Into<Self>) {
        self.0.extend(fragment.into().0);
    }

    pub(super) fn join(fragments: impl IntoIterator<Item = Self>, separator: &str) -> Self {
        let mut input = fragments.into_iter();
        let Some(mut combined) = input.next() else {
            return Self::default();
        };
        let separator = Piece::Text(separator.into());
        for fragment in input {
            combined.0.push(separator.clone());
            combined.0.extend(fragment.0);
        }
        combined
    }

    pub(super) fn leading_reference(&self) -> Option<&str> {
        match self.0.first()? {
            Piece::Reference(key) => Some(key),
            _ => None,
        }
    }

    pub(super) fn references(&self) -> impl Iterator<Item = &str> {
        self.0.iter().filter_map(|piece| match piece {
            Piece::Reference(key) => Some(key.as_ref()),
            _ => None,
        })
    }

    pub(super) fn replace_references(&mut self, replacements: &BTreeMap<String, String>) {
        for piece in &mut self.0 {
            if let Piece::Reference(key) = piece
                && let Some(replacement) = replacements.get(key.as_ref())
            {
                *key = replacement.as_str().into();
            }
        }
    }

    pub(super) fn replace_leading_reference(&mut self, replacement: &str) {
        let Some(Piece::Reference(key)) = self.0.first_mut() else {
            unreachable!("an applied Python stage has a leading protocol reference")
        };
        *key = replacement.into();
    }

    pub(super) fn render(&self, mut name: impl FnMut(&str, bool, &mut String)) -> String {
        let mut out = String::new();
        for piece in &self.0 {
            match piece {
                Piece::Text(text) => out.push_str(text),
                Piece::Reference(key) => name(key, true, &mut out),
                Piece::Definition(key) => name(key, false, &mut out),
                Piece::Registration(key) => {
                    out.push('\'');
                    name(key, false, &mut out);
                    out.push('\'');
                }
            }
        }
        out
    }

    pub(super) fn exact_spelling(&self) -> String {
        self.render(|key, _, out| out.push_str(key))
    }
}

impl From<&str> for Fragment {
    fn from(text: &str) -> Self {
        if text.is_empty() {
            Self::default()
        } else {
            Self(vec![Piece::Text(text.into())])
        }
    }
}

impl From<String> for Fragment {
    fn from(text: String) -> Self {
        if text.is_empty() {
            Self::default()
        } else {
            Self(vec![Piece::Text(text.into())])
        }
    }
}

impl From<&Fragment> for Fragment {
    fn from(fragment: &Fragment) -> Self {
        fragment.clone()
    }
}

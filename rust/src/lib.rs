//! Prism.js syntax highlighting over the grammars in `grammars.dat`, with regress for the
//! regular expressions.

#![cfg_attr(not(feature = "std"), no_std)]
#![deny(unsafe_code)]

#[cfg(not(any(feature = "std", feature = "alloc")))]
compile_error!("libprisma needs the `std` feature, or `alloc` to build without std.");

extern crate alloc;

#[cfg(feature = "c-api")]
#[allow(unsafe_code)]
mod capi;
mod engine;
mod grammar;

use engine::{Kind, NodeId};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;
use grammar::Grammars;

/// The grammars, loaded once and shared: every method takes `&self`, and a highlighter can be
/// used from several threads at once.
pub struct Highlighter {
    grammars: Grammars,
}

#[derive(Debug)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "grammars.dat: {}", self.0)
    }
}

impl core::error::Error for Error {}

/// One token of a tokenized text. The tokens of a text are in document order, each followed by
/// its descendants, and those at any one level cover the text they are in without gaps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token<'h> {
    /// Byte offset in the text.
    pub start: usize,
    /// Length in bytes.
    pub len: usize,
    /// `None` for plain text.
    pub syntax: Option<Syntax<'h>>,
    /// Index of the first token after this one's descendants.
    pub end: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Syntax<'h> {
    /// The grammar's name for the token, such as `keyword`.
    pub name: &'h str,
    /// Its alias, or an empty string.
    pub alias: &'h str,
}

// A token list being flattened: its head, the next node to take, where that node starts, and the
// token whose children the list holds.
struct Walk {
    head: NodeId,
    node: NodeId,
    pos: usize,
    parent: Option<usize>,
}

/// A language a user can pick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Language<'h> {
    /// The name the grammars know it by, such as `js`.
    pub name: &'h str,
    /// The name to show, such as `JavaScript`.
    pub display_name: &'h str,
    /// Index in [`Highlighter::languages`] of the language this one is an alias of, or its own.
    pub group: usize,
}

impl Highlighter {
    pub fn new(grammars: &[u8]) -> Result<Highlighter, Error> {
        Ok(Highlighter {
            grammars: Grammars::load(grammars).map_err(Error)?,
        })
    }

    /// Tokenizes `text` as `language`, which is a name from [`Highlighter::languages`] or
    /// `<host>-<language>`, where the embedded-language tokens of `host` hold `language`. Text in
    /// a language with no grammar is a single text token.
    pub fn tokenize<'h>(&'h self, text: &str, language: &str) -> Vec<Token<'h>> {
        let (arena, root) = self.tokenize_tree(text, language);

        let mut tokens: Vec<Token<'h>> = Vec::with_capacity(arena.nodes.len());
        let mut stack = vec![Walk {
            head: root,
            node: arena.next(root),
            pos: 0,
            parent: None,
        }];

        while let Some(walk) = stack.last_mut() {
            if walk.node == walk.head {
                if let Some(parent) = walk.parent {
                    tokens[parent].end = tokens.len();
                }
                stack.pop();
                continue;
            }

            let current = arena.nodes[walk.node as usize];
            let start = walk.pos;
            walk.node = current.next;
            walk.pos += current.len;

            let index = tokens.len();
            let mut token = Token {
                start,
                len: current.len,
                syntax: None,
                end: index + 1,
            };
            if let Kind::Syntax {
                name,
                alias,
                children,
            } = current.kind
            {
                token.syntax = Some(Syntax { name, alias });
                stack.push(Walk {
                    head: children,
                    node: arena.next(children),
                    pos: start,
                    parent: Some(index),
                });
            }
            tokens.push(token);
        }

        tokens
    }

    /// The languages a user can pick, in the order the grammars list them: each language before
    /// its aliases.
    pub fn languages(&self) -> impl ExactSizeIterator<Item = Language<'_>> {
        self.grammars
            .listed
            .iter()
            .map(|listed| self.language(listed))
    }

    #[cfg(feature = "c-api")]
    fn language_at(&self, index: usize) -> Option<Language<'_>> {
        self.grammars
            .listed
            .get(index)
            .map(|listed| self.language(listed))
    }

    fn language(&self, listed: &grammar::Listed) -> Language<'_> {
        let name = &self.grammars.order[listed.name];
        Language {
            name,
            display_name: &self.grammars.languages[name].display_name,
            group: listed.group,
        }
    }

    /// The name to show for `language`. One without a display name, such as a file extension,
    /// reads as itself, as an unknown one does.
    pub fn language_name<'a>(&'a self, language: &'a str) -> &'a str {
        match self.grammars.languages.get(language) {
            Some(found) if !found.display_name.is_empty() => &found.display_name,
            _ => language,
        }
    }
}

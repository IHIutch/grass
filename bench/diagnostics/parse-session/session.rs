//! Diagnostic only. One thread, one version per canonical path.
use crate::{
    ast::{erase_stylesheet_lifetime, StyleSheet},
    lexer::Lexer,
    parse::{CssParser, SassParser, ScssParser, StylesheetParser},
    InputSyntax, Options, Result,
};
use bumpalo::Bump;
use codemap::File;
use rustc_hash::FxHashMap;
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

#[derive(Debug, Default)]
pub struct Session {
    files: RefCell<FxHashMap<PathBuf, Parsed>>,
    hits: Cell<usize>,
    misses: Cell<usize>,
}

#[derive(Debug)]
struct Parsed {
    file: Arc<File>,
    syntax: InputSyntax,
    maps: bool,
    sheet: Rc<StyleSheet<'static>>,
    owner: Rc<Bump>,
}

// The driver and the scope pool own this collection independently of the
// session. A callback can clear the cache, reenter, fail or retain a callable.
#[derive(Debug, Default)]
pub(crate) struct CompileArena {
    pub scratch: Bump,
    owners: RefCell<Vec<Rc<Bump>>>,
}

impl Session {
    pub fn clear(&self) {
        *self.files.borrow_mut() = FxHashMap::default();
    }

    pub fn take_counts(&self) -> (usize, usize) {
        (self.hits.take(), self.misses.take())
    }

    pub(crate) fn parse(
        &self,
        compile: &CompileArena,
        file: &Arc<File>,
        path: &Path,
        url: &Path,
        syntax: InputSyntax,
        options: &Options,
    ) -> Result<Rc<StyleSheet<'static>>> {
        if let Some(old) = self.files.borrow().get(url) {
            if old.syntax == syntax
                && old.maps == options.source_map
                && old.file.span == file.span
                && old.file.name() == file.name()
                && old.file.source() == file.source()
            {
                self.hits.set(self.hits.get() + 1);
                compile.owners.borrow_mut().push(old.owner.clone());
                return Ok(old.sheet.clone());
            }
        }

        self.misses.set(self.misses.get() + 1);
        let owner = Rc::new(Bump::new());
        let lexer = Lexer::new_from_file(file);
        let start = file.span.subspan(0, 0);
        let canonical = Some(url.to_owned());
        let sheet = match syntax {
            InputSyntax::Scss => {
                ScssParser::new(lexer, options, start, path, &owner).__parse(canonical)
            }
            InputSyntax::Sass => {
                SassParser::new(lexer, options, start, path, &owner).__parse(canonical)
            }
            InputSyntax::Css => {
                CssParser::new(lexer, options, start, path, &owner).__parse(canonical)
            }
        }?;
        // SAFETY: the parser copies all borrowed text and nodes into owner.
        // Both cache and compile retain it before any erased reference escapes.
        // The scope pool keeps the compile's owners through the last capture.
        let sheet = Rc::new(unsafe { erase_stylesheet_lifetime(sheet) });
        compile.owners.borrow_mut().push(owner.clone());
        let mut files = self.files.borrow_mut();
        if files.len() == 1024 && !files.contains_key(url) {
            files.clear();
        }
        files.insert(
            url.to_owned(),
            Parsed {
                file: file.clone(),
                syntax,
                maps: options.source_map,
                sheet: sheet.clone(),
                owner,
            },
        );
        Ok(sheet)
    }
}

#[cfg(all(test, feature = "custom-builtin-fns"))]
#[path = "session_tests.rs"]
mod tests;

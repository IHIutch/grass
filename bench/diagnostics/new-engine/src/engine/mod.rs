//! Runs the program. The top layer: it owns one of each layer below and is the
//! only code that knows them all.

mod calc;
mod call;
mod eval;
mod loops;
mod modules;

use crate::files::FileTree;
use crate::program::Ast;
use crate::sheet::Sheet;
use crate::values::{Bump, Values, NONE};
use crate::vars::Vars;

pub struct Engine<'a> {
    tree: &'a FileTree,
    load_paths: &'a [String],
    v: Values<'a>,
    vars: Vars,
    ast: Ast,
    sheet: Sheet,
    run: eval::Run<'a>,
    modules: modules::Modules,
    loops: Vec<loops::Loop>,
    /// Selector of the current style rule, or NONE.
    rule: u32,
}

impl<'a> Engine<'a> {
    pub fn new(tree: &'a FileTree, load_paths: &'a [String], bump: &'a Bump) -> Self {
        Engine {
            tree,
            load_paths,
            v: Values::new(bump),
            vars: Vars::new(),
            ast: Ast::new(),
            sheet: Sheet::new(),
            run: eval::Run::new(),
            modules: modules::Modules::new(),
            loops: Vec::new(),
            rule: NONE,
        }
    }
}

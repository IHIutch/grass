//! A Sass engine built to find out how fast a correct compile can be.
//! Research only. It returns an "unsupported" error for anything it does not
//! implement. See README.md.

mod ast;
mod base;
mod builtins;
mod calc;
mod color;
mod eval;
mod extend;
mod media;
mod out;
mod parse;
mod sel;
mod syms;
mod value;

use base::*;
use std::collections::HashMap;
use value::*;

/// Source files, already in memory.
#[derive(Default)]
pub struct FileTree {
    files: HashMap<String, Vec<u8>>,
}

impl FileTree {
    pub fn insert(&mut self, path: String, bytes: Vec<u8>) {
        self.files.insert(path, bytes);
    }
}

/// Compiles `entry` to expanded CSS.
pub fn compile(tree: &FileTree, entry: &str, load_paths: &[String]) -> Result<String, String> {
    let bump = Bump::new();
    let mut engine = Engine::new(tree, load_paths, &bump);
    engine.compile(entry).map_err(|e| {
        if e.unsupported {
            format!("unsupported: {}", e.message)
        } else {
            e.message
        }
    })
}

pub struct Engine<'a> {
    tree: &'a FileTree,
    load_paths: &'a [String],
    pub strs: Strs<'a>,
    // Values.
    pub lists: Vec<List>,
    pub maps: Vec<Map>,
    pub colors: Vec<Color>,
    pub slashes: Vec<SlashNum>,
    pub calcs: Vec<Calc<'a>>,
    pub calc_ops: Vec<CalcOp>,
    pub units: Vec<ComplexUnit>,
    // Program.
    pub ast: ast::Ast,
    pub sels: sel::Sels,
    pub media: media::MediaTable,
    slots: eval::Slots,
    run: eval::Run,
    memo: eval::Memo,
    // Output.
    pub out: out::Out,
    /// Selector of the current style rule, or NONE.
    pub rule: u32,
    extends: Vec<extend::Extend>,
}

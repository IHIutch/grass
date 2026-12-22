//! A Sass engine built to find out how fast a correct compile can be.
//! Research only. It returns an "unsupported" error for anything it does not
//! implement. See README.md.

#![allow(clippy::needless_range_loop)]

mod ast;
mod base;
mod builtins;
mod calc;
mod color;
mod eval;
mod extend;
mod loops;
mod media;
mod modules;
mod out;
mod parse;
mod sel;
mod slots;
mod syms;
mod value;

use base::*;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use value::*;

#[derive(Default)]
struct PathHasher(u64);

impl Hasher for PathHasher {
    fn write(&mut self, bytes: &[u8]) {
        self.0 = mix(self.0 ^ hash_bytes(bytes), 11);
    }
    fn write_u8(&mut self, _: u8) {}
    fn finish(&self) -> u64 {
        self.0
    }
}

/// Source files, already in memory.
#[derive(Default)]
pub struct FileTree {
    files: HashMap<String, Vec<u8>, BuildHasherDefault<PathHasher>>,
    /// Whether any file is only for `@import`.
    import_only: bool,
}

impl FileTree {
    pub fn insert(&mut self, path: String, bytes: Vec<u8>) {
        self.import_only |= path.contains(".import.");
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
    /// Text id to the id with `-` for `_`, by which Sass finds names.
    symbols: base::Col<u32>,
    color_ids: syms::ColorIds,
    /// Text ids of `builtins::TYPES`.
    type_ids: [u32; 11],
    // Values.
    pub lists: Vec<List>,
    pub maps: Vec<Map>,
    pub colors: Vec<Color>,
    /// Color ids by hash, for finding an equal color.
    color_table: Vec<u32>,
    pub slashes: Vec<SlashNum>,
    pub calcs: Vec<Calc<'a>>,
    pub calc_ops: Vec<CalcOp>,
    pub units: Vec<ComplexUnit>,
    // Program.
    pub ast: ast::Ast,
    pub sels: sel::Sels,
    pub media: media::MediaTable,
    slots: slots::Slots,
    run: eval::Run<'a>,
    memo: eval::Memo,
    modules: modules::Modules,
    loops: Vec<loops::Loop>,
    /// Text under construction. Users append and cut back to where they began.
    pub scratch: Vec<u8>,
    // Output.
    pub out: out::Out,
    /// Selector of the current style rule, or NONE.
    pub rule: u32,
    extends: Vec<extend::Extend>,
}

impl<'a> Engine<'a> {
    fn new(tree: &'a FileTree, load_paths: &'a [String], bump: &'a Bump) -> Self {
        Engine {
            tree,
            load_paths,
            strs: Strs::new(bump),
            symbols: base::Col::new(NONE),
            color_ids: [255; 512],
            type_ids: [0; 11],
            lists: Vec::with_capacity(4096),
            maps: Vec::with_capacity(1024),
            colors: Vec::with_capacity(1024),
            color_table: Vec::new(),
            slashes: Vec::with_capacity(64),
            calcs: Vec::with_capacity(256),
            calc_ops: Vec::with_capacity(256),
            units: Vec::new(),
            ast: ast::Ast::new(),
            sels: sel::Sels::new(),
            media: media::MediaTable::default(),
            slots: slots::Slots::new(),
            run: eval::Run::new(),
            memo: eval::Memo::new(),
            modules: modules::Modules::new(),
            loops: Vec::new(),
            scratch: Vec::with_capacity(4096),
            out: out::Out::new(),
            rule: NONE,
            extends: Vec::new(),
        }
    }
}

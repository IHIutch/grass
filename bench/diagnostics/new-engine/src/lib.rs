//! A Sass engine built to find out how fast a correct compile can be.
//! Research only. It returns an "unsupported" error for anything it does not
//! implement. See README.md.
//!
//! Each layer uses only the ones before it:
//! `values`, `files`, `report`, `vars`, `program`, `sheet`, `engine`.

#![allow(clippy::needless_range_loop)]

mod engine;
mod files;
mod program;
mod report;
mod sheet;
mod values;
mod vars;

pub use files::FileTree;
pub use report::Style;

#[derive(Default)]
pub struct Options<'a> {
    pub load_paths: &'a [String],
    /// How messages look.
    pub style: Style,
}

/// Why there is no CSS.
pub struct Failure {
    /// The error in full, or what is not supported.
    pub text: String,
    pub unsupported: bool,
}

/// Compiles `entry` to expanded CSS.
pub fn compile(tree: &FileTree, entry: &str, options: &Options) -> Result<String, Failure> {
    let mut clash = None;
    loop {
        let bump = values::Bump::new();
        let mut engine = engine::Engine::new(tree, options.load_paths, &bump);
        let e = match engine.compile(entry, clash.take()) {
            Ok(css) => return Ok(css),
            Err(e) => e,
        };
        if e.clash.is_some() {
            clash = Some(e);
            continue;
        }
        let text = if e.unsupported { e.message } else { engine.describe(&e, &options.style) };
        return Err(Failure { text, unsupported: e.unsupported });
    }
}

//! A Sass engine built to find out how fast a correct compile can be.
//! Research only. It returns an "unsupported" error for anything it does not
//! implement. See README.md.
//!
//! Each layer uses only the ones before it:
//! `values`, `files`, `vars`, `program`, `sheet`, `engine`.

#![allow(clippy::needless_range_loop)]

mod engine;
mod files;
mod program;
mod sheet;
mod values;
mod vars;

pub use files::FileTree;

/// Compiles `entry` to expanded CSS.
pub fn compile(tree: &FileTree, entry: &str, load_paths: &[String]) -> Result<String, String> {
    let bump = values::Bump::new();
    let mut engine = engine::Engine::new(tree, load_paths, &bump);
    engine.compile(entry).map_err(|e| {
        if e.unsupported {
            format!("unsupported: {}", e.message)
        } else {
            e.message
        }
    })
}

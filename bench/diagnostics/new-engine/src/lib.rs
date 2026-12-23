//! A Sass engine built to find out how fast a correct compile can be.
//! Research only. It returns an "unsupported" error for anything it does not
//! implement. See README.md.
//!
//! Each layer uses only the ones before it:
//! `host`, `values`, `url`, `files`, `report`, `restate`, `vars`, `program`, `sheet`, `engine`.

#![allow(clippy::needless_range_loop)]

mod engine;
mod files;
pub mod host;
mod program;
mod report;
mod restate;
mod sheet;
mod url;
mod values;
mod vars;

pub use files::FileTree;
pub use report::Style;

#[derive(Default)]
pub struct Options<'a> {
    pub load_paths: &'a [String],
    /// Whether to leave out of the CSS what browsers don't need.
    pub compressed: bool,
    /// How messages look.
    pub style: Style,
    pub messages: Messages,
    /// Whether to make a source map.
    pub source_map: bool,
    /// Functions of the host with their signatures, as in `size($file, $by: 1)`.
    pub functions: &'a [(&'a str, &'a dyn host::Function)],
    /// Asked in this order for what is not relative to a file, before the load
    /// paths.
    pub importers: &'a [&'a dyn host::Importer],
}

/// Which warnings and `@debug` messages to collect.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Messages {
    #[default]
    None,
    /// All but the sixth and further deprecation warnings of a kind.
    Some,
    All,
}

/// The source map of the CSS.
pub struct SourceMap {
    /// The paths of the files.
    pub sources: Vec<String>,
    /// In the encoding of the source map format.
    pub mappings: String,
}

pub struct Output {
    pub css: String,
    pub map: Option<SourceMap>,
    /// In the order in which they came up, as Dart Sass prints them.
    pub messages: Vec<String>,
}

/// Why there is no CSS.
pub struct Failure {
    /// The error in full, or what is not supported.
    pub text: String,
    pub unsupported: bool,
    /// Those that came before.
    pub messages: Vec<String>,
}

/// Compiles `entry` to CSS.
pub fn compile(tree: &FileTree, entry: &str, options: &Options) -> Result<Output, Failure> {
    let host = host::Host::new(options.functions, options.importers);
    let (mut clash, mut remembered, mut run) = (None, Vec::new(), 0);
    let mut track = if options.source_map { engine::Track::Rules } else { engine::Track::None };
    loop {
        run += 1;
        let bump = values::Bump::default();
        let mut engine = engine::Engine::new(tree, options, &host, run, track, &remembered, &bump);
        let result = engine.compile(entry, clash.take());
        if let Some(variable) = engine.forgotten() {
            remembered.push(variable);
            continue;
        }
        if engine.missed() {
            track = engine::Track::All;
            continue;
        }
        let e = match result {
            Ok((css, map)) => {
                let messages = engine.messages(true);
                return Ok(Output { css, map: map.map(|map| engine.source_map(map)), messages });
            }
            Err(e) => e,
        };
        if e.clash.is_some() {
            // The messages of the second run are those that came before it.
            clash = Some(e);
            continue;
        }
        let text = if e.unsupported { e.message } else { engine.describe(&e) };
        return Err(Failure { text, unsupported: e.unsupported, messages: engine.messages(false) });
    }
}

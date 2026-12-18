use super::*;
use crate::{
    from_path, from_path_with_source_map, from_string, sass_value::Value, Deprecation,
    ImportResolution, Importer, Logger,
};
use codemap::{Span, SpanLoc};
use std::fs;

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("session-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        fs::canonicalize(path).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[derive(Debug, Default)]
struct Log(RefCell<Vec<String>>);

impl Logger for Log {
    fn warn(&self, loc: SpanLoc, message: &str) {
        self.0.borrow_mut().push(format!("warn {loc} {message}"));
    }

    fn debug(&self, loc: SpanLoc, message: &str) {
        self.0.borrow_mut().push(format!("debug {loc} {message}"));
    }
}

#[test]
fn warnings_syntax_maps_and_moved_spans() {
    let f = Fixture::new("warnings");
    f.write("_leaf.scss", "@warn 'leaf'; a { b: 1; }");
    let path = f.write("entry.scss", "@import 'leaf';");
    let cache = Session::default();
    let log = Log::default();
    let check = |opts: fn(Options) -> Options, hits, success| {
        let compile = |options: Options| {
            let output = from_path_with_source_map(&path, &options)
                .map(|(css, map)| (css, map.map(|m| m.to_json(None, true))))
                .map_err(|e| e.to_string());
            (output, log.0.take())
        };
        let expected = compile(opts(Options::default().logger(&log)));
        let actual = compile(opts(Options::default().logger(&log)).session(&cache));
        assert_eq!(actual, expected);
        assert_eq!(actual.0.is_ok(), success);
        assert_eq!(cache.take_counts().0, hits);
        actual.1
    };
    check(|o| o, 0, true);
    let warnings = check(|o| o, 2, true);
    assert!(warnings[0].contains("[import]") && warnings[1].contains("leaf"));
    check(|o| o.fatal_deprecation(Deprecation::Import), 1, false);
    check(|o| o.source_map(true), 0, true);
    check(|o| o.source_map(true), 2, true);
    f.write("entry.scss", "/* 😀 */\n@import 'leaf';");
    check(|o| o.source_map(true), 0, true);
    f.write("entry.scss", "$v: 1; a { b: $v; }");
    check(|o| o, 0, true);
    check(|o| o.input_syntax(InputSyntax::Css), 0, false);
    check(|o| o, 1, true);
}

#[derive(Debug, Default)]
struct Generated(Cell<usize>);

impl Importer for Generated {
    fn canonicalize(
        &self,
        url: &str,
        _: bool,
        _: Option<&str>,
        _: Span,
    ) -> Result<ImportResolution> {
        if url != "generated" {
            return Ok(ImportResolution::NotFound);
        }
        self.0.set(self.0.get() + 1);
        Ok(ImportResolution::Resolved {
            canonical_url: "virtual:generated".into(),
            contents: format!("@debug 'generated'; b {{ call: {}; }}", self.0.get()),
            syntax: InputSyntax::Scss,
        })
    }
}

#[test]
fn modules_extensions_importers_and_order_are_local() {
    let f = Fixture::new("effects");
    f.write("_theme.scss", "$x: 0 !default; @debug $x; %base { b: $x; }");
    let cache = Session::default();
    let log = Log::default();
    let run = |options: Options| {
        let importer = Rc::new(Generated::default());
        let options = options.add_importer(importer.clone());
        let mut results = vec![];
        for (n, selector) in [(1, "a"), (2, "c"), (2, "c")] {
            let path = f.write(
                "entry.scss",
                &format!(
                "@use 'theme' with ($x: {n}); @use 'generated'; {selector} {{ @extend %base; }}"
            ),
            );
            let css = from_path(path, &options).unwrap();
            assert!(css.contains(&format!("{selector} {{")) && css.contains(&format!("b: {n};")));
            results.push((css, log.0.take()));
        }
        assert_eq!(importer.0.get(), 3);
        results
    };
    let expected = run(Options::default().logger(&log));
    assert_eq!(
        run(Options::default().logger(&log).session(&cache)),
        expected
    );
    assert_eq!(cache.take_counts(), (3, 3));
}

thread_local! {
    static SAVED: RefCell<Option<Value>> = const { RefCell::new(None) };
}

#[test]
fn eviction_during_evaluation_keeps_callables_until_last_drop() {
    let f = Fixture::new("callables");
    let late = f.write("_late.scss", "b { y: 1; }");
    let leaf = f.write(
        "_leaf.scss",
        "@function answer() { @return 42; } @mixin paint { color: red; }",
    );
    for (lookup, call) in [
        (
            "meta.get-function('answer', $module: 'leaf')",
            "$x: meta.call(saved());",
        ),
        (
            "meta.get-mixin('paint', 'leaf')",
            "a { @include meta.apply(saved()); }",
        ),
    ] {
        for tail in ["@error 'stop';", ""] {
            let path = f.write(
                "entry.scss",
                &format!(
                    "@use 'sass:meta'; @use 'leaf'; $x: save({lookup});
                     @import 'late'; a {{ x: leaf.answer(); @include leaf.paint; }} {tail}"
                ),
            );
            let cache = Session::default();
            let capture = Options::default()
                .session(&cache)
                .add_custom_fn_with_signature("save($value)", |mut args, _| {
                    SAVED.set(Some(args.get_err(0, "value")?));
                    Ok(Value::True)
                })
                .unwrap();
            let save = || {
                let result = from_path(&path, &capture);
                if tail.is_empty() {
                    let css = result.unwrap();
                    assert!(css.contains("x: 42") && css.contains("color: red"));
                } else {
                    assert!(result.unwrap_err().to_string().contains("stop"));
                }
                SAVED.take().unwrap()
            };
            let first = save();
            let owner = Rc::downgrade(&cache.files.borrow()[&leaf].owner);
            // Leave entry and leaf hot. Fill unused slots without doing
            // a thousand filesystem compiles under Miri. The late import
            // must miss after save() and evict both active sheets.
            {
                let mut files = cache.files.borrow_mut();
                let filler = files.remove(&late).unwrap();
                for i in files.len()..1024 {
                    files.insert(
                        f.0.join(format!("unused-{i}")),
                        Parsed {
                            file: filler.file.clone(),
                            sheet: filler.sheet.clone(),
                            owner: filler.owner.clone(),
                            syntax: filler.syntax,
                            maps: filler.maps,
                        },
                    );
                }
            }
            let second = save();
            assert_eq!(cache.take_counts(), (2, 4));
            assert_eq!(cache.files.borrow().len(), 1);
            assert!(cache.files.borrow().contains_key(&late));
            if lookup.contains("mixin") {
                assert_ne!(first, second);
            }
            drop(first);
            SAVED.set(Some(second));
            assert!(owner.upgrade().is_some());
            SAVED.with(|s| assert!(!format!("{:?}", s.borrow().as_ref().unwrap()).is_empty()));
            let replay = Options::default()
                .session(&cache)
                .add_custom_fn_with_signature("saved()", |_, _| Ok(SAVED.take().unwrap()))
                .unwrap();
            let err = from_string(format!("@use 'sass:meta'; {call}"), &replay).unwrap_err();
            assert!(
                err.to_string().contains("from another compilation"),
                "{err}"
            );
            assert!(owner.upgrade().is_none());
            f.write(
                "entry.scss",
                "@use 'leaf'; a { x: leaf.answer(); @include leaf.paint; }",
            );
            assert!(from_path(&path, &capture).unwrap().contains("x: 42"));
        }
    }
}

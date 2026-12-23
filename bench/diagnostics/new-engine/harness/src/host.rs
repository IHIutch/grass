//! The functions and importers that the fuzzers give to the engine. They do
//! exactly what those in `gates/fuzz/host.mjs` do for Dart Sass.

use std::{
    cell::Cell,
    collections::HashMap,
    path::{Path, PathBuf},
};

use new_engine::host::{Color, ColorSpace, Context, Function, Importer, Loaded, Number, Separator, Value};

type Files = HashMap<PathBuf, Vec<u8>>;

/// Lives as long as one compile.
pub struct TestHost<'a> {
    functions: Vec<(&'static str, Box<dyn Function>)>,
    library: Library<'a>,
}

fn number(value: f64) -> Value {
    Value::Number(Number { value, numerators: vec![], denominators: vec![] })
}

fn list(items: Vec<Value>, separator: Separator) -> Value {
    Value::List { items, separator, brackets: false }
}

fn string(text: &str) -> Value {
    Value::String { text: text.to_owned(), quoted: false }
}

impl<'a> TestHost<'a> {
    pub fn new(files: &'a Files, directory: &'a Path) -> Self {
        let count = Cell::new(0.0);
        let next = move |_: &[Value]| {
            count.set(count.get() + 1.0);
            Ok(number(count.get()))
        };
        let functions: Vec<(&'static str, Box<dyn Function>)> = vec![
            ("next()", Box::new(next)),
            ("host-echo($value)", Box::new(|a: &[Value]| Ok(a[0].clone()))),
            ("host_pair($a, $long_name: 2px)", Box::new(|a: &[Value]| Ok(list(a.to_vec(), Separator::Space)))),
            ("host-rest($first, $rest...)", Box::new(|a: &[Value]| {
                let Value::Arguments(rest) = &a[1] else { unreachable!() };
                let mut items = vec![a[0].clone()];
                items.extend(rest.items.iter().cloned());
                Ok(list(items, Separator::Comma))
            })),
            ("host-names($rest...)", Box::new(|a: &[Value]| {
                let Value::Arguments(rest) = &a[0] else { unreachable!() };
                Ok(Value::Map(rest.keywords().iter().map(|(name, value)| (string(name), value.clone())).collect()))
            })),
            ("host-args($rest...)", Box::new(|a: &[Value]| Ok(a[0].clone()))),
            ("host-scale($number, $by: 1.5)", Box::new(|a: &[Value]| match a {
                [Value::Number(n), Value::Number(by)] => Ok(Value::Number(Number { value: n.value * by.value, ..n.clone() })),
                _ => Err("not a number".to_owned()),
            })),
            ("host-fail($why: \"no reason\")", Box::new(|a: &[Value]| match &a[0] {
                Value::String { text, .. } => Err(text.clone()),
                _ => Err("no text".to_owned()),
            })),
            ("host-color($channel)", Box::new(|a: &[Value]| match &a[0] {
                Value::Number(n) => Ok(Value::Color(Color::new(ColorSpace::Rgb, [n.value, 20.0, 30.0].map(Some), Some(1.0)))),
                Value::Color(c) => Ok(Value::Color(Color::new(c.space, c.channels, Some(0.5)))),
                _ => Ok(Value::Color(Color::new(ColorSpace::Hsl, [120.0, 50.0, 40.0].map(Some), Some(1.0)))),
            })),
            ("host-min($a, $b)", Box::new(|a: &[Value]| {
                if a.iter().any(|v| !matches!(v, Value::Number(_) | Value::Calculation { .. })) {
                    return Err("not for min()".to_owned());
                }
                Ok(Value::Calculation { name: "min".to_owned(), arguments: a.to_vec() })
            })),
            ("host-null()", Box::new(|_: &[Value]| Ok(Value::Null))),
            // A stylesheet never gets to these, but only to its own.
            ("lighten($color)", Box::new(|_: &[Value]| Ok(string("host")))),
        ];
        TestHost { functions, library: Library { files, directory } }
    }

    pub fn functions(&self) -> Vec<(&str, &dyn Function)> {
        self.functions.iter().map(|(signature, function)| (*signature, &**function)).collect()
    }

    pub fn importers(&self) -> Vec<&dyn Importer> {
        vec![&self.library, &Generator]
    }
}

/// Has the files whose names start with `host:`, and finds others by a URL that
/// starts with `alias:`.
struct Library<'a> {
    files: &'a Files,
    directory: &'a Path,
}

impl Importer for Library<'_> {
    fn canonicalize(&self, url: &str, context: &Context) -> Result<Option<String>, String> {
        if let Some(name) = url.strip_prefix("alias:") {
            let path = self.directory.join(format!("{name}.scss"));
            return Ok(self.files.contains_key(&path).then(|| format!("file://{}", path.display())));
        }
        Ok(match url {
            "how" => Some(format!("how:{}", if context.from_import { "import" } else { "use" })),
            "who" => context.containing_url().map(|from| format!("who:{}", from.rsplit(['/', ':']).next().unwrap())),
            "broken" => return Err("This is broken.".to_owned()),
            _ => {
                let url = if url.contains(':') { url.to_owned() } else { format!("host:{url}") };
                self.files.contains_key(&self.directory.join(&url)).then_some(url)
            }
        })
    }

    fn load(&self, url: &str) -> Result<Option<Loaded>, String> {
        let text = if let Some(name) = url.strip_prefix("how:").or(url.strip_prefix("who:")) {
            format!("$of: \"{name}\";\n.{} {{ of: $of }}\n", &url[..3])
        } else {
            let path = url.strip_prefix("file://").map_or_else(|| self.directory.join(url), PathBuf::from);
            String::from_utf8(self.files[&path].clone()).unwrap()
        };
        Ok(Some(Loaded { text, source_map_url: None }))
    }

    fn is_non_canonical(&self, scheme: &str) -> bool {
        scheme == "alias"
    }
}

/// Makes a module for each number.
struct Generator;

impl Importer for Generator {
    fn canonicalize(&self, url: &str, _: &Context) -> Result<Option<String>, String> {
        Ok(url.starts_with("gen:").then(|| url.to_owned()))
    }

    fn load(&self, url: &str) -> Result<Option<Loaded>, String> {
        let number = &url["gen:".len()..];
        if number == "0" {
            return Ok(None);
        }
        let text = format!("$n: {number} !default;\n.gen {{ n: $n; next: next() }}\n@function n($x: 1) {{ @return $n + $x + next() }}\n");
        Ok(Some(Loaded { text, source_map_url: Some(format!("http://gen/{number}")) }))
    }
}

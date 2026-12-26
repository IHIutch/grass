//! Sass values on their way to JavaScript and back: one flat list of numbers and
//! texts, as an object for each would take longer. A value is the number of its
//! kind and then its parts. A count comes before what there may be several of.
//!
//! | | | |
//! |--:|---|---|
//! | 0, 1, 2 | null, true, false | |
//! | 3 | number | value, units, units below, 1 and two numbers if it was written `1/2`, else 0 |
//! | 4, 5 | string with quotes, without | text |
//! | 6 | color | space, three channels, alpha, how it was written, whether as a function |
//! | 7 | list | separator, whether it has brackets, values |
//! | 8 | list of arguments | separator, values, names with values |
//! | 9 | map | keys with values |
//! | 10 | calculation | name, values |
//! | 11 | operation in one | operator, left, right |
//! | 12, 13, 14 | function, mixin, module | its place in the references of the compile |

#[cfg(target_arch = "wasm32")]
pub use crate::wasm::{Null, Part, Part as Either3};
#[cfg(not(target_arch = "wasm32"))]
use napi::bindgen_prelude::{Either3, Null};
use new_engine::host::{Arguments, Color, ColorSpace, Number, Reference, Referent, Separator, Value};

#[cfg(not(target_arch = "wasm32"))]
pub type Part = Either3<f64, String, Null>;

const SEPARATORS: [Separator; 4] = [Separator::Comma, Separator::Space, Separator::Slash, Separator::Undecided];

/// Writes the arguments of a call.
pub struct Writer<'v> {
    pub parts: Vec<Part>,
    /// In the order in which JavaScript has read them all.
    pub lists: Vec<&'v Arguments>,
    pub references: &'v mut Vec<Reference>,
}

impl<'v> Writer<'v> {
    fn number(&mut self, n: impl Into<f64>) {
        self.parts.push(Either3::A(n.into()));
    }

    fn text(&mut self, text: &str) {
        self.parts.push(Either3::B(text.to_owned()));
    }

    fn all<T>(&mut self, all: &'v [T], write: fn(&mut Self, &'v T)) {
        self.number(all.len() as f64);
        all.iter().for_each(|one| write(self, one));
    }

    pub fn values(&mut self, values: &'v [Value]) {
        self.all(values, Self::value);
    }

    fn separator(&mut self, separator: Separator) {
        self.number(SEPARATORS.iter().position(|s| *s == separator).unwrap_or_default() as f64);
    }

    fn sass_number(&mut self, number: &'v Number) {
        self.number(3);
        self.number(number.value);
        self.all(&number.numerators, |to, unit| to.text(unit));
        self.all(&number.denominators, |to, unit| to.text(unit));
        self.number(number.slash.is_some());
        number.slash.iter().flat_map(|parts| parts.iter()).for_each(|part| self.sass_number(part));
    }

    fn color(&mut self, color: &Color) {
        self.number(6);
        self.text(color.space.name());
        for channel in color.channels.iter().chain([&color.alpha]) {
            self.parts.push(channel.map_or(Either3::C(Null), Either3::A));
        }
        self.parts.push(color.format.clone().map_or(Either3::C(Null), Either3::B));
        self.number(color.as_function);
    }

    fn value(&mut self, value: &'v Value) {
        match value {
            Value::Null => self.number(0),
            Value::Bool(b) => self.number(if *b { 1 } else { 2 }),
            Value::Number(number) => self.sass_number(number),
            Value::String { text, quoted } => {
                self.number(if *quoted { 4 } else { 5 });
                self.text(text);
            }
            Value::Color(color) => self.color(color),
            Value::List { items, separator, brackets } => {
                self.number(7);
                self.separator(*separator);
                self.number(*brackets);
                self.values(items);
            }
            Value::Arguments(arguments) => {
                self.number(8);
                self.separator(arguments.separator);
                self.values(&arguments.items);
                self.all(arguments.known(), |to, (name, value)| {
                    to.text(name);
                    to.value(value);
                });
                self.lists.push(arguments);
            }
            Value::Map(entries) => {
                self.number(9);
                self.all(entries, |to, (key, value)| {
                    to.value(key);
                    to.value(value);
                });
            }
            Value::Calculation { name, arguments } => {
                self.number(10);
                self.text(name);
                self.values(arguments);
            }
            Value::Operation(operator, left, right) => {
                self.number(11);
                self.text(&operator.to_string());
                self.value(left);
                self.value(right);
            }
            Value::Reference(reference) => {
                self.number(match reference.of {
                    Referent::Function => 12,
                    Referent::Mixin => 13,
                    Referent::Module(_) => 14,
                });
                let known = self.references.iter().position(|known| known == reference);
                self.number(known.unwrap_or(self.references.len()) as f64);
                if known.is_none() {
                    self.references.push(reference.clone());
                }
            }
        }
    }
}

/// Reads the result of a call. Each function returns None if something is wrong,
/// which only a bug in lib/values.cjs can cause.
pub struct Reader<'r> {
    pub parts: std::vec::IntoIter<Part>,
    pub references: &'r [Reference],
}

impl Reader<'_> {
    pub fn number(&mut self) -> Option<f64> {
        if let Either3::A(n) = self.parts.next()? { Some(n) } else { None }
    }

    fn text(&mut self) -> Option<String> {
        if let Either3::B(text) = self.parts.next()? { Some(text) } else { None }
    }

    pub fn flag(&mut self) -> Option<bool> {
        Some(self.number()? == 1.0)
    }

    pub fn all<T>(&mut self, read: fn(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        (0..self.number()? as usize).map(|_| read(self)).collect()
    }

    fn separator(&mut self) -> Option<Separator> {
        SEPARATORS.get(self.number()? as usize).copied()
    }

    /// After its kind.
    fn sass_number(&mut self) -> Option<Number> {
        let (value, numerators, denominators) = (self.number()?, self.all(Self::text)?, self.all(Self::text)?);
        let mut slash = None;
        if self.flag()? {
            let mut part = || self.number().and_then(|_| self.sass_number());
            slash = Some(Box::new([part()?, part()?]));
        }
        Some(Number { value, numerators, denominators, slash })
    }

    fn color(&mut self) -> Option<Color> {
        let space = ColorSpace::named(&self.text()?)?;
        let mut channel = || match self.parts.next()? {
            Either3::A(n) => Some(Some(n)),
            Either3::B(_) => None,
            Either3::C(_) => Some(None),
        };
        let color = Color::new(space, [channel()?, channel()?, channel()?], channel()?);
        let format = if let Either3::B(text) = self.parts.next()? { Some(text) } else { None };
        Some(Color { format, as_function: self.flag()?, ..color })
    }

    pub fn value(&mut self) -> Option<Value> {
        Some(match self.number()? as u8 {
            0 => Value::Null,
            1 => Value::Bool(true),
            2 => Value::Bool(false),
            3 => Value::Number(self.sass_number()?),
            kind @ (4 | 5) => Value::String { text: self.text()?, quoted: kind == 4 },
            6 => Value::Color(self.color()?),
            7 => {
                let (separator, brackets) = (self.separator()?, self.flag()?);
                Value::List { items: self.all(Self::value)?, separator, brackets }
            }
            8 => {
                let (separator, items) = (self.separator()?, self.all(Self::value)?);
                let keywords = self.all(|from| Some((from.text()?, from.value()?)))?;
                Value::Arguments(Arguments::new(items, separator, keywords))
            }
            9 => Value::Map(self.all(|from| Some((from.value()?, from.value()?)))?),
            10 => Value::Calculation { name: self.text()?, arguments: self.all(Self::value)? },
            11 => {
                let operator = self.text()?.chars().next()?;
                Value::Operation(operator, Box::new(self.value()?), Box::new(self.value()?))
            }
            12..=14 => Value::Reference(self.references.get(self.number()? as usize)?.clone()),
            _ => return None,
        })
    }
}

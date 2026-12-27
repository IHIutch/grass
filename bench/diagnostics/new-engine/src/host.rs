//! What a program that uses the engine can add to Sass: functions, and ways to
//! find and load modules. The host implements the traits here.
//!
//! A compile may start over (see `compile`). The host does not notice: a run
//! gets the answers that the runs before it got, and asks only for new ones.
//! After an edit the host gets all of the questions again.

use crate::Options;
use crate::values::Table;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A function that stylesheets can call.
pub trait Function {
    /// Gets one value for each parameter of the signature. An error is reported
    /// at the call.
    fn call(&self, arguments: &[Value]) -> Result<Value, String>;
}

impl<F: Fn(&[Value]) -> Result<Value, String>> Function for F {
    fn call(&self, arguments: &[Value]) -> Result<Value, String> {
        self(arguments)
    }
}

/// Finds and loads modules that are not among the files of a compile. It works
/// like an importer of Dart Sass.
pub trait Importer {
    /// The absolute URL of the module that `url` names, if there is one. The
    /// same module must always get the same URL. A file has a `file:` URL.
    fn canonicalize(&self, url: &str, context: &Context) -> Result<Option<String>, String>;

    /// Loads what has a URL that `canonicalize` returned.
    fn load(&self, url: &str) -> Result<Option<Loaded>, String>;

    /// Whether `canonicalize` never returns a URL with this scheme. Only then
    /// does it learn which file loads such a URL.
    fn is_non_canonical(&self, _scheme: &str) -> bool {
        false
    }

    /// Whether it finds what an entry without a URL loads only because it looks
    /// in the working directory, which is deprecated.
    fn is_working_directory(&self) -> bool {
        false
    }
}

/// The source of a module.
pub struct Loaded {
    pub text: String,
    pub syntax: Syntax,
    /// What the source map calls it. Without this, the map holds the whole text
    /// in a `data:` URL.
    pub source_map_url: Option<String>,
}

/// What a file is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Syntax {
    Scss,
    /// The indented syntax.
    Sass,
    /// Plain CSS.
    Css,
}

/// Where a URL comes from.
pub struct Context {
    /// Whether an `@import` loads it.
    pub from_import: bool,
    containing: Option<String>,
    asked: Cell<bool>,
}

impl Context {
    /// The URL of the file that loads it, if that can matter: an importer may
    /// answer differently for each file only if it asks for this. Then it is
    /// asked again whenever something loads the same URL.
    pub fn containing_url(&self) -> Option<&str> {
        self.asked.set(true);
        self.containing.as_deref()
    }

    /// The same for an importer that passes it on to another language at once.
    /// It has to call `containing_url` too if someone looks at it there.
    pub fn peek(&self) -> Option<&str> {
        self.containing.as_deref()
    }
}

/// A Sass value.
#[derive(Clone, Debug)]
pub enum Value {
    Null,
    Bool(bool),
    Number(Number),
    String {
        text: String,
        quoted: bool,
    },
    Color(Color),
    List {
        items: Vec<Value>,
        separator: Separator,
        brackets: bool,
    },
    Arguments(Arguments),
    /// Its keys are distinct.
    Map(Vec<(Value, Value)>),
    /// A calculation that has no simpler form, such as `min(1px, 2vw)`.
    Calculation {
        name: String,
        arguments: Vec<Value>,
    },
    /// Only inside calculations: the operator is one of `+-*/`.
    Operation(char, Box<Value>, Box<Value>),
    Reference(Reference),
}

#[derive(Clone, Debug)]
pub struct Number {
    pub value: f64,
    pub numerators: Vec<String>,
    pub denominators: Vec<String>,
    /// What it was divided from, if it stands in a list as in `12px/1.5 Arial`.
    pub slash: Option<Box<[Number; 2]>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Separator {
    Comma,
    Space,
    Slash,
    /// That of a list with fewer than two items.
    Undecided,
}

/// The channels are in the order and the range that CSS gives those of the
/// space: from 0 to 255 for `rgb`, from 0 to 1 for spaces such as `display-p3`,
/// from 0 to 100 for a lightness or another percentage, but from 0 to 1 for the
/// lightness of `oklab` and `oklch`, and degrees for a hue. One that is missing,
/// which CSS writes as `none`, is None.
#[derive(Clone, Debug)]
pub struct Color {
    pub space: ColorSpace,
    pub channels: [Option<f64>; 3],
    pub alpha: Option<f64>,
    /// How the stylesheet wrote it, if it matters.
    pub format: Option<String>,
    pub as_function: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u8)]
pub enum ColorSpace {
    Rgb,
    Hsl,
    Hwb,
    Srgb,
    SrgbLinear,
    DisplayP3,
    DisplayP3Linear,
    A98Rgb,
    ProphotoRgb,
    Rec2020,
    XyzD65,
    XyzD50,
    Lab,
    Lch,
    Oklab,
    Oklch,
}

impl Color {
    pub fn new(space: ColorSpace, channels: [Option<f64>; 3], alpha: Option<f64>) -> Color {
        Color { space, channels, alpha, format: None, as_function: false }
    }
}

/// What a parameter like `$rest...` gets.
#[derive(Clone, Debug)]
pub struct Arguments {
    pub items: Vec<Value>,
    pub separator: Separator,
    pub(crate) keywords: Vec<(String, Value)>,
    /// Its number in `Lists`.
    pub(crate) number: usize,
    pub(crate) lists: Lists,
}

/// The names in all lists of arguments of a call, and whether the host looked at them.
type Lists = Rc<RefCell<Vec<(u32, bool)>>>;

impl Arguments {
    pub fn new(items: Vec<Value>, separator: Separator, keywords: Vec<(String, Value)>) -> Self {
        Arguments { items, separator, keywords, number: 0, lists: Lists::default() }
    }

    /// The arguments that were passed by name. If the function does not look
    /// at them, they are an error.
    pub fn keywords(&self) -> &[(String, Value)] {
        self.lists.borrow_mut().get_mut(self.number).into_iter().for_each(|list| list.1 = true);
        &self.keywords
    }

    /// The same for a host that passes them on to another language at once.
    pub fn known(&self) -> &[(String, Value)] {
        &self.keywords
    }
}

/// A reference to a function, a mixin or a module, which the host can pass on.
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub(crate) id: u32,
    pub of: Referent,
    pub(crate) compile: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Referent {
    Function,
    Mixin,
    /// With the id of its name.
    Module(u32),
}

/// The parts of the host, and what it answered so far.
pub(crate) struct Host<'h> {
    /// Tells apart the compiles of this process.
    pub compile: Cell<usize>,
    pub functions: &'h [(&'h str, &'h dyn Function)],
    /// Those that any load may ask, and then that of the entry if it has one.
    pub importers: Vec<&'h dyn Importer>,
    pub listed: usize,
    /// Of the current call.
    pub lists: RefCell<Lists>,
    calls: RefCell<Vec<Call>>,
    found: Answers<Question, String>,
    looked: RefCell<Looked>,
    loads: Cell<usize>,
    loaded: Answers<String, Rc<Loaded>>,
}

/// An answer of a function.
#[derive(Clone)]
struct Call {
    function: usize,
    result: Result<Value, String>,
    /// For each list of arguments whether it looked at the names.
    read: Vec<bool>,
}

type Answer<T> = Result<Option<T>, String>;
type Answers<Q, T> = RefCell<Table<Q, Answer<T>>>;

/// The importer, the URL and whether it is for `@import`.
type Question = (usize, String, bool);

/// The answers of importers that looked at the file, which are for one load
/// each. With the number of the load in this run that got it, or 0.
type Looked = Table<(Question, String), Vec<(Answer<String>, usize)>>;

impl<'h> Host<'h> {
    pub fn new(options: &Options<'h>) -> Self {
        let host = Host {
            compile: Cell::new(0),
            functions: options.functions,
            importers: options.importers.iter().copied().chain(options.entry).collect(),
            listed: options.importers.len(),
            lists: Default::default(),
            calls: Default::default(),
            found: Default::default(),
            looked: Default::default(),
            loads: Cell::new(0),
            loaded: Default::default(),
        };
        host.start();
        host
    }

    /// Another compile starts, which does not get the answers of the last one.
    pub fn start(&self) {
        static COMPILES: AtomicUsize = AtomicUsize::new(0);
        self.compile.set(COMPILES.fetch_add(1, Ordering::Relaxed));
        self.calls.borrow_mut().clear();
        self.found.borrow_mut().clear();
        self.looked.borrow_mut().clear();
        self.loaded.borrow_mut().clear();
    }

    /// Calls a function. `number` counts the calls of this run. None if an
    /// earlier run made another call here. Also returns the names it looked at.
    pub fn call(&self, number: usize, function: usize, values: &[Value]) -> Option<(Result<Value, String>, Vec<u32>)> {
        let lists = self.lists.borrow();
        if self.calls.borrow().len() <= number {
            let result = self.functions[function].1.call(values);
            let read = lists.borrow().iter().map(|list| list.1).collect();
            self.calls.borrow_mut().push(Call { function, result, read });
        }
        let call = self.calls.borrow().get(number).filter(|call| call.function == function)?.clone();
        let names = lists.borrow().iter().zip(call.read).filter(|(_, read)| *read).map(|(list, _)| list.0).collect();
        Some((call.result, names))
    }

    /// How many loads there were in this run.
    pub fn loads(&self) -> usize {
        self.loads.get()
    }

    /// All loads after the first `loads` come again, and get the same answers.
    pub fn again_after(&self, loads: usize) {
        let mut looked = self.looked.borrow_mut();
        looked.values_mut().flatten().filter(|answer| answer.1 > loads).for_each(|answer| answer.1 = 0);
    }

    /// Asks an importer for the URL of a module.
    pub fn canonicalize(
        &self,
        importer: usize,
        url: &str,
        from_import: bool,
        containing: Option<&str>,
    ) -> Answer<String> {
        let load = self.loads.get() + 1;
        self.loads.set(load);
        let question = ((importer, url.to_owned(), from_import), containing.unwrap_or_default().to_owned());
        let mut looked = self.looked.borrow_mut();
        if let Some(answer) = looked.get_mut(&question).and_then(|all| all.iter_mut().find(|answer| answer.1 == 0)) {
            answer.1 = load;
            return answer.0.clone();
        }
        drop(looked);
        if let Some(answer) = self.found.borrow().get(&question.0) {
            return answer.clone();
        }
        let context = Context { from_import, containing: containing.map(str::to_owned), asked: Cell::new(false) };
        let answer = self.importers[importer].canonicalize(url, &context);
        if containing.is_some() && context.asked.get() {
            self.looked.borrow_mut().entry(question).or_default().push((answer.clone(), load));
        } else {
            self.found.borrow_mut().insert(question.0, answer.clone());
        }
        answer
    }

    /// Loads a module, once for each URL.
    pub fn load(&self, importer: usize, url: &str) -> Answer<Rc<Loaded>> {
        if let Some(loaded) = self.loaded.borrow().get(url) {
            return loaded.clone();
        }
        let loaded = self.importers[importer].load(url).map(|loaded| loaded.map(Rc::new));
        self.loaded.borrow_mut().insert(url.to_owned(), loaded.clone());
        loaded
    }
}

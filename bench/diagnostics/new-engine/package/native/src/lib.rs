//! Compiles for JavaScript. Everything that JavaScript decides is a question to it.
//! How questions and answers get there is the only difference between the addon for
//! Node.js (node.rs) and WebAssembly (wasm.rs).

mod disk;
#[cfg(not(target_arch = "wasm32"))]
mod node;
mod system;
mod values;
#[cfg(target_arch = "wasm32")]
mod wasm;

use disk::Disk;
use new_engine::host::{self, Context, Importer, Loaded, Reference, Syntax, Value};
use new_engine::{Failure, FileTree, Kind, Message, Messages, Options, Output, Spot, Style, Work, compile, watch};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use values::{Part, Reader, Writer};

type Answered<T> = Result<T, String>;

/// Makes structs that JavaScript sees as objects.
macro_rules! objects {
    ($($(#[$more:meta])* pub struct $name:ident $fields:tt)*) => {$(
        #[cfg_attr(not(target_arch = "wasm32"), napi_derive::napi(object))]
        #[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
        #[cfg_attr(target_arch = "wasm32", serde(rename_all = "camelCase"))]
        $(#[$more])*
        pub struct $name $fields
    )*};
}

objects! {
/// Everything that stays the same as long as a session lives.
pub struct Settings {
    /// The path of the entry if it is a file, or else its URL, which may be empty.
    pub file: Option<String>,
    pub url: String,
    pub compressed: bool,
    pub charset: bool,
    pub source_map: bool,
    pub include_sources: bool,
    pub ascii: bool,
    pub color: bool,
    /// What messages show paths relative to. In a browser it is the URL of the page.
    pub directory: String,
    pub quiet_deps: bool,
    pub verbose: bool,
    pub quiet: bool,
    /// Whether someone prints what the compile says.
    pub drawn: bool,
    pub silence: Vec<String>,
    pub fatal: Vec<String>,
    /// That of the entry is the last one.
    pub importers: Vec<Way>,
    /// The signatures of functions.
    pub functions: Vec<String>,
}

/// How to find modules.
#[derive(Clone)]
pub struct Way {
    /// `importer`, `finder`, `disk`, `nothing`, or `here` for the disk from the
    /// working directory on, which is deprecated.
    pub kind: String,
    /// The schemes that an importer never returns.
    pub schemes: Vec<String>,
    /// Where to look on disk for what has no scheme.
    pub directory: Option<String>,
}

pub struct Point {
    pub offset: u32,
    pub line: u32,
    pub column: u32,
}

pub struct Place {
    pub url: Option<String>,
    pub start: Point,
    pub end: Point,
    pub text: String,
    pub context: String,
}

pub struct Said {
    pub debug: bool,
    pub deprecation: Option<String>,
    pub message: String,
    /// All of it as Dart Sass prints it.
    pub text: String,
    pub span: Option<Place>,
    pub stack: Option<String>,
}

/// What an importer or a function has to answer.
#[derive(Default)]
pub struct Question {
    /// `canonicalize`, `findFileUrl`, `load` or `call`.
    pub kind: String,
    /// Of the importer or the function.
    pub number: u32,
    pub url: String,
    pub from_import: bool,
    pub containing: Option<String>,
    /// The arguments of a call, see `values`.
    pub values: Option<Vec<Part>>,
}

/// The result of a compile.
#[derive(Default)]
pub struct Done {
    /// None if there was an error.
    pub css: Option<String>,
    pub mappings: Option<String>,
    pub sources: Option<Vec<String>>,
    pub contents: Option<Vec<String>>,
    pub loaded: Vec<String>,
    pub said: Vec<Said>,
    pub error: Option<Said>,
    /// The text of the error without color, and that in ASCII.
    pub plain: Option<Vec<String>>,
    /// The paths where a file was looked for in vain.
    pub missed: Vec<String>,
    /// The file that could not be read, and why.
    pub unread: Option<Vec<String>>,
    /// What else is wrong if it is not the stylesheet.
    pub failed: Option<String>,
    /// Whether that ended the thread.
    pub crashed: bool,
    /// Of all texts and the CSS, in bytes.
    pub size: u32,
    /// Why a session started from nothing.
    pub whole: Option<String>,
    pub statements: u32,
    pub ran: u32,
}
}

/// The way to JavaScript.
trait Line {
    /// Waits for the next text to compile, which is that of the file if there is
    /// none here. None if there is nothing more to do.
    fn next(&self) -> Option<(Option<String>, Syntax)>;
    fn ask(&self, question: Question) -> Answered<Answer>;
    fn finish(&self, done: Done);
}

/// An answer as JavaScript gives it: an error, or else what `Answer` has.
type Given =
    (Option<String>, Option<String>, Option<String>, Option<String>, Option<bool>, Option<Vec<Part>>, Option<bool>);

struct Answer {
    /// The URL or the text, if there is one.
    found: Option<String>,
    syntax: Syntax,
    source_map_url: Option<String>,
    /// Whether an importer looked at the containing URL.
    looked: bool,
    /// Whether `findFileUrl` gave the file itself. Otherwise it could lack an ending,
    /// and false says that Dart Sass changes the file to lower case on Windows.
    exact: Option<bool>,
    /// For each list of arguments whether a function looked at the names, and its
    /// result.
    values: Option<Vec<Part>>,
}

impl Answer {
    fn new((error, found, language, source_map_url, looked, values, exact): Given) -> Answered<Self> {
        let looked = looked == Some(true);
        let syntax = syntax(language.as_deref());
        error.map_or(Ok(Answer { found, syntax, source_map_url, looked, exact, values }), Err)
    }
}

fn syntax(name: Option<&str>) -> Syntax {
    match name {
        Some("indented" | "sass") => Syntax::Sass,
        Some("css") => Syntax::Css,
        _ => Syntax::Scss,
    }
}

/// What all importers of a compile share.
struct Shared {
    line: Box<dyn Line>,
    disk: Disk,
    /// The entry, which its importer loads.
    url: String,
    entry: RefCell<(String, Syntax)>,
    /// The texts of files by what the source map calls them, if it holds them.
    texts: Option<RefCell<HashMap<String, String>>>,
    size: Cell<usize>,
    /// The URLs of files that were loaded from the disk, and the paths where none was.
    seen: RefCell<(Vec<String>, Vec<String>)>,
    /// What the stack of a message calls a file if a stylesheet loaded it by a URL
    /// with another scheme, such as `pkg:`, and the length of the path there.
    names: RefCell<HashMap<String, (usize, String)>>,
    /// The importers that looked at the containing URL when they were asked last for
    /// a URL: this, whether an `@import` loads it, and their numbers.
    looked: RefCell<HashSet<(String, bool, u32)>>,
    /// The number of the importer of the entry, which only gets relative URLs.
    entry_importer: u32,
    /// The functions, mixins and modules that JavaScript got in this compile.
    references: RefCell<Vec<Reference>>,
}

struct Remote<'s> {
    shared: &'s Shared,
    number: u32,
    way: Way,
}

impl Remote<'_> {
    fn ask(&self, kind: &str, url: &str, context: Option<&Context>) -> Answered<Answer> {
        let answer = self.shared.line.ask(Question {
            kind: kind.to_owned(),
            number: self.number,
            url: url.to_owned(),
            from_import: context.is_some_and(|context| context.from_import),
            containing: context.and_then(Context::peek).map(str::to_owned),
            values: None,
        });
        self.shared.disk.forget();
        // An error could come from what the importer read there.
        let looked = answer.as_ref().map_or(true, |answer| answer.looked);
        if let Some(context) = context {
            let question = || (url.to_owned(), context.from_import, self.number);
            let mut all = self.shared.looked.borrow_mut();
            // Without a containing URL there was nothing to see.
            if looked && context.containing_url().is_some() {
                all.insert(question());
            } else if !all.is_empty() {
                all.remove(&question());
            }
        }
        answer
    }

    fn on_disk(&self, path: &Path, context: &Context) -> Answered<Option<String>> {
        let found = self.shared.disk.find(path, context.from_import);
        if !matches!(found, Ok(Some(_))) {
            self.shared.seen.borrow_mut().1.push(system::written(path));
        }
        Ok(found?.map(|path| disk::url_of(&path)))
    }
}

/// A URL up to its path, and the path.
fn split(url: &str) -> (&str, &str) {
    let url = &url[..url.find(['?', '#']).unwrap_or(url.len())];
    let start = url.find(':').map_or(0, |at| at + 1);
    let host = url[start..].strip_prefix("//").map_or(0, |rest| 2 + rest.find('/').unwrap_or(rest.len()));
    url.split_at(start + host)
}

impl Remote<'_> {
    /// Keeps the shortest URL of a file for messages, with its real name. Dart Sass
    /// takes only URLs that mean the same everywhere: they are not relative, and no
    /// importer that was asked looked at the containing URL. The engine doesn't say
    /// what was relative, but such a URL has the scheme of the file that it leads to.
    fn name(&self, url: &str, import: bool, found: &str) {
        let is_relative = matches!(disk::scheme(url), None | Some("file")) || disk::scheme(url) == disk::scheme(found);
        if is_relative || self.number == self.shared.entry_importer {
            return;
        }
        let looked = self.shared.looked.borrow();
        if !looked.is_empty() && (0..=self.number).any(|number| looked.contains(&(url.to_owned(), import, number))) {
            return;
        }
        let ((start, path), (_, real)) = (split(url), split(found));
        let mut names = self.shared.names.borrow_mut();
        if names.get(found).is_none_or(|(length, _)| path.len() < *length) {
            let directory = match path.rfind('/') {
                Some(end) => &path[..=end],
                None if start.ends_with(':') => "",
                None => "/",
            };
            let name = [start, directory, real.rsplit('/').next().unwrap_or_default()].concat();
            names.insert(found.to_owned(), (path.len(), name));
        }
    }

    fn find(&self, url: &str, context: &Context) -> Answered<Option<String>> {
        match (self.way.kind.as_str(), disk::scheme(url)) {
            // Dart Sass takes this for a path on Windows.
            (_, Some(drive)) if context.from_import && drive.len() == 1 && url[2..].starts_with('/') => {
                let url = format!("file:///{}{}", drive.to_ascii_uppercase(), &url[1..]);
                self.find(&url, context)
            }
            ("importer", _) => Ok(self.ask("canonicalize", url, Some(context))?.found),
            ("finder" | "disk" | "here", Some("file")) => self.on_disk(&disk::path_of(url), context),
            ("finder", _) => match self.ask("findFileUrl", url, Some(context))? {
                Answer { found, exact: Some(true), .. } => Ok(found),
                Answer { found: None, .. } => Ok(None),
                Answer { found: Some(found), exact, .. } => {
                    let found = self.on_disk(&disk::path_of(&found), context)?;
                    let lower =
                        |url: String| disk::url_of(disk::path_of(&url).to_string_lossy().to_lowercase().as_ref());
                    Ok(if exact.is_some() && system::is_windows() { found.map(lower) } else { found })
                }
            },
            ("disk" | "here", None) => match &self.way.directory {
                Some(directory) => self.on_disk(&Path::new(directory).join(disk::path_of(url)), context),
                None => Ok(None),
            },
            _ => Ok(None),
        }
    }
}

impl Importer for Remote<'_> {
    fn canonicalize(&self, url: &str, context: &Context) -> Answered<Option<String>> {
        let found = self.find(url, context)?.map(|found| new_engine::usual_url(&found));
        found.iter().for_each(|found| self.name(url, context.from_import, found));
        Ok(found)
    }

    fn load(&self, url: &str) -> Answered<Option<Loaded>> {
        let own = Some(url.to_owned()).filter(|url| !url.is_empty());
        let loaded = if url == self.shared.url {
            let (text, syntax) = self.shared.entry.borrow().clone();
            Loaded { text, syntax, source_map_url: own }
        } else if self.way.kind == "importer" {
            let answer = self.ask("load", url, None)?;
            let Some(text) = answer.found else { return Ok(None) };
            Loaded { text, syntax: answer.syntax, source_map_url: answer.source_map_url }
        } else {
            let path = disk::path_of(url);
            self.shared.seen.borrow_mut().0.push(url.to_owned());
            Loaded { text: disk::read(&path)?, syntax: syntax_of(&path), source_map_url: own }
        };
        self.shared.size.set(self.shared.size.get() + loaded.text.len());
        if let (Some(texts), Some(name)) = (&self.shared.texts, &loaded.source_map_url) {
            texts.borrow_mut().insert(name.clone(), loaded.text.clone());
        }
        Ok(Some(loaded))
    }

    fn is_non_canonical(&self, scheme: &str) -> bool {
        match self.way.kind.as_str() {
            "finder" => scheme != "file",
            _ => self.way.schemes.iter().any(|s| s == scheme),
        }
    }

    fn is_working_directory(&self) -> bool {
        self.way.kind == "here"
    }
}

/// A function in JavaScript.
struct Called<'s> {
    shared: &'s Shared,
    number: u32,
}

impl host::Function for Called<'_> {
    fn call(&self, arguments: &[Value]) -> Answered<Value> {
        let references = &mut *self.shared.references.borrow_mut();
        let mut writer = Writer { parts: Vec::new(), lists: Vec::new(), references };
        writer.values(arguments);
        let Writer { parts, lists, references } = writer;
        let question =
            Question { kind: "call".to_owned(), number: self.number, values: Some(parts), ..Default::default() };
        let answer = self.shared.line.ask(question);
        // It may have changed files.
        self.shared.disk.forget();
        let mut reader = Reader { parts: answer?.values.unwrap_or_default().into_iter(), references };
        let (Some(read), Some(value)) = (reader.all(Reader::flag), reader.value()) else {
            return Err("The function returned a value that is damaged.".to_owned());
        };
        lists.iter().zip(read).filter(|(_, read)| *read).for_each(|(list, _)| _ = list.keywords());
        Ok(value)
    }
}

fn syntax_of(path: &Path) -> Syntax {
    syntax(path.extension().and_then(|end| end.to_str()))
}

fn place(message: &Message) -> Option<Place> {
    let point = |at: new_engine::Point| {
        let [offset, line, column] = [at.offset, at.line, at.column].map(|n| n as u32);
        Point { offset, line, column }
    };
    message.spots.first().cloned().map(|Spot { url, start, end, text, context, .. }| Place {
        url,
        start: point(start),
        end: point(end),
        text,
        context,
    })
}

fn said(mut message: Message, shared: &Shared, style: &Style, drawn: bool) -> Said {
    let names = shared.names.borrow();
    for call in &mut message.calls {
        if let Some((_, name)) = call.url.as_ref().and_then(|url| names.get(url)) {
            call.url = Some(name.clone());
        }
    }
    let span = place(&message);
    #[cfg(target_arch = "wasm32")]
    for url in message.calls.iter_mut().map(|call| &mut call.url).chain(message.spots.iter_mut().map(|s| &mut s.url)) {
        *url = url.as_ref().map(|url| wasm::name(url, style));
    }
    #[cfg(target_arch = "wasm32")]
    let whole = wasm::whole;
    #[cfg(not(target_arch = "wasm32"))]
    let whole = std::convert::identity::<String>;
    let deprecation = if let Kind::Deprecation(name) = message.kind { Some(name.to_owned()) } else { None };
    Said {
        debug: message.kind == Kind::Debug,
        deprecation,
        text: if drawn { whole(message.text(style)) } else { String::new() },
        span,
        stack: (!message.calls.is_empty() || message.kind == Kind::Error).then(|| whole(message.stack(style))),
        message: message.message,
    }
}

/// What JavaScript gets for a result.
fn done(result: Result<Output, Failure>, work: Work, settings: &Settings, shared: &Shared, style: &Style) -> Done {
    let all = |messages: Vec<Message>| messages.into_iter().map(|m| said(m, shared, style, settings.drawn)).collect();
    let mut done = match result {
        Ok(mut output) => {
            let said = all(std::mem::take(&mut output.messages));
            Done { said, ..with_output(output, settings, shared) }
        }
        Err(Failure { error, messages }) if error.kind == Kind::Unsupported => {
            let failed = format!("This compiler does not support {} yet.", error.message);
            Done { failed: Some(failed), said: all(messages), ..Done::default() }
        }
        Err(Failure { error, messages }) => {
            let plain = |ascii| said(error.clone(), shared, &Style { color: false, ascii, ..style.clone() }, true).text;
            let plain = Some(vec![plain(style.ascii), plain(true)]);
            // Those of the entry and of all files on disk that it got to.
            let loaded = Some(settings.url.clone()).filter(|url| !url.is_empty());
            let loaded = loaded.into_iter().chain(shared.seen.borrow().0.iter().cloned()).collect();
            let error = Some(said(error, shared, style, true));
            Done { error, plain, loaded, said: all(messages), ..Done::default() }
        }
    };
    done.size = (shared.size.get() + done.css.as_ref().map_or(0, String::len)) as u32;
    done.missed = shared.seen.borrow().1.clone();
    done.whole = work.whole.map(str::to_owned);
    [done.statements, done.ran] = [work.statements as u32, work.ran as u32];
    done
}

/// What Dart Sass says about an entry that is not UTF-8.
fn not_text(path: &Path) -> Message {
    let text = system::read(path).unwrap_or_default();
    let before = &text[..text.find('\u{fffd}').unwrap_or(0)];
    let line = before.rfind('\n').map_or(0, |end| end + 1);
    let width = |text: &str| text.encode_utf16().count();
    let [offset, column] = [width(before), width(&before[line..])];
    let at = new_engine::Point { offset, line: before.matches('\n').count(), column };
    let (url, member) = (Some(disk::url_of(path)), "root stylesheet".to_owned());
    let context = text[line..].split_inclusive('\n').next().unwrap_or_default().to_owned();
    let calls = vec![new_engine::Call { url: url.clone(), line: at.line + 1, column: column + 1, member }];
    let spots = vec![Spot { url, start: at, end: at, text: String::new(), context, label: None }];
    Message { kind: Kind::Error, message: disk::NOT_TEXT.to_owned(), spots, calls }
}

/// Moves the first line of a map one column to the left. Only the first number
/// says where that line starts.
fn one_column_less(mappings: &mut String) {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let value = |digit: u8| DIGITS.iter().position(|d| *d == digit).unwrap_or(0);
    let Some(last) = mappings.bytes().position(|digit| value(digit) < 32) else { return };
    let column = mappings[..=last].bytes().rev().fold(0, |sum, digit| sum * 32 + value(digit) % 32);
    // The lowest bit is the sign.
    let (mut column, mut first) = (column.saturating_sub(2), String::new());
    loop {
        let more = if column >= 32 { 32 } else { 0 };
        first.push(DIGITS[column % 32 + more] as char);
        column /= 32;
        if more == 0 {
            break;
        }
    }
    mappings.replace_range(..=last, &first);
}

fn with_output(output: Output, settings: &Settings, shared: &Shared) -> Done {
    let mut css = output.css;
    if css.ends_with('\n') {
        css.pop();
    }
    let (mut mappings, sources) = output.map.map(|map| (map.mappings, map.sources)).unzip();
    if !settings.charset {
        if let Some(rest) = css.strip_prefix("@charset \"UTF-8\";\n") {
            css = rest.to_owned();
            // The map counts that line.
            mappings.iter_mut().for_each(|mappings| _ = mappings.remove(0));
        } else if let Some(rest) = css.strip_prefix('\u{feff}') {
            css = rest.to_owned();
            mappings.iter_mut().for_each(one_column_less);
        }
    }
    // The engine calls a file by its path.
    let url = |name: String| if name.starts_with('/') { disk::url_of(&disk::path_of(&name)) } else { name };
    let sources: Option<Vec<String>> = sources.map(|sources| sources.into_iter().map(url).collect());
    let contents = shared.texts.as_ref().map(|texts| {
        let texts = texts.borrow();
        let text = |name: &String| match (texts.get(name), name.split_once(',')) {
            (Some(text), _) => text.clone(),
            // This one is all in its name.
            (None, Some((_, text))) => disk::decode(text),
            _ => String::new(),
        };
        sources.iter().flatten().map(text).collect()
    });
    Done { css: Some(css), mappings, sources, contents, loaded: output.loaded.to_vec(), ..Done::default() }
}

/// Compiles for as long as JavaScript wants, or once if there is no session.
fn run(mut settings: Settings, line: Box<dyn Line>, keep: bool) {
    let disk = Disk::default();
    let file = settings.file.take().map(PathBuf::from);
    let path = file.as_ref().map(|file| disk.canonical(file));
    settings.url = match &path {
        Some(path) => disk::url_of(path),
        None => new_engine::usual_url(&settings.url),
    };
    let texts = settings.include_sources.then(Default::default);
    let entry = RefCell::new((String::new(), Syntax::Scss));
    let url = settings.url.clone();
    let entry_importer = settings.importers.len() as u32 - 1;
    let shared = Shared {
        line,
        disk,
        url,
        entry,
        texts,
        size: Cell::new(0),
        seen: Default::default(),
        names: Default::default(),
        looked: Default::default(),
        entry_importer,
        references: Default::default(),
    };
    let style = Style { ascii: settings.ascii, color: settings.color, directory: settings.directory.clone() };
    // Waits for the next compile, and reads what does not come from JavaScript.
    let next = || loop {
        let Some((text, syntax)) = shared.line.next() else { return false };
        shared.disk.forget();
        shared.size.set(0);
        shared.references.borrow_mut().clear();
        shared.names.borrow_mut().clear();
        *shared.seen.borrow_mut() = Default::default();
        shared.looked.borrow_mut().clear();
        shared.texts.iter().for_each(|texts| texts.borrow_mut().clear());
        let unread = match (text, &path) {
            (Some(text), _) => {
                *shared.entry.borrow_mut() = (text, syntax);
                return true;
            }
            (None, Some(path)) => match disk::read(path) {
                Ok(text) => {
                    *shared.entry.borrow_mut() = (text, syntax_of(path));
                    return true;
                }
                Err(e) if e == disk::NOT_TEXT => {
                    let failure = Failure { error: not_text(path), messages: Vec::new() };
                    shared.line.finish(done(Err(failure), Work::default(), &settings, &shared, &style));
                    if !keep {
                        return false;
                    }
                    continue;
                }
                Err(e) => vec![disk::shown(path), e],
            },
            (None, None) => vec!["There is nothing to compile.".to_owned()],
        };
        shared.line.finish(Done { unread: Some(unread), ..Done::default() });
        if !keep {
            return false;
        }
    };
    if !next() {
        return;
    }
    let remote = |(number, way): (usize, &Way)| Remote { shared: &shared, number: number as u32, way: way.clone() };
    let remotes: Vec<Remote> = settings.importers.iter().enumerate().map(remote).collect();
    let mut importers: Vec<&dyn Importer> = remotes.iter().map(|remote| remote as &dyn Importer).collect();
    let entry = importers.pop();
    let called: Vec<Called> =
        (0..settings.functions.len()).map(|number| Called { shared: &shared, number: number as u32 }).collect();
    let functions: Vec<(&str, &dyn host::Function)> =
        settings.functions.iter().zip(&called).map(|(name, called)| (name.as_str(), called as _)).collect();
    let [silence, fatal] =
        [&settings.silence, &settings.fatal].map(|names| names.iter().map(String::as_str).collect::<Vec<_>>());
    let options = Options {
        compressed: settings.compressed,
        style: style.clone(),
        messages: match (settings.quiet, settings.verbose) {
            (true, _) => Messages::None,
            (_, true) => Messages::All,
            _ => Messages::Some,
        },
        source_map: settings.source_map,
        functions: &functions,
        importers: &importers,
        entry,
        quiet_deps: settings.quiet_deps,
        silence: &silence,
        fatal: &fatal,
        ..Options::default()
    };
    let tell = |result, work| shared.line.finish(done(result, work, &settings, &shared, &options.style));
    let tree = FileTree::default();
    if !keep {
        return tell(compile(&tree, &settings.url, &options), Work::default());
    }
    // What was edited is no secret: every compile loads all files again.
    watch(&tree, &settings.url, &options, &mut |result, work| {
        tell(result, work);
        next().then(Vec::new)
    });
}

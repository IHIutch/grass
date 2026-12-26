//! Sessions of the engine for JavaScript. Each has a thread of its own, on which
//! `watch` keeps what the last compile did. Everything that JavaScript decides is
//! a question to it: the thread sends an event and waits for the answer, which
//! may come at any time. So promises need nothing from the engine.

use napi::bindgen_prelude::*;
use napi::threadsafe_function::{ThreadsafeFunction, ThreadsafeFunctionCallMode};
use napi_derive::napi;
use new_engine::host::{Context, Importer, Loaded, Syntax};
use new_engine::{watch, FileTree, Kind, Message, Messages, Options, Point, Spot, Style};
use std::cell::RefCell;
use std::sync::mpsc::{channel, Receiver, Sender};

#[cfg(not(feature = "system"))]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Everything that stays the same as long as a session lives.
#[napi(object)]
#[derive(Clone)]
pub struct Settings {
    pub url: String,
    pub compressed: bool,
    pub source_map: bool,
    pub ascii: bool,
    pub color: bool,
    pub directory: String,
    pub quiet_deps: bool,
    pub verbose: bool,
    pub quiet: bool,
    pub silence: Vec<String>,
    pub fatal: Vec<String>,
    /// For each importer the schemes that it never returns.
    pub importers: Vec<Vec<String>>,
}

#[napi(object)]
pub struct Place {
    pub url: Option<String>,
    pub start: Vec<u32>,
    pub end: Vec<u32>,
    pub text: String,
    pub context: String,
}

#[napi(object)]
pub struct Said {
    pub text: String,
    pub debug: bool,
    pub deprecation: Option<String>,
    pub message: String,
    pub span: Option<Place>,
    pub stack: Option<String>,
}

/// A question, or the result of a compile.
#[napi(object)]
#[derive(Default)]
pub struct Event {
    /// `canonicalize`, `load`, `css` or `error`.
    pub kind: String,
    /// The number of importers if it is that of the entry.
    pub importer: u32,
    pub url: String,
    pub from_import: bool,
    pub containing: Option<String>,
    pub css: Option<String>,
    pub mappings: Option<String>,
    pub sources: Option<Vec<String>>,
    pub loaded: Option<Vec<String>>,
    pub said: Option<Vec<Said>>,
    pub message: Option<String>,
    pub text: Option<String>,
    pub stack: Option<String>,
    pub span: Option<Place>,
    pub unsupported: Option<bool>,
    /// Why the compile started from nothing.
    pub whole: Option<String>,
    pub statements: u32,
    pub ran: u32,
}

/// What JavaScript says: go on with another compile, or an answer.
#[napi(object)]
pub struct Answer {
    pub error: Option<String>,
    /// The canonical URL or the text, if there is one.
    pub found: Option<String>,
    pub syntax: Option<String>,
    pub source_map_url: Option<String>,
    /// Whether an importer looked at the containing URL.
    pub looked: Option<bool>,
}

type Tell = ThreadsafeFunction<Event, (), Event, Status, false, true>;

enum Out {
    /// To the event loop, or to `wait` while JavaScript stands still.
    Later(Tell),
    Now(Sender<Event>),
}

struct Asker {
    out: Out,
    answers: RefCell<Receiver<Answer>>,
}

impl Asker {
    fn tell(&self, event: Event) {
        match &self.out {
            Out::Later(tell) => _ = tell.call(event, ThreadsafeFunctionCallMode::NonBlocking),
            Out::Now(out) => _ = out.send(event),
        }
    }

    fn ask(&self, event: Event) -> std::result::Result<Answer, String> {
        self.tell(event);
        let answer = self.answers.borrow().recv().map_err(|_| "the session is gone".to_owned())?;
        match answer.error {
            Some(error) => Err(error),
            None => Ok(answer),
        }
    }
}

struct Remote<'s> {
    asker: &'s Asker,
    number: u32,
    secret: Vec<String>,
}

impl Importer for Remote<'_> {
    fn canonicalize(&self, url: &str, context: &Context) -> std::result::Result<Option<String>, String> {
        let event = Event {
            kind: "canonicalize".to_owned(),
            importer: self.number,
            url: url.to_owned(),
            from_import: context.from_import,
            containing: context.peek().map(str::to_owned),
            ..Event::default()
        };
        let answer = self.asker.ask(event)?;
        if answer.looked == Some(true) {
            context.containing_url();
        }
        Ok(answer.found)
    }

    fn load(&self, url: &str) -> std::result::Result<Option<Loaded>, String> {
        let event =
            Event { kind: "load".to_owned(), importer: self.number, url: url.to_owned(), ..Event::default() };
        let answer = self.asker.ask(event)?;
        let syntax = match answer.syntax.as_deref() {
            Some("indented") => Syntax::Sass,
            Some("css") => Syntax::Css,
            _ => Syntax::Scss,
        };
        Ok(answer.found.map(|text| Loaded { text, syntax, source_map_url: answer.source_map_url }))
    }

    fn is_non_canonical(&self, scheme: &str) -> bool {
        self.secret.iter().any(|s| s == scheme)
    }
}

/// The place that a message is about.
fn place(message: &Message) -> Option<Place> {
    let numbers = |at: Point| [at.offset, at.line, at.column].map(|n| n as u32).to_vec();
    message.spots.first().cloned().map(|Spot { url, start, end, text, context, .. }| Place {
        url,
        start: numbers(start),
        end: numbers(end),
        text,
        context,
    })
}

/// Compiles again whenever an answer comes that belongs to no question.
fn run(settings: Settings, asker: Asker) {
    let importer = |(number, secret): (usize, &Vec<String>)| Remote {
        asker: &asker,
        number: number as u32,
        secret: secret.clone(),
    };
    let importers: Vec<Remote> = settings.importers.iter().enumerate().map(importer).collect();
    let importers: Vec<&dyn Importer> = importers.iter().map(|i| i as &dyn Importer).collect();
    let entry = Remote { asker: &asker, number: importers.len() as u32, secret: Vec::new() };
    let [silence, fatal] =
        [&settings.silence, &settings.fatal].map(|names| names.iter().map(String::as_str).collect::<Vec<_>>());
    let options = Options {
        compressed: settings.compressed,
        style: Style { ascii: settings.ascii, color: settings.color, directory: settings.directory.clone() },
        messages: match (settings.quiet, settings.verbose) {
            (true, _) => Messages::None,
            (_, true) => Messages::All,
            _ => Messages::Some,
        },
        source_map: settings.source_map,
        importers: &importers,
        entry: Some(&entry),
        quiet_deps: settings.quiet_deps,
        silence: &silence,
        fatal: &fatal,
        ..Options::default()
    };
    if asker.answers.borrow().recv().is_err() {
        return;
    }
    watch(&FileTree::default(), &settings.url, &options, &mut |result, work| {
        let said = |said: Vec<Message>| {
            let one = |m: Message| Said {
                text: m.text(&options.style),
                debug: m.kind == Kind::Debug,
                deprecation: if let Kind::Deprecation(name) = m.kind { Some(name.to_owned()) } else { None },
                span: place(&m),
                stack: (!m.calls.is_empty()).then(|| m.stack(&options.style)),
                message: m.message,
            };
            Some(said.into_iter().map(one).collect())
        };
        let mut event = match result {
            Ok(output) => {
                let (mappings, sources) = output.map.map(|map| (map.mappings, map.sources)).unzip();
                Event {
                    kind: "css".to_owned(),
                    css: Some(output.css),
                    mappings,
                    sources,
                    loaded: Some(output.loaded.to_vec()),
                    said: said(output.messages),
                    ..Event::default()
                }
            }
            Err(e) => Event {
                kind: "error".to_owned(),
                text: Some(e.error.text(&options.style)),
                stack: Some(e.error.stack(&options.style)),
                span: place(&e.error),
                unsupported: Some(e.error.kind == Kind::Unsupported),
                message: Some(e.error.message),
                said: said(e.messages),
                ..Event::default()
            },
        };
        event.whole = work.whole.map(str::to_owned);
        (event.statements, event.ran) = (work.statements as u32, work.ran as u32);
        asker.tell(event);
        // Nothing is in memory up front, so there are no edits to pass on.
        asker.answers.borrow().recv().ok().map(|_| Vec::new())
    });
}

#[napi]
pub struct Session {
    answers: Option<Sender<Answer>>,
    events: Option<Receiver<Event>>,
}

#[napi]
impl Session {
    /// Without `tell`, someone has to call `wait` for each event.
    #[napi(constructor)]
    pub fn new(settings: Settings, tell: Option<Function<Event, ()>>) -> Result<Self> {
        let (answers, asked) = channel();
        let (out, events) = match tell {
            Some(tell) => {
                let tell = tell.build_threadsafe_function().callee_handled::<false>().weak::<true>().build()?;
                (Out::Later(tell), None)
            }
            None => {
                let (sender, events) = channel();
                (Out::Now(sender), Some(events))
            }
        };
        let work = move || run(settings, Asker { out, answers: RefCell::new(asked) });
        // The system gives a thread only the part of its stack that it uses.
        std::thread::Builder::new().stack_size(64 << 20).spawn(work)?;
        Ok(Session { answers: Some(answers), events })
    }

    #[napi]
    pub fn answer(&self, answer: Answer) {
        if let Some(answers) = &self.answers {
            let _ = answers.send(answer);
        }
    }

    #[napi]
    pub fn wait(&self) -> Result<Event> {
        let events = self.events.as_ref().ok_or_else(|| Error::from_reason("events go to a function"))?;
        events.recv().map_err(|_| Error::from_reason("the session failed"))
    }

    /// Ends the thread, which frees what it kept.
    #[napi]
    pub fn close(&mut self) {
        self.answers = None;
    }
}

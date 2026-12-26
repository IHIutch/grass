//! The border to Node.js. Each compile runs on a thread of its own, which ends with
//! it or stays as a session that remembers what the last compile did. The thread
//! sends a question and waits for the answer, which may come at any time. So
//! promises need nothing from the engine.

use crate::values::Part;
use crate::{Answer, Answered, Done, Given, Question, Settings, Syntax, run, syntax};
use napi::bindgen_prelude::*;
use napi::threadsafe_function::{ThreadsafeFunction, ThreadsafeFunctionCallMode};
use napi_derive::napi;
use std::cell::Cell;
use std::sync::mpsc::{Receiver, Sender, channel};

#[cfg(not(feature = "system"))]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

type Event = Either<Question, Done>;
type Tell = ThreadsafeFunction<Event, (), Event, Status, false, true>;

/// What JavaScript says.
enum Word {
    /// Compile this, or the file again if there is no text.
    Start(Option<String>, Syntax),
    Answer(Given),
}

enum Out {
    /// To the event loop, or to `wait` while JavaScript stands still.
    Later(Tell),
    Now(Sender<Event>),
}

/// The end of the thread that talks to JavaScript.
struct Line {
    out: Out,
    words: Receiver<Word>,
    /// Whether JavaScript waits for the result of a compile.
    owes: Cell<bool>,
}

impl Line {
    fn tell(&self, event: Event) {
        match &self.out {
            Out::Later(tell) => _ = tell.call(event, ThreadsafeFunctionCallMode::NonBlocking),
            Out::Now(out) => _ = out.send(event),
        }
    }
}

impl crate::Line for Line {
    fn next(&self) -> Option<(Option<String>, Syntax)> {
        let Ok(Word::Start(text, syntax)) = self.words.recv() else { return None };
        self.owes.set(true);
        Some((text, syntax))
    }

    fn ask(&self, question: Question) -> Answered<Answer> {
        self.tell(Either::A(question));
        match self.words.recv() {
            Ok(Word::Answer(given)) => Answer::new(given),
            _ => Err("The compile was given up.".to_owned()),
        }
    }

    fn finish(&self, done: Done) {
        self.owes.set(false);
        self.tell(Either::B(done));
    }
}

impl Drop for Line {
    /// After a bug in the engine.
    fn drop(&mut self) {
        if self.owes.get() {
            let failed = Some("The compiler crashed.".to_owned());
            crate::Line::finish(self, Done { failed, crashed: true, ..Done::default() });
        }
    }
}

/// Lets the allocator give back what it doesn't need. It only looks when a block
/// is freed that is larger than the 32 MB it manages at once. Nobody writes to
/// this one, so it takes no memory.
#[napi]
pub fn tidy() {
    drop(std::hint::black_box(Vec::<u8>::with_capacity(64 << 20)));
}

/// The end of a thread that JavaScript has.
#[napi]
pub struct Thread {
    words: Option<Sender<Word>>,
    events: Option<Receiver<Event>>,
}

#[napi]
impl Thread {
    /// `keep` makes a session. Without `tell`, someone has to call `wait` for
    /// each event.
    #[napi(constructor)]
    pub fn new(settings: Settings, keep: bool, tell: Option<Function<Event, ()>>) -> Result<Self> {
        let (sender, words) = channel();
        let (out, events) = match tell {
            Some(tell) => {
                // Weak, so that it alone doesn't keep the program alive.
                let tell = tell.build_threadsafe_function().callee_handled::<false>().weak::<true>().build()?;
                (Out::Later(tell), None)
            }
            None => {
                let (sender, events) = channel();
                (Out::Now(sender), Some(events))
            }
        };
        let work = move || run(settings, Box::new(Line { out, words, owes: Cell::new(false) }), keep);
        // The system gives a thread only the part of its stack that it uses.
        std::thread::Builder::new().name("sass".to_owned()).stack_size(64 << 20).spawn(work)?;
        Ok(Thread { words: Some(sender), events })
    }

    fn say(&self, word: Word) {
        if let Some(words) = &self.words {
            // A thread that is gone said so.
            let _ = words.send(word);
        }
    }

    /// Compiles a text, or without one the file.
    #[napi]
    pub fn start(&self, text: Option<String>, language: Option<String>) {
        self.say(Word::Start(text, syntax(language.as_deref())));
    }

    #[napi]
    pub fn answer(
        &self,
        error: Option<String>,
        found: Option<String>,
        language: Option<String>,
        source_map_url: Option<String>,
        looked: Option<bool>,
        values: Option<Vec<Part>>,
        exact: Option<bool>,
    ) {
        self.say(Word::Answer((error, found, language, source_map_url, looked, values, exact)));
    }

    #[napi]
    pub fn wait(&self) -> Result<Event> {
        let events = self.events.as_ref().ok_or_else(|| Error::from_reason("events go to a function"))?;
        events.recv().map_err(|_| Error::from_reason("The compiler crashed."))
    }

    /// Ends the thread once it has nothing to do, which frees what it kept.
    #[napi]
    pub fn close(&mut self) {
        self.words = None;
    }
}

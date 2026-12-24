//! Runs the program. The top layer: it owns one of each layer below and is the
//! only code that knows them all.
//!
//! `eval` runs statements and expressions, which contain each other. `call`
//! arranges arguments and `loops` runs loops of arithmetic for it. `errors`
//! finds out where an error happened, `messages` keeps the warnings and
//! `origins` knows where values were written. `hosted` calls functions of the host.

mod call;
mod errors;
mod eval;
mod hosted;
mod loops;
mod messages;
mod meta;
mod origins;
mod watch;

pub use eval::Engine;
pub use origins::Track;

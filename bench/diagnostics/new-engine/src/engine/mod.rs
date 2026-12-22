//! Runs the program. The top layer: it owns one of each layer below and is the
//! only code that knows them all.
//!
//! `eval` runs statements and expressions, which contain each other. `call`
//! arranges arguments and `loops` runs loops of arithmetic for it.

mod call;
mod eval;
mod loops;

pub use eval::Engine;

use lasso::{Rodeo, Spur};
use rustc_hash::FxBuildHasher;

use std::cell::RefCell;
use std::fmt::{self, Display};

// Each thread has its own table. Keys are meaningful only on their originating
// thread, and resolved strings must stay within the table borrow.
// Hashed with Fx rather than lasso's default SipHash: interning sits on the
// parse and evaluation hot paths, and the rest of the compiler already keys
// identifier maps with Fx.
thread_local! {
    static STRINGS: RefCell<Rodeo<Spur, FxBuildHasher>> =
        RefCell::new(Rodeo::with_hasher(FxBuildHasher));
}

/// Keys index a **thread-local** interning table (see `STRINGS` above).
/// Ideally this type would be `!Send`/`!Sync` to make cross-thread misuse a
/// compile error: moving a key to another thread resolves it against that
/// thread's own (unrelated) table, silently yielding the wrong string or
/// panicking. In practice `Unit::Unknown(InternedString)` is stored in
/// `static LazyLock<...>` conversion tables (`crates/compiler/src/unit/conversion.rs`)
/// that require `Send + Sync`, so a `!Send`/`!Sync` marker is not viable
/// without restructuring those tables. Treat this doc comment as the
/// enforcement instead: do not send an `InternedString` (or any type
/// containing one) across threads and then resolve it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct InternedString(Spur);

impl InternedString {
    pub fn get_or_intern<T: AsRef<str>>(s: T) -> Self {
        STRINGS.with(|cell| Self(cell.borrow_mut().get_or_intern(s)))
    }

    /// The callback cannot return a borrow of the thread-local table. It must
    /// finish before interning another string, which needs a mutable borrow.
    pub fn with_str<R>(self, f: impl FnOnce(&str) -> R) -> R {
        STRINGS.with(|cell| f(cell.borrow().resolve(&self.0)))
    }
}

impl Display for InternedString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.with_str(|s| f.write_str(s))
    }
}

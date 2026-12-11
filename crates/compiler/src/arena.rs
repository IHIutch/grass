//! Drop-checked allocation into the per-compile parse arena.
//!
//! `bumpalo::Bump` never runs destructors. Any value placed in it that owns
//! heap memory (a `Vec`, `String`, `Box`, `Rc`, hash map, ...) leaks that
//! memory for good once the arena is freed. Every long-lived host (the napi
//! addon, watch mode, WASM in Workers) pays for that on every compile (#9).
//!
//! All AST allocation goes through [`AstArena`], whose methods reject any
//! type that needs dropping. A payload that would own heap data has to be
//! stored as arena slices or `&'a str` instead. `clippy.toml` bans every
//! `Bump` method that could take such a type, so new call sites can't skip
//! the check.

use bumpalo::Bump;

/// Arena allocation restricted to types whose destructors are no-ops.
///
/// The check is a post-monomorphization `const` assertion: `cargo build` and
/// `cargo test` reject an offending type with E0080, naming it in the
/// "erroneous constant" note. `cargo check` and Clippy stop before
/// monomorphization and do not run it.
pub(crate) trait AstArena {
    /// Moves `value` into the arena.
    fn alloc_node<T>(&self, value: T) -> &T;

    /// Collects `iter` into an arena slice. The iterator's own buffers (for
    /// example a drained `Vec`) are freed normally.
    fn alloc_nodes<T, I>(&self, iter: I) -> &[T]
    where
        I: IntoIterator<Item = T>,
        I::IntoIter: ExactSizeIterator;
}

impl AstArena for Bump {
    #[inline(always)]
    fn alloc_node<T>(&self, value: T) -> &T {
        const {
            assert!(
                !std::mem::needs_drop::<T>(),
                "arena-allocated type owns heap data that bumpalo never frees (#9)"
            );
        }
        #[allow(clippy::disallowed_methods)]
        self.alloc(value)
    }

    #[inline(always)]
    fn alloc_nodes<T, I>(&self, iter: I) -> &[T]
    where
        I: IntoIterator<Item = T>,
        I::IntoIter: ExactSizeIterator,
    {
        const {
            assert!(
                !std::mem::needs_drop::<T>(),
                "arena-allocated type owns heap data that bumpalo never frees (#9)"
            );
        }
        #[allow(clippy::disallowed_methods)]
        self.alloc_slice_fill_iter(iter)
    }
}

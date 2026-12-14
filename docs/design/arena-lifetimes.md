# Parse arena ownership

## Finding and scope

At `c052e4ed`, a safe Rust custom function could save a user-defined mixin
in thread-local storage. After compilation, formatting the saved `Value`
followed `Mixin::fmt` into the freed body slice. Miri reported a dangling
reference while formatting `&[AstStmt]`. This refutes the old claim that all
uses of the erased stylesheet lifetime end with the visitor. Draining scope
maps cannot invalidate or recall a clone held by caller code.

The review for #88 covers the four lifetime-erasure helpers in
`crates/compiler/src/ast/mod.rs`, their callers and the callback paths that
can retain their results. The original callback boundary was **unsound**.
The fix at `e0f937f9` passes the regression cases below. A universal safety
claim over all features, targets and dependency resolutions remains
**unproved**. This review excludes interning, native JS handles and the
internals of third-party allocators.

## Ownership rules

- **Standalone parsing.** On success, `parse_stylesheet` deliberately forgets
  its bump arena before returning the public stylesheet. It must retain the
  allocation even when callers clone or dismantle the result. Parse errors
  return before erasure and free the arena. This API still leaks by design.
- **Entry and imported stylesheets.** `compile_impl` owns the arena through
  serialization, including the interval after `Visitor::finish`. Imported
  sheets use that same arena in `parse_file_with_syntax`. The parser stores
  statement slices via `AstArena`, copies text via `alloc_str` and owns the
  canonical path. Never borrow source-buffer, option or temporary path data
  into these erased trees. A new borrowed AST field needs this check again.
- **Escaping values.** `Visitor::for_compile` gives the root scope pool an
  owning `Rc<Bump>` before evaluation. Module scopes share the pool via
  `new_sharing_pool`. Imports, closures and content blocks share it through
  `capture` and `new_closure`. Both user-defined callable variants carry an
  environment with these scopes. Cloning them, including inside lists, maps
  or argument lists, preserves ownership. Keep the declaration and captured
  environment together. Never export a bare erased AST reference.
- **Teardown and reentry.** `Visitor::drop` drains cycles on normal return,
  errors and unwinding. A saved callable keeps the whole arena live until
  the last owner drops. Forgetting a value can prolong retention. It cannot
  free the arena early. The source map and active scopes are per compilation.
  `run_user_defined_callable` checks pool identity before binding arguments,
  including calls through `meta.call` and `meta.apply`. A nested compile has
  its own pool even on the same thread. The builtin dispatch also checks
  that a callback did not replace the visitor with one using another arena.
- **Dynamic signatures.** `parse_dynamic_signature` caches the declaration
  only on the current visitor. `bind_dynamic_args` evaluates defaults there
  and passes values to the callback. Reusable builtins and options store
  signature text. Moving the parsed cache there would invalidate both
  arena references and source spans.
- **CSS conditions.** Rebuilt conditions and interpolations now use
  `ConditionResult<'a>` tied to the visitor's arena. Serialization produces
  owned strings. The former reference and interpolation lifetime conversions
  have been deleted.

## Evidence and trust boundary

Reviewed on 2026-12-14 against the workspace lockfile, using Google's Rust
review skills at `f42c0bc`. The argument relies on Rust reference validity,
`Rc` retaining its allocation while a strong owner exists, and bumpalo's
safe allocation API preserving borrowed storage until reset or drop. The
compiler never resets the shared arena. Recheck these assumptions when
changing allocator, scope ownership, public callback types or cache lifetime.

On aarch64 macOS, use the following checks from the repository root.

```sh
MIRIFLAGS=-Zmiri-disable-isolation cargo +nightly miri test -p grass_compiler \
  --no-default-features --features custom-builtin-fns --test arena_callbacks
cargo run --release --manifest-path fuzz/Cargo.toml --bin leak_probe
```

Miri on Rust 1.96.0-nightly (`3b1b0ef4d`, bumpalo 3.20.3) needed host
working-directory access. The original witness used a signature callback.
The regression suite exercises both registration APIs, imported and nested
values, reentry, failure, panic unwinding and signature reuse. All six tests
passed. The release probe (Rust 1.94.0, fuzz lockfile, bumpalo 3.20.4)
measured zero net live-byte growth in 30 cases, each with 100 warmups and
10,000 measured iterations. Two cases retain and then release a callback
value after success and failure. These measurements do not bound peak
memory or memory retained intentionally by a caller.

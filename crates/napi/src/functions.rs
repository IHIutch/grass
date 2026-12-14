//! Sync `functions` bridge (todo #221 slice 2): registers JS callbacks as
//! grass `Builtin::Dynamic` closures (todo #221 slice 1,
//! `Options::add_custom_fn_with_signature`), invoked directly on the JS
//! thread while `compile`/`compileString` run.
//!
//! Compiler callbacks must be Send + Sync. Sync closures capture only a
//! slot in the calling thread's stack of functions. Each nested compilation
//! gets its own slots and releases them on return, setup error or unwind.
//!
//! For async calls the JS-side TSFN callback owns the FunctionRef and
//! borrows it with the callback environment. Dropping a worker handle
//! releases the TSFN. Node finalization frees the registered callback,
//! and napi-rs handles reference deletion in FunctionRef::drop. References
//! still local on setup failure drop directly on the JS thread.
//!
//! ## Async calling convention (Phase A, slice 3)
//!
//! `compileAsync`/`compileStringAsync` upgrade each `JsFunctionRef` into an
//! [`AsyncJsFunctionRef`] on the JS thread, *before* the `AsyncTask` is
//! constructed (see `lib.rs`'s `take_async_functions`), via
//! [`JsFunctionRef::into_threadsafe`]. That upgrade builds a
//! `ThreadsafeFunction` whose call data is `(Vec<WireValue>,
//! mpsc::Sender<Result<WireValue, String>>)` —
//! [`WireValue`](crate::wire::WireValue) is a `Send`, `Env`-free stand-in
//! for `Value` (which is `Rc`-based and therefore `!Send`), used only to
//! survive the thread hop; see `wire.rs`.
//!
//! `AsyncJsFunctionRef::call` (invoked from `Task::compute()`, i.e. a libuv
//! worker thread) marshals its args to `WireValue`, sends them across via
//! `tsfn.call(_, Blocking)`, and blocks on an `mpsc::Receiver` for the
//! response. Getting the *return value* (or a thrown exception) back out of
//! a `ThreadsafeFunction` call is the part napi's high-level
//! `call_with_return_value` doesn't handle safely for us: it treats a
//! thrown JS exception as an unrecoverable `napi_fatal_error` (process
//! abort) rather than a value we can hand back through our channel — and
//! Sass custom functions throwing is completely normal (invalid-argument
//! errors, etc.), so using it would mean "any custom function throws"
//! crashes the whole Node process. Instead, `into_threadsafe` registers a
//! **dummy no-op JS function** (`noop_callback`) as the `ThreadsafeFunction`'s
//! nominal call target (required by the napi API, but never meaningfully
//! invoked — its result is discarded), and does the *real* work by hand
//! inside the threadsafe callback itself: re-fetch the real `JsFunction` via
//! the captured `FunctionRef` (sound here — the callback runs on the JS thread, the
//! same invariant `JsFunctionRef` already relies on for the sync path),
//! call it directly, catch a thrown exception as a plain `Result::Err`, and
//! send the outcome (`Ok(WireValue)` or `Err(String)`) over the channel
//! ourselves. The callback itself always returns `Ok(Vec::new())` to the
//! framework, so the framework's own (unused) invocation of the dummy
//! target never hits a fatal-error path.
//!
//! **Async-returning JS functions** (an `async function`, or anything
//! returning a `Promise`) are explicitly unsupported: real
//! dart-sass awaits a Promise return in `compileAsync`, but doing that here
//! would mean blocking a libuv worker thread on `rx.recv()` while the result
//! depends on the JS thread's microtask queue draining — instead of
//! attempting it, the callback checks `js_return.is_promise()` immediately
//! after calling the function and, if true, observes rejection and sends a clear error
//! (`PROMISE_RETURN_ERR`) over the channel without ever waiting on the
//! promise to settle. This also transparently covers the riskiest
//! re-entrancy shape (an async custom function that itself `await`s a
//! nested `compileStringAsync`): since calling an `async function` always
//! returns a `Promise` *synchronously* (before any internal `await`
//! resumes), the promise check fires immediately — the nested compile is
//! never awaited by us, so there is nothing to deadlock on. See todo #221's
//! slice 3 report for the concurrency/re-entrancy stress-probe results this
//! reasoning was verified against.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{mpsc, Arc};

use napi::bindgen_prelude::{
    FnArgs, FromNapiValue, Function, FunctionRef, JsObjectValue, JsValue, Object, Unknown,
};
use napi::threadsafe_function::{
    ThreadsafeCallContext, ThreadsafeFunction, ThreadsafeFunctionCallMode,
};
use napi::{sys, Env, Error, Result, Status, ValueType};

use grass_compiler::codemap::Span;
use grass_compiler::sass_value::{ArgumentResult, Value};
use grass_compiler::{Options, Result as SassResult, Visitor};

use crate::values::{js_value_to_sass, sass_value_to_js};
use crate::wire::{value_to_wire, wire_to_sass, WireValue};

thread_local! {
    static SYNC_FUNCTIONS: RefCell<Vec<Rc<JsFunctionRef>>> = const { RefCell::new(Vec::new()) };
}

/// Owned by the synchronous entry point for the duration of compilation.
struct FunctionScope(usize);

impl FunctionScope {
    fn new() -> Self {
        Self(SYNC_FUNCTIONS.with_borrow(Vec::len))
    }
}

impl Drop for FunctionScope {
    fn drop(&mut self) {
        SYNC_FUNCTIONS.with_borrow_mut(|stack| stack.truncate(self.0));
    }
}

/// A persistent reference to a JS function passed via `CompileOptions.functions`,
/// together with the `Env` it was created from. See the module doc comment
/// for the full thread-safety argument.
pub struct JsFunctionRef {
    env: Env,
    // FunctionRef fixes its argument and return types across invocations.
    // Only the persistent function reference survives. The signature's
    // 'static handles are created and consumed inside each sync entry or
    // TSFN callback scope, before returning an owned Sass or wire value.
    func_ref: FunctionRef<Unknown<'static>, Unknown<'static>>,
}

impl JsFunctionRef {
    fn call(&self, args: &[Value], span: Span) -> SassResult<Value> {
        let env = self.env;

        let func = self
            .func_ref
            .borrow_back(&env)
            .map_err(|e| napi_err_to_sass(&e, span))?;

        let mut js_args = Vec::with_capacity(args.len());
        for arg in args {
            js_args.push(sass_value_to_js(env, arg).map_err(|e| napi_err_to_sass(&e, span))?);
        }

        // The JS-facing callback signature is `(args: Value[]) => Value`
        // (matching the real Sass JS API) — a SINGLE array argument, not
        // one JS argument per Sass argument. `JsFunction::call` passes each
        // slice element as its own positional JS argument, so `js_args`
        // must be wrapped into one array value first.
        let args_array =
            crate::values::to_unknown(env, js_args).map_err(|e| napi_err_to_sass(&e, span))?;

        match func.call(args_array) {
            Ok(js_return) => {
                reject_promise(&env, js_return, SYNC_PROMISE_RETURN_ERR)
                    .map_err(|msg| string_err_to_sass(msg, span))?;
                js_value_to_sass(env, js_return).map_err(|e| napi_err_to_sass(&e, span))
            }
            // A thrown JS exception. `napi::Error::from` (invoked internally
            // by `JsFunction::call` on a pending exception) stringifies the
            // thrown value via `coerce_to_string` — for a thrown `Error`
            // object this reproduces JS's default `Error.prototype.toString`
            // (`"Error: <message>"`); for a thrown bare string/value it's
            // that value's string coercion. Real dart-sass instead exposes
            // `.message`/`.sassMessage` as distinct fields plus a formatted
            // source frame; slice 2 does not replicate that distinction,
            // documented divergence (todo #221 slice 2 report).
            Err(e) => Err(napi_err_to_sass(&e, span)),
        }
    }
}

impl FromNapiValue for JsFunctionRef {
    unsafe fn from_napi_value(env: sys::napi_env, napi_val: sys::napi_value) -> Result<Self> {
        // SAFETY: FromNapiValue supplies a live local handle in this env.
        // Unknown accepts every type and is consumed in this conversion.
        let unknown = unsafe { Unknown::from_napi_value(env, napi_val)? };
        if unknown.get_type()? != ValueType::Function {
            return Err(Error::from_reason(
                "`functions` values must be JS functions".to_owned(),
            ));
        }

        let func: Function<'_, Unknown<'static>, Unknown<'static>> =
            Function::from_unknown(unknown)?;
        let func_ref = func.create_ref()?;

        Ok(JsFunctionRef {
            env: Env::from(env),
            func_ref,
        })
    }
}

fn napi_err_to_sass(err: &Error, span: Span) -> Box<grass_compiler::Error> {
    (err.reason.clone(), span).into()
}

/// Keep the guard local so registration errors and nested calls restore
/// exactly the previous slots, even when the compiler unwinds.
pub(crate) fn with_functions<T>(
    mut options: Options<'static>,
    functions: Option<HashMap<String, JsFunctionRef>>,
    compile: impl FnOnce(&Options<'static>) -> Result<T>,
) -> Result<T> {
    let Some(functions) = functions else {
        return compile(&options);
    };
    let _scope = FunctionScope::new();
    for (signature, func_ref) in functions {
        let slot = SYNC_FUNCTIONS.with_borrow_mut(|stack| {
            stack.push(Rc::new(func_ref));
            stack.len() - 1
        });

        options = options
            .add_custom_fn_with_signature(
                signature,
                move |mut args: ArgumentResult, _: &mut Visitor| {
                    let span = args.span();

                    let mut sass_args = Vec::new();
                    let mut i = 0;
                    while let Some(spanned) = args.get_positional(i) {
                        sass_args.push(spanned.node);
                        i += 1;
                    }

                    // Release the borrow before JS can reenter compilation.
                    let handle = SYNC_FUNCTIONS
                        .with_borrow(|stack| stack.get(slot).cloned())
                        .ok_or_else(|| {
                            string_err_to_sass("Missing synchronous callback".into(), span)
                        })?;
                    handle.call(&sass_args, span)
                },
            )
            .map_err(|e| Error::from_reason(e.to_string()))?;
    }

    compile(&options)
}

// --- Async calling convention (todo #221 slice 3) --------------------------
// See this module's doc comment, `## Async calling convention` section, for
// the full design rationale.

const SYNC_PROMISE_RETURN_ERR: &str = "custom functions returning a Promise are not supported \
     in synchronous compilation";

/// The error message produced when a `functions` callback returns a
/// `Promise` under `compileAsync`/`compileStringAsync`. Real
/// dart-sass awaits such a return value; grass's blocking-channel calling
/// convention cannot safely do that (see the module doc comment), so this
/// is a deliberate, documented gap rather than a silent hang or a value
/// mis-marshalled as if it were a plain `Value`.
const PROMISE_RETURN_ERR: &str = "async custom functions returning a Promise are not yet \
     supported in compileAsync; use a synchronous function";

/// Observe rejection on the JS thread before reporting the unsupported
/// return. Use Promise.prototype.then directly so own catch/then properties
/// cannot intercept the handler. It captures no handles or compiler state
/// and returns undefined, so the derived Promise fulfills on either path.
pub(crate) fn reject_promise(
    env: &Env,
    value: Unknown<'_>,
    message: &str,
) -> std::result::Result<(), String> {
    if !value.is_promise().map_err(|e| e.to_string())? {
        return Ok(());
    }

    fn observe(env: &Env, value: Unknown<'_>) -> Result<()> {
        let promise: Function<'_, (), Unknown<'_>> =
            env.get_global()?.get_named_property("Promise")?;
        let prototype: Object<'_> = promise.get_named_property("prototype")?;
        let then: Function<'_, FnArgs<(Unknown<'_>, Unknown<'_>)>, Unknown<'_>> =
            prototype.get_named_property("then")?;
        let ignore: Function<'_, (), ()> =
            env.create_function_from_closure("ignoreRejection", |_| Ok(()))?;
        then.apply(
            value,
            FnArgs::from((ignore.to_unknown(), ignore.to_unknown())),
        )?;
        Ok(())
    }

    observe(env, value).map_err(|e| e.to_string())?;
    Err(message.to_owned())
}

type ThreadsafeCallArgs = (
    Vec<WireValue>,
    mpsc::Sender<std::result::Result<WireValue, String>>,
);

/// A JS `functions` callback usable from `Task::compute()` (i.e. off the JS
/// thread) — todo #221 slice 3's async calling convention. Built via
/// [`JsFunctionRef::into_threadsafe`] on the JS thread; [`Self::call`] is
/// meant to be invoked from a libuv worker thread.
pub struct AsyncJsFunctionRef {
    tsfn: ThreadsafeFunction<
        ThreadsafeCallArgs,
        Unknown<'static>,
        Vec<Unknown<'static>>,
        Status,
        false,
    >,
}

impl AsyncJsFunctionRef {
    pub(crate) fn call(&self, args: &[Value], span: Span) -> SassResult<Value> {
        let mut wire_args = Vec::with_capacity(args.len());
        for arg in args {
            let wire = value_to_wire(arg).map_err(|kind| unsupported_wire_value_err(kind, span))?;
            wire_args.push(wire);
        }

        let (tx, rx) = mpsc::channel();
        let status = self
            .tsfn
            .call((wire_args, tx), ThreadsafeFunctionCallMode::Blocking);
        if status != Status::Ok {
            return Err(string_err_to_sass(
                format!("failed to schedule JS callback: {status:?}"),
                span,
            ));
        }

        match rx.recv() {
            Ok(Ok(wire)) => Ok(wire_to_sass(wire)),
            Ok(Err(msg)) => Err(string_err_to_sass(msg, span)),
            // The JS-thread callback dropped `tx` without sending — this
            // would only happen if the threadsafe function itself was
            // aborted/released mid-call (e.g. process teardown racing this
            // compile), not a normal error path.
            Err(_) => Err(string_err_to_sass(
                "the JS callback thread was dropped before responding".to_owned(),
                span,
            )),
        }
    }
}

impl JsFunctionRef {
    /// Upgrades this reference into a [`ThreadsafeFunction`]-backed handle
    /// callable from `Task::compute()` (off the JS thread) — todo #221
    /// slice 3. Must be called on the JS thread that owns `self.env`, same
    /// as everywhere else this type is touched; the intended call site is
    /// `compile_async`/`compile_string_async`'s synchronous body, before an
    /// `AsyncTask` is constructed (see `lib.rs`'s `take_async_functions`).
    ///
    /// See this module's doc comment for the full design: a dummy no-op JS
    /// function is registered as the `ThreadsafeFunction`'s nominal target
    /// (required by the napi API, but never meaningfully invoked) — the
    /// *real* call happens by hand, inside the threadsafe callback itself,
    /// using `self`'s `FunctionRef` (still valid there: the callback
    /// runs on the JS thread, the same invariant `JsFunctionRef` already
    /// relies on for the sync path).
    pub(crate) fn into_threadsafe(self) -> Result<AsyncJsFunctionRef> {
        let Self {
            env: outer_env,
            func_ref,
        } = self;
        let noop: Function<'_, Unknown<'static>, Unknown<'static>> =
            outer_env.create_function("grass_async_fn_target", noop_callback)?;

        let tsfn = noop
            .build_threadsafe_function::<ThreadsafeCallArgs>()
            .callee_handled::<false>()
            .build_callback(
                move |ctx: ThreadsafeCallContext<ThreadsafeCallArgs>| -> Result<Vec<Unknown<'static>>> {
                    let (wire_args, tx) = ctx.value;
                    let env = ctx.env;

                    let outcome: std::result::Result<WireValue, String> = (|| {
                        let func = func_ref
                            .borrow_back(&env)
                            .map_err(|e| e.reason.clone())?;

                        let mut js_args = Vec::with_capacity(wire_args.len());
                        for w in wire_args {
                            let v = wire_to_sass(w);
                            js_args.push(sass_value_to_js(env, &v).map_err(|e| e.reason.clone())?);
                        }
                        // Same single-array-argument convention as the sync path
                        // — see `JsFunctionRef::call`'s comment.
                        let args_array = crate::values::to_unknown(env, js_args)
                            .map_err(|e| e.reason.clone())?;

                        match func.call(args_array) {
                            Ok(js_return) => {
                                reject_promise(&env, js_return, PROMISE_RETURN_ERR)?;
                                let v = js_value_to_sass(env, js_return)
                                    .map_err(|e| e.reason.clone())?;
                                value_to_wire(&v).map_err(unsupported_wire_value_message)
                            }
                            Err(e) => Err(e.reason.clone()),
                        }
                    })();

                    // Always send SOMETHING and always return Ok(..) — the
                    // worker thread's `rx.recv()` must never be left hanging,
                    // and letting this closure return Err would route through
                    // napi's fatal-error/process-abort path (see module doc).
                    let _ = tx.send(outcome.map_err(|msg| callback_error(&env, msg)));
                    Ok(Vec::new())
                },
            )?;

        Ok(AsyncJsFunctionRef { tsfn })
    }
}

fn unsupported_wire_value_message(kind: &str) -> String {
    format!(
        "grass's `functions` bridge does not yet support Sass {kind} values (todo #221 slice \
         2/3). Supported types: booleans, null, numbers, strings, lists."
    )
}

fn unsupported_wire_value_err(kind: &str, span: Span) -> Box<grass_compiler::Error> {
    string_err_to_sass(unsupported_wire_value_message(kind), span)
}

fn string_err_to_sass(msg: String, span: Span) -> Box<grass_compiler::Error> {
    (msg, span).into()
}

/// Property access and instanceof can leave an exception pending even when
/// napi-rs reports a generic failure. Consume it before the TSFN calls its
/// nominal target. Only the owned diagnostic may travel to the worker.
pub(crate) fn callback_error(env: &Env, fallback: String) -> String {
    fn take_exception(env: &Env) -> Result<Option<Unknown<'_>>> {
        let mut pending = false;
        // SAFETY: Called inside the active TSFN JS callback with its own
        // environment and writable local output. Check status before use.
        napi::check_status!(unsafe { sys::napi_is_exception_pending(env.raw(), &mut pending) })?;
        if !pending {
            return Ok(None);
        }
        let mut raw = std::ptr::null_mut();
        // SAFETY: Same callback scope, no intervening JS. On success Node
        // writes the thrown value into raw and clears the pending exception.
        napi::check_status!(unsafe {
            sys::napi_get_and_clear_last_exception(env.raw(), &mut raw)
        })?;
        // SAFETY: The successful call produced a local handle in this env.
        // Unknown accepts any JS type. Its borrow ends within this callback.
        unsafe { Unknown::from_napi_value(env.raw(), raw).map(Some) }
    }

    let exception = match take_exception(env) {
        Ok(Some(value)) => value,
        Ok(None) => return fallback,
        Err(err) => return err.to_string(),
    };
    match exception
        .coerce_to_string()
        .and_then(|s| s.into_utf8()?.into_owned())
    {
        Ok(message) => message,
        // A custom toString can itself throw. Do not recursively format it.
        Err(_) => match take_exception(env) {
            Ok(_) => fallback,
            Err(err) => err.to_string(),
        },
    }
}

/// Node-API treats a null callback return as undefined when no exception
/// is pending. The TSFN ignores this nominal target's result, so no handle
/// needs to be allocated or read.
///
/// # Safety
/// Registered only as a Node-API callback. Neither argument is accessed.
pub(crate) unsafe extern "C" fn noop_callback(
    _env: sys::napi_env,
    _info: sys::napi_callback_info,
) -> sys::napi_value {
    std::ptr::null_mut()
}

/// Registers `functions` (signature string -> JS callback) onto `options`
/// for the ASYNCHRONOUS entry points (`compileAsync`/`compileStringAsync`),
/// todo #221 slice 3. `functions` must already be upgraded via
/// [`JsFunctionRef::into_threadsafe`] (a JS-thread-only step, performed in
/// `compile_async`/`compile_string_async`'s synchronous body before the
/// `AsyncTask` is constructed — see `lib.rs`'s `take_async_functions`). This
/// function itself touches no `Env` and is safe to call from
/// `Task::compute()` (off the JS thread), matching where it's actually used.
pub fn register_functions_async(
    mut options: Options<'static>,
    functions: HashMap<String, AsyncJsFunctionRef>,
) -> Result<Options<'static>> {
    for (signature, func_ref) in functions {
        let handle = Arc::new(func_ref);

        options = options
            .add_custom_fn_with_signature(
                signature,
                move |mut args: ArgumentResult, _: &mut Visitor| {
                    let span = args.span();

                    let mut sass_args = Vec::new();
                    let mut i = 0;
                    while let Some(spanned) = args.get_positional(i) {
                        sass_args.push(spanned.node);
                        i += 1;
                    }

                    handle.call(&sass_args, span)
                },
            )
            .map_err(|e| Error::from_reason(e.to_string()))?;
    }

    Ok(options)
}

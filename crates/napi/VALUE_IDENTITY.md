# Native Sass value identity

The native binding requires Node-API 8 for
[object type tags](https://nodejs.org/api/n-api.html#napi_type_tag_object).
The package loader skips the addon below 8. Direct consumers of a
`.node` file must meet the same minimum. Grass's separate WASM build
doesn't expose these classes.

The lockfile moves napi from 3.10.5 to 3.17.0, napi-derive from 3.5.10 to
3.8.0 and the derive backend from 5.1.2 to 9.0.0. Keep the `napi8` feature
enabled. The pre-8 and wasm paths in napi-rs do not enforce these tags.
Recheck these boundaries when updating the runtime or code generator.

* **Construction.** The generated JS constructors and the Rust-to-JS
  class conversion wrap the allocation and stamp its class tag. This also
  covers callback arguments and values returned by `SassList.contents`.
  A failed wrap or stamp must fail construction.
* **Callback returns and list elements.** Both callback bridges and nested
  list construction use `js_value_to_sass`. JavaScript `instanceof` selects
  a candidate. The generated `FromNapiRef` unwraps an opaque pointer,
  validates the actual object's tag and registers a shared borrow before
  dereferencing it. A mismatch ends conversion. Each synchronous
  `NativeBorrowScope` covers one conversion to owned data on the JS thread.
  No reference crosses a JS call, recursive array conversion or worker hop.
* **Accessors.** The generated field getters and setters use
  `class_accessor_unwrap_this`. The explicit contents getter uses the
  callback receiver path. Both check the tag before creating a typed
  receiver, even when the accessor is called directly with another object.

This relies on the native host keeping tags attached to the exact object,
napi-rs maintaining the wrap and borrow guards, and other native code
respecting tag ownership. The [generated tags](https://docs.rs/crate/napi/3.17.0/source/src/bindgen_runtime/type_tag.rs)
derive from crate name, version, module and Rust class. They identify a
class across copies of an addon. Do not load incompatible builds sharing a
tag into one process or reuse the same identity for a changed representation.
Tags cannot defend against a native addon that deliberately reuses them or
replaces a wrap. JavaScript prototypes and properties carry no such authority.

The regression cases in `test.mjs` exercise each pair of classes, ordinary
objects, prototype-only objects, direct accessors and recovery after rejected
sync and async returns. These tests sample host behavior. They do not
establish general handle lifetime, teardown or allocation-failure guarantees.

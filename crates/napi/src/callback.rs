//! A compile makes one synchronous round trip at a time per JS method.
//! Queue only a notification. napi-rs 3.17's call_js_cb returns on a null
//! environment before reclaiming its boxed call data. Keeping the arguments
//! and sole reply sender here lets finalization disconnect the receiver
//! even if Node never invokes the JS callback.

use std::ffi::c_void;
use std::ptr;
use std::sync::{Arc, Mutex};

use napi::bindgen_prelude::{JsValue, NativeBorrowBarrier};
use napi::threadsafe_function::ThreadsafeFunctionHandle;
use napi::{sys, Env, Error, Result, Status};

struct Slot<T> {
    handle: Option<Arc<ThreadsafeFunctionHandle>>,
    pending: Option<T>,
}

type Shared<T> = Arc<Mutex<Slot<T>>>;

pub(crate) struct Callback<T>(Shared<T>);

// Only Node's JS thread owns this allocation, including the FunctionRef
// captured by invoke. The worker can reach only the shared slot.
struct Context<T> {
    slot: Shared<T>,
    invoke: Box<dyn Fn(Env, T)>,
}

impl<T: Send + 'static> Callback<T> {
    pub(crate) fn new(env: Env, invoke: impl Fn(Env, T) + 'static) -> Result<Self> {
        let name = env.create_string("grass:callback")?;
        let handle = ThreadsafeFunctionHandle::null();
        let slot = Arc::new(Mutex::new(Slot {
            handle: Some(handle.clone()),
            pending: None,
        }));
        let context = Box::into_raw(Box::new(Context {
            slot: slot.clone(),
            invoke: Box::new(invoke),
        }));
        let mut raw = ptr::null_mut();
        // SAFETY: Called during option conversion on the owning JS thread.
        // name was created in this live scope. Node-API permits a null function
        // with custom dispatch and a null optional resource. One producer
        // owns the initial count. Both callbacks use the same T and the same
        // stable Box pointer, valid until finalize. raw is writable here.
        let status = unsafe {
            sys::napi_create_threadsafe_function(
                env.raw(),
                ptr::null_mut(),
                ptr::null_mut(),
                name.raw(),
                0,
                1,
                context.cast(),
                Some(finalize::<T>),
                context.cast(),
                Some(dispatch::<T>),
                &mut raw,
            )
        };
        if status != sys::Status::napi_ok {
            // SAFETY: Failed registration transfers no ownership. This is
            // the original Box pointer and no callback can access it.
            drop(unsafe { Box::from_raw(context) });
            return Err(Error::new(Status::from(status), "creating Grass callback"));
        }
        handle.set_raw(raw);
        Ok(Self(slot))
    }

    pub(crate) fn call(&self, args: T) -> Status {
        let mut slot = self.0.lock().unwrap();
        let Some(handle) = &slot.handle else {
            return Status::Closing;
        };
        if slot.pending.is_some() {
            return Status::QueueFull;
        }
        // SAFETY: The private handle owns one Node-API producer count. The
        // lock excludes release and finalization through this nonblocking
        // call. dispatch ignores the null data pointer and takes the slot
        // under this same lock, so it cannot observe a half-published call.
        let status = unsafe {
            sys::napi_call_threadsafe_function(
                handle.get_raw(),
                ptr::null_mut(),
                sys::ThreadsafeFunctionCallMode::nonblocking,
            )
        };
        if status == sys::Status::napi_ok {
            slot.pending = Some(args);
        } else if status == sys::Status::napi_closing {
            // Node consumes our producer count on Closing. Disarm Drop.
            handle.set_raw(ptr::null_mut());
            slot.handle.take();
        }
        Status::from(status)
    }
}

impl<T> Drop for Callback<T> {
    fn drop(&mut self) {
        // Release the producer even though Node still owns the context.
        self.0.lock().unwrap().handle.take();
    }
}

/// # Safety
/// Registered only by Callback<T>::new. Node must supply its original
/// context on the owning JS thread before finalization for live deliveries.
unsafe extern "C" fn dispatch<T>(
    env: sys::napi_env,
    _: sys::napi_value,
    context: *mut c_void,
    _: *mut c_void,
) {
    if env.is_null() {
        return; // No queue allocation. Finalization cancels the slot.
    }
    // SAFETY: The live delivery contract keeps this initialized Context<T>
    // box alive for the callback. Only a shared borrow is needed, including
    // during JS re-entry. The worker accesses the slot through its mutex.
    let context = unsafe { &*context.cast::<Context<T>>() };
    let args = context.slot.lock().unwrap().pending.take();
    if let Some(args) = args {
        // Match napi-rs dispatch when JS re-enters argument conversion.
        let _barrier = NativeBorrowBarrier::new();
        (context.invoke)(Env::from_raw(env), args);
    }
}

/// # Safety
/// Node must call this once on the owning JS thread with the finalize data
/// registered by Callback<T>::new, after the last live dispatch returns.
unsafe extern "C" fn finalize<T>(_: sys::napi_env, data: *mut c_void, _: *mut c_void) {
    // SAFETY: Successful registration transferred this exact Box pointer
    // to Node. No live dispatch borrows it and the worker only has an Arc
    // to its slot. Reclaiming it here drops the JS references on their owner.
    drop(unsafe { Box::from_raw(data.cast::<Context<T>>()) });
}

impl<T> Drop for Context<T> {
    fn drop(&mut self) {
        // Either the worker already released the producer, or shutdown
        // reached us first. Close the slot before waking the worker.
        let mut slot = self.slot.lock().unwrap();
        slot.handle.take();
        let pending = slot.pending.take();
        drop(slot);
        drop(pending);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, TryRecvError};

    #[test]
    fn finalization_cancels_undelivered_call_while_worker_still_owns_handle() {
        let (tx, rx) = channel::<()>();
        let payload = Arc::new(());
        let worker = Callback(Arc::new(Mutex::new(Slot {
            handle: Some(ThreadsafeFunctionHandle::null()),
            pending: Some((payload.clone(), tx)),
        })));
        let context = Context {
            slot: worker.0.clone(),
            invoke: Box::new(|_, _| unreachable!()),
        };
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        drop(context);
        assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
        assert_eq!(Arc::strong_count(&payload), 1);
        let (tx, _) = channel();
        assert_eq!(worker.call((payload, tx)), Status::Closing);
    }
}

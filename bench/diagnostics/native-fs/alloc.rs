use std::alloc::{GlobalAlloc, Layout};

use mimalloc::MiMalloc;

struct Counting;

#[global_allocator]
static GLOBAL: Counting = Counting;

fn charge(size: usize) {
    if option_env!("GRASS_COUNT_ALLOCATIONS").is_some() {
        grass_compiler::probe::allocation(size);
    }
}

// Forward every operation to the default CLI allocator without changing its layout.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        charge(layout.size());
        MiMalloc.alloc(layout)
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        charge(layout.size());
        MiMalloc.alloc_zeroed(layout)
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        charge(size);
        MiMalloc.realloc(ptr, layout, size)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        MiMalloc.dealloc(ptr, layout)
    }
}

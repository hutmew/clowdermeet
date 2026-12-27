//! What is left of a password in memory that is free again.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use clowdermeet_protocol::Password;

/// No other text here has this length, so whatever is so long has been filled in.
const LENGTH: usize = 4099;

static FREED: AtomicUsize = AtomicUsize::new(0);
static READABLE: AtomicUsize = AtomicUsize::new(0);

struct Watching;

// SAFETY: it passes everything on.
unsafe impl GlobalAlloc for Watching {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller keeps the same promises.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        if layout.size() == LENGTH {
            // SAFETY: the block is alive until the next call, and see `LENGTH`.
            let left = unsafe { std::slice::from_raw_parts(block, LENGTH) };
            FREED.fetch_add(1, Ordering::Relaxed);
            if left.iter().any(|byte| *byte != 0) {
                READABLE.fetch_add(1, Ordering::Relaxed);
            }
        }
        // SAFETY: the caller keeps the same promises.
        unsafe { System.dealloc(block, layout) }
    }
}

#[global_allocator]
static WATCHING: Watching = Watching;

#[test]
fn nothing_is_left_of_a_password() {
    let password = Password("x".repeat(LENGTH));
    let copy = password.clone();
    drop(password);
    drop(copy);
    assert_eq!(FREED.load(Ordering::Relaxed), 2);
    assert_eq!(READABLE.load(Ordering::Relaxed), 0);
}

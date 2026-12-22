//! How many instructions this process has retired so far. macOS only; other
//! systems report 0.

#[cfg(target_os = "macos")]
pub fn instructions() -> u64 {
    extern "C" {
        fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut u64) -> i32;
    }
    // `struct rusage_info_v4` is a 16-byte UUID and then 64-bit fields.
    // `ri_instructions` is the 30th of those.
    let mut info = [0u64; 64];
    // SAFETY: the buffer is larger than the structure the kernel fills in.
    let status = unsafe { proc_pid_rusage(std::process::id() as i32, 4, info.as_mut_ptr()) };
    assert_eq!(status, 0, "proc_pid_rusage failed");
    info[2 + 29]
}

#[cfg(not(target_os = "macos"))]
pub fn instructions() -> u64 {
    0
}

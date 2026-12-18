use std::path::Path;

fn snapshot() -> libc::proc_taskinfo {
    let mut info = std::mem::MaybeUninit::<libc::proc_taskinfo>::uninit();
    let size = size_of::<libc::proc_taskinfo>() as i32;
    // SAFETY: libproc fills our task's struct. Only read a complete reply.
    let info = unsafe {
        let n = libc::proc_pidinfo(
            libc::getpid(),
            libc::PROC_PIDTASKINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        );
        assert_eq!(n, size);
        info.assume_init()
    };
    assert_eq!(info.pti_threadnum, 1);
    info
}

// A separate process-counter pass. No output or path copies within the interval.
pub(super) struct Operation<'a> {
    kind: &'static str,
    path: &'a Path,
    start: libc::proc_taskinfo,
    empty_ticks: u64,
}

pub(super) fn begin<'a>(kind: &'static str, path: &'a Path) -> Operation<'a> {
    let before = snapshot();
    let start = snapshot();
    assert_eq!(start.pti_syscalls_unix - before.pti_syscalls_unix, 1);
    let empty_ticks = start.pti_total_system - before.pti_total_system;
    Operation {
        kind,
        path,
        start,
        empty_ticks,
    }
}

impl Drop for Operation<'_> {
    fn drop(&mut self) {
        let end = snapshot();
        let calls = end.pti_syscalls_unix - self.start.pti_syscalls_unix - 1;
        let ticks = end.pti_total_system - self.start.pti_total_system;
        let mut scale = libc::mach_timebase_info { numer: 0, denom: 0 };
        // SAFETY: the output points at a valid timebase struct.
        assert_eq!(unsafe { libc::mach_timebase_info(&mut scale) }, 0);
        let ns = (ticks as f64 - self.empty_ticks as f64) * f64::from(scale.numer)
            / f64::from(scale.denom);
        eprintln!(
            "fs-system\t{}\t{calls}\t{ns:.0}\t{}",
            self.kind,
            self.path.display()
        );
    }
}

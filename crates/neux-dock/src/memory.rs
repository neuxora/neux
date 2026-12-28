//! Gives memory back to Windows while nobody uses Neux, and takes it back before it is needed.
//!
//! Most of what popups and pages leave behind is not read again until the next one opens. After
//! [`IDLE`] without use those pages leave the working set. Reading 100 MB of them again costs about
//! 30 ms on the thread that needs them, so the first sign of use (the pointer reaching the Dock or
//! the Notch) makes the worker thread fetch them first. Program code is left alone.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::thread::Thread;
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_secs(20);
/// What background work brought back in the meantime is released again.
const AGAIN: Duration = Duration::from_secs(300);
const PAGE: usize = 4096;
/// Pages released at a time, so that no other thread waits long for the working set.
const STEP: usize = 64;

/// When Neux was last used, in milliseconds after `start()`.
static USED_MS: AtomicU64 = AtomicU64::new(0);
static RELEASED: AtomicBool = AtomicBool::new(false);
static WORKER: OnceLock<Thread> = OnceLock::new();

fn start() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

fn idle() -> Duration {
    start().elapsed().saturating_sub(Duration::from_millis(USED_MS.load(Ordering::SeqCst)))
}

/// Neux is being used, or is about to be. Cheap enough for every frame.
pub fn in_use() {
    USED_MS.store(start().elapsed().as_millis() as u64, Ordering::SeqCst);
    if RELEASED.load(Ordering::SeqCst) {
        if let Some(worker) = WORKER.get() {
            worker.unpark();
        }
    }
}

/// Start the worker thread. Does nothing the second time.
pub fn spawn() {
    if WORKER.get().is_some() {
        return;
    }
    in_use();
    let worker = std::thread::Builder::new().name("neux-memory".into()).spawn(run);
    if let Ok(worker) = worker {
        let _ = WORKER.set(worker.thread().clone());
    }
}

fn run() {
    let used = || idle() < Duration::from_secs(1);
    let mut pages: Vec<usize> = Vec::new();
    let mut last: Option<Instant> = None;
    loop {
        if last.is_some() && used() {
            RELEASED.store(false, Ordering::SeqCst);
            os::fetch(&pages);
            pages = Vec::new();
            last = None;
        } else if idle() >= IDLE && last.is_none_or(|t| t.elapsed() >= AGAIN) {
            if os::pointer_or_focus_on_us() {
                in_use();
            } else {
                // Before the work: a use during it has to wake this thread.
                RELEASED.store(true, Ordering::SeqCst);
                os::release(&mut pages, used);
                last = Some(Instant::now());
            }
        }
        std::thread::park_timeout(if last.is_some() { AGAIN } else { Duration::from_secs(1) });
    }
}

#[cfg(windows)]
mod os {
    use super::{PAGE, STEP};
    use core::ffi::c_void;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::System::Memory::{
        VirtualQuery, VirtualUnlock, MEMORY_BASIC_INFORMATION, MEM_COMMIT, MEM_PRIVATE,
        PAGE_GUARD, PAGE_NOACCESS,
    };
    use windows::Win32::System::ProcessStatus::{
        K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, WindowFromPoint,
    };

    #[link(name = "kernel32")]
    extern "system" {
        fn ReadProcessMemory(
            process: *mut c_void,
            address: *const c_void,
            buffer: *mut c_void,
            size: usize,
            read: *mut usize,
        ) -> i32;
    }

    /// Whether the pointer or the keyboard is on a window of Neux, such as Settings.
    pub fn pointer_or_focus_on_us() -> bool {
        unsafe {
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            [WindowFromPoint(at), GetForegroundWindow()].into_iter().any(|hwnd| {
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                pid == GetCurrentProcessId()
            })
        }
    }

    /// Take the private pages out of the working set and add them to `pages`, until `stop`.
    pub fn release(pages: &mut Vec<usize>, stop: impl Fn() -> bool) {
        let mut at = 0usize;
        let mut info = MEMORY_BASIC_INFORMATION::default();
        let size = std::mem::size_of::<MEMORY_BASIC_INFORMATION>();
        while unsafe { VirtualQuery(Some(at as *const c_void), &mut info, size) } == size {
            let (base, end) = (info.BaseAddress as usize, info.BaseAddress as usize + info.RegionSize);
            let readable = info.Protect.0 & (PAGE_GUARD.0 | PAGE_NOACCESS.0) == 0;
            if info.State == MEM_COMMIT && info.Type == MEM_PRIVATE && readable {
                for from in (base..end).step_by(STEP * PAGE) {
                    if stop() {
                        return;
                    }
                    release_step(from, end.min(from + STEP * PAGE), pages);
                }
            }
            at = end;
        }
        pages.sort_unstable();
        pages.dedup();
    }

    fn release_step(from: usize, to: usize, pages: &mut Vec<usize>) {
        let mut state = [PSAPI_WORKING_SET_EX_INFORMATION::default(); STEP];
        let state = &mut state[..(to - from) / PAGE];
        for (i, s) in state.iter_mut().enumerate() {
            s.VirtualAddress = (from + i * PAGE) as *mut c_void;
        }
        let bytes = std::mem::size_of_val(state) as u32;
        unsafe {
            if !K32QueryWorkingSetEx(GetCurrentProcess(), state.as_mut_ptr().cast(), bytes).as_bool() {
                return;
            }
            // Bit 0: in the working set. Bit 22: locked there on purpose, which must stay so.
            let flags = |s: &PSAPI_WORKING_SET_EX_INFORMATION| s.VirtualAttributes.Flags;
            if state.iter().any(|s| flags(s) & (1 << 22) != 0) {
                return;
            }
            let before = pages.len();
            pages.extend(state.iter().filter(|s| flags(s) & 1 != 0).map(|s| s.VirtualAddress as usize));
            if pages.len() > before {
                // On pages that are not locked this takes them out of the working set.
                let _ = VirtualUnlock(from as *const c_void, to - from);
            }
        }
    }

    /// Bring `pages` back. Windows does the reading, so a page freed since then is no error.
    pub fn fetch(pages: &[usize]) {
        let (mut byte, mut read) = (0u8, 0usize);
        for &page in pages {
            unsafe {
                ReadProcessMemory(
                    GetCurrentProcess().0,
                    page as *const c_void,
                    (&mut byte as *mut u8).cast(),
                    1,
                    &mut read,
                );
            }
        }
    }
}

#[cfg(not(windows))]
mod os {
    pub fn pointer_or_focus_on_us() -> bool {
        false
    }
    pub fn release(_pages: &mut Vec<usize>, _stop: impl Fn() -> bool) {}
    pub fn fetch(_pages: &[usize]) {}
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Both tests release the memory of the whole process.
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn read_all(data: &[u8]) -> Duration {
        let t = Instant::now();
        let sum: u64 = data.iter().step_by(PAGE).map(|b| *b as u64).sum();
        std::hint::black_box(sum);
        t.elapsed()
    }

    /// Prints the timings with `--nocapture`.
    #[test]
    fn released_pages_come_back_intact_and_fast() {
        let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let data: Vec<u8> = (0..64usize << 20).map(|i| (i / PAGE) as u8 | 1).collect();
        let range = data.as_ptr() as usize..data.as_ptr() as usize + data.len();
        let ours = |pages: &[usize]| pages.iter().filter(|p| range.contains(p)).count();

        let mut pages = Vec::new();
        let t = Instant::now();
        os::release(&mut pages, || false);
        let release = t.elapsed();
        let all = data.len() / PAGE;
        assert!(ours(&pages) >= all - 1, "{} of {all} pages released", ours(&pages));

        let cold = read_all(&data);
        let mut again = Vec::new();
        os::release(&mut again, || false);
        assert!(ours(&again) >= all - 1, "the pages were not back after reading them");
        let t = Instant::now();
        os::fetch(&again);
        let fetch = t.elapsed();
        let warm = read_all(&data);
        println!("release {release:?}, read without fetch {cold:?}, fetch {fetch:?}, read after it {warm:?}");
        assert!(warm < cold / 3, "fetching did not help: {warm:?} after it, {cold:?} without");
        assert!(data.iter().enumerate().all(|(i, b)| *b == (i / PAGE) as u8 | 1));
    }

    /// A frame of the Notch while the memory of the rest is released: prints the slowest one.
    #[test]
    fn release_does_not_hold_up_a_drawing_thread() {
        let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let _cold: Vec<u8> = (0..96usize << 20).map(|i| i as u8 | 1).collect();
        let done = AtomicBool::new(false);
        let slowest = std::thread::scope(|s| {
            let frames = s.spawn(|| {
                let hot: Vec<u8> = (0..13usize << 20).map(|i| i as u8 | 1).collect();
                let mut slowest = Duration::ZERO;
                while !done.load(Ordering::SeqCst) {
                    slowest = slowest.max(read_all(&hot));
                    std::thread::sleep(Duration::from_millis(1));
                }
                slowest
            });
            std::thread::sleep(Duration::from_millis(200));
            os::release(&mut Vec::new(), || false);
            std::thread::sleep(Duration::from_millis(50));
            done.store(true, Ordering::SeqCst);
            frames.join().unwrap()
        });
        println!("slowest frame during a release: {slowest:?}");
        assert!(slowest < Duration::from_millis(16), "a frame took {slowest:?}");
    }
}

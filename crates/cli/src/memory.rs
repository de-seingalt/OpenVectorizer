//! Heap measurement for `perf --memory` (docs/research/09-memory.md): the CLI's global allocator
//! counts the live heap bytes and their peak; with the feature `heap-sites`, it also keeps a
//! sampling heap profile by allocation site. The engine stays pure: only the CLI binary measures,
//! by wrapping the system allocator.

#![allow(unsafe_code)] // `GlobalAlloc` is an unsafe trait; every call is forwarded to `System`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Live heap bytes.
static CURRENT: AtomicUsize = AtomicUsize::new(0);
/// Highest [`CURRENT`] since the last [`lap`].
static PEAK: AtomicUsize = AtomicUsize::new(0);

/// The system allocator, counted.
#[derive(Debug)]
pub struct Counting;

fn grow(n: usize) {
    let now = CURRENT.fetch_add(n, Relaxed) + n;
    PEAK.fetch_max(now, Relaxed);
}

fn shrink(n: usize) {
    CURRENT.fetch_sub(n, Relaxed);
}

// SAFETY: every method forwards to `System` with the caller's arguments; the counters and the
// profile never touch the memory handed out.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: forwarded as is.
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            grow(layout.size());
            sites::allocated(p, layout.size());
        }
        p
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: forwarded as is.
        let p = unsafe { System.alloc_zeroed(layout) };
        if !p.is_null() {
            grow(layout.size());
            sites::allocated(p, layout.size());
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        sites::freed(p);
        // SAFETY: forwarded as is.
        unsafe { System.dealloc(p, layout) };
        shrink(layout.size());
    }

    unsafe fn realloc(&self, p: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: forwarded as is.
        let q = unsafe { System.realloc(p, layout, new_size) };
        if !q.is_null() {
            if new_size >= layout.size() {
                grow(new_size - layout.size());
            } else {
                shrink(layout.size() - new_size);
            }
            sites::freed(p);
            sites::allocated(q, new_size);
        }
        q
    }
}

/// Live heap bytes now.
pub fn current() -> usize {
    CURRENT.load(Relaxed)
}

/// Live bytes now and their highest value since the last lap; starts the next lap.
pub fn lap() -> (usize, usize) {
    let now = CURRENT.load(Relaxed);
    let peak = PEAK.swap(now, Relaxed).max(now);
    (now, peak)
}

#[cfg(not(feature = "heap-sites"))]
mod sites {
    pub fn allocated(_: *mut u8, _: usize) {}
    pub fn freed(_: *mut u8) {}
}

#[cfg(feature = "heap-sites")]
pub use sites::{enable, peak_profile, profile, window_profile};

/// The sampling heap profile: one allocation is sampled each time [`PERIOD`] bytes have been
/// allocated (a sampled allocation stands for the bytes since the previous sample), with the
/// return addresses of its stack; the live sampled allocations, weighted, estimate the live bytes
/// of each allocation site. The profile's own memory (about 400 bytes per live sample) is counted
/// in the totals.
#[cfg(feature = "heap-sites")]
mod sites {
    use std::cell::Cell;
    use std::collections::{BTreeMap, HashMap};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

    /// \[technique] Bytes allocated between two samples.
    const PERIOD: isize = 1 << 20;
    /// \[technique] Return addresses kept per sample.
    const DEPTH: usize = 48;
    /// \[technique] The profile at the peak is taken again each time the live bytes pass the last
    /// one by this much.
    const PEAK_STEP: usize = 4 << 20;

    type Stack = ([usize; DEPTH], u8);
    /// Per return address, its frames (inlined ones first): function, file and line, and whether
    /// the frame is the engine's.
    type Names = HashMap<usize, Vec<(String, String, bool)>>;

    static ENABLED: AtomicBool = AtomicBool::new(false);
    static LIVE: Mutex<BTreeMap<usize, (usize, Stack)>> = Mutex::new(BTreeMap::new());
    /// The live samples when the live bytes were highest, and those bytes.
    static AT_PEAK: Mutex<Vec<(usize, Stack)>> = Mutex::new(Vec::new());
    static PEAK_LEVEL: AtomicUsize = AtomicUsize::new(0);
    /// The same since the last [`window_profile`].
    static AT_WINDOW: Mutex<Vec<(usize, Stack)>> = Mutex::new(Vec::new());
    static WINDOW_LEVEL: AtomicUsize = AtomicUsize::new(0);
    /// Resolved return addresses: the function, its file and line, and whether it is the engine's.
    static NAMES: Mutex<Option<Names>> = Mutex::new(None);

    thread_local! {
        /// Inside the profiler: its own allocations are counted, not sampled.
        static BUSY: Cell<bool> = const { Cell::new(false) };
        static COUNTDOWN: Cell<isize> = const { Cell::new(PERIOD) };
    }

    /// Run `f` unless the profiler is off or already running on this thread.
    fn guarded(f: impl FnOnce()) {
        if !ENABLED.load(Relaxed) {
            return;
        }
        let entered = BUSY.try_with(|b| !b.replace(true)).unwrap_or(false);
        if entered {
            f();
            let _ = BUSY.try_with(|b| b.set(false));
        }
    }

    pub fn allocated(p: *mut u8, size: usize) {
        guarded(|| {
            let Ok(left) = COUNTDOWN.try_with(|c| {
                let left = c.get() - size as isize;
                c.set(left);
                left
            }) else {
                return;
            };
            if left > 0 {
                return;
            }
            // The bytes this sample stands for: one period per boundary crossed.
            let periods = (-left) / PERIOD + 1;
            let _ = COUNTDOWN.try_with(|c| c.set(left + periods * PERIOD));
            let mut stack = ([0usize; DEPTH], 0u8);
            // SAFETY: only this thread's stack is walked, and nothing else traces meanwhile (the
            // CLI measures on one thread).
            unsafe {
                backtrace::trace_unsynchronized(|frame| {
                    stack.0[stack.1 as usize] = frame.ip() as usize;
                    stack.1 += 1;
                    (stack.1 as usize) < DEPTH
                });
            }
            let mut live = LIVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            live.insert(p as usize, (periods as usize * PERIOD as usize, stack));
            let now = super::current();
            let global = now > PEAK_LEVEL.load(Relaxed) + PEAK_STEP;
            let window = now > WINDOW_LEVEL.load(Relaxed) + PEAK_STEP;
            if global || window {
                let snapshot: Vec<(usize, Stack)> = live.values().copied().collect();
                drop(live);
                if global {
                    PEAK_LEVEL.store(now, Relaxed);
                    AT_PEAK.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone_from(&snapshot);
                }
                if window {
                    WINDOW_LEVEL.store(now, Relaxed);
                    *AT_WINDOW.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = snapshot;
                }
            }
        });
    }

    pub fn freed(p: *mut u8) {
        guarded(|| {
            LIVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&(p as usize));
        });
    }

    /// Start (or restart) the profile: forget every sample.
    pub fn enable() {
        quiet(|| {
            LIVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
            AT_PEAK.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
            PEAK_LEVEL.store(super::current(), Relaxed);
            WINDOW_LEVEL.store(super::current(), Relaxed);
            AT_WINDOW.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
            ENABLED.store(true, Relaxed);
        });
    }

    /// Estimated live bytes by allocation site, largest first.
    pub type Profile = Vec<(String, usize)>;

    /// `f` with the profiler's own allocations left out of the samples.
    fn quiet<T>(f: impl FnOnce() -> T) -> T {
        let was = BUSY.with(|b| b.replace(true));
        let out = f();
        BUSY.with(|b| b.set(was));
        out
    }

    /// The live bytes by site now.
    pub fn profile() -> Profile {
        quiet(|| {
            let samples: Vec<(usize, Stack)> =
                LIVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values().copied().collect();
            by_site(&samples)
        })
    }

    /// The live bytes by site when the live bytes were highest since [`enable`] (within
    /// [`PEAK_STEP`]).
    pub fn peak_profile() -> Profile {
        quiet(|| by_site(&AT_PEAK.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()))
    }

    /// The `top` largest sites when the live bytes were highest since the last call (within
    /// [`PEAK_STEP`]); the next window starts with the live samples now.
    pub fn window_profile(top: usize) -> Profile {
        quiet(|| {
            let live: Vec<(usize, Stack)> =
                LIVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values().copied().collect();
            WINDOW_LEVEL.store(super::current(), Relaxed);
            let samples = std::mem::replace(
                &mut *AT_WINDOW.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
                live,
            );
            let mut p = by_site(&samples);
            p.truncate(top);
            p
        })
    }

    /// The first two frames of the engine in a stack: the allocating function, and its caller.
    fn site(stack: &Stack, names: &mut Names) -> String {
        let mut found: Vec<String> = Vec::new();
        for &ip in &stack.0[..stack.1 as usize] {
            let frames = names.entry(ip).or_insert_with(|| {
                let mut f = Vec::new();
                backtrace::resolve(ip as *mut std::ffi::c_void, |s| {
                    let name = s.name().map(|n| format!("{n:#}")).unwrap_or_default();
                    // Line tables name functions without their path: the engine's frames are
                    // known by their file.
                    let engine = s.filename().is_some_and(|f| {
                        let f = f.to_string_lossy();
                        f.contains("crates/core/src") || f.contains("crates\\core\\src")
                    });
                    let at = match (s.filename(), s.lineno()) {
                        (Some(file), Some(line)) => format!(
                            "{}:{line}",
                            file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                        ),
                        _ => String::new(),
                    };
                    f.push((name, at, engine));
                });
                f
            });
            for (name, at, engine) in frames.iter() {
                if *engine {
                    found.push(format!("{name} ({at})"));
                    if found.len() == 2 {
                        return found.join(" < ");
                    }
                }
            }
        }
        if found.is_empty() { "(outside the engine)".to_owned() } else { found.join(" < ") }
    }

    fn by_site(samples: &[(usize, Stack)]) -> Profile {
        let mut cache = NAMES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let names = cache.get_or_insert_with(HashMap::new);
        let mut sum: HashMap<String, usize> = HashMap::new();
        for (bytes, stack) in samples {
            *sum.entry(site(stack, names)).or_default() += bytes;
        }
        let mut out: Profile = sum.into_iter().collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        out
    }
}

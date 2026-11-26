//! Windows HANDLE table: maps handle values to Linux files, std streams, and
//! synchronization / thread / process objects.
#![allow(dead_code)]

use std::collections::HashMap;
use std::fs::File;
use std::sync::{Arc, Condvar, Mutex, OnceLock};

pub const INVALID_HANDLE_VALUE: usize = usize::MAX;
pub const CURRENT_PROCESS: usize = usize::MAX; // (HANDLE)-1
pub const CURRENT_THREAD: usize = usize::MAX - 1; // (HANDLE)-2

/// Shared state for objects that can be waited on.
pub struct Signal {
    pub state: Mutex<SignalState>,
    pub cond: Condvar,
}

pub struct SignalState {
    /// Event: signaled flag. Semaphore: count. Mutex: unused. Thread/process: finished.
    pub signaled: bool,
    pub count: i64,
    pub max: i64,
    pub manual_reset: bool,
    /// Mutex owner thread id and recursion count.
    pub owner: u32,
    pub recursion: u32,
    pub exit_code: u32,
}

impl Signal {
    pub fn new(signaled: bool, manual_reset: bool) -> Arc<Self> {
        Arc::new(Signal {
            state: Mutex::new(SignalState {
                signaled,
                count: 0,
                max: 0,
                manual_reset,
                owner: 0,
                recursion: 0,
                exit_code: 259, // STILL_ACTIVE
            }),
            cond: Condvar::new(),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WaitKind {
    Event,
    Mutex,
    Semaphore,
    Thread,
    Process,
}

pub struct FindState {
    /// (name shown to the program, Linux path)
    pub entries: Vec<(String, std::path::PathBuf)>,
    pub pos: usize,
}

pub enum Obj {
    /// One of the host's standard streams (Linux fd 0, 1 or 2).
    Std(i32),
    /// An open file. `&File` implements Read/Write/Seek, so I/O happens on a clone of
    /// the Arc after the table lock is released (a blocking read never stalls other handles).
    File(Arc<File>),
    /// The Linux null device or another fd-less sink.
    Null,
    Waitable(WaitKind, Arc<Signal>),
    Process(Arc<Signal>, Arc<Mutex<Option<std::process::Child>>>, u32),
    Find(FindState),
    /// File mapping objects (CreateFileMapping) keep the backing file + size + protection.
    Mapping(Option<Arc<File>>, u64, u32),
    /// Registry keys opened through advapi32 (path below the hive).
    RegKey(String),
}

struct Table {
    next: usize,
    objs: HashMap<usize, Obj>,
    std: [usize; 3],
}

fn table() -> &'static Mutex<Table> {
    static T: OnceLock<Mutex<Table>> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = Table {
            next: 0x100,
            objs: HashMap::new(),
            std: [0; 3],
        };
        for fd in 0..3 {
            let h = t.next;
            t.next += 4;
            t.objs.insert(h, Obj::Std(fd));
            t.std[fd as usize] = h;
        }
        Mutex::new(t)
    })
}

pub fn insert(obj: Obj) -> usize {
    let mut t = table().lock().unwrap();
    let h = t.next;
    t.next += 4;
    t.objs.insert(h, obj);
    h
}

pub fn remove(h: usize) -> Option<Obj> {
    let mut t = table().lock().unwrap();
    if t.std.contains(&h) {
        // Closing a std handle keeps the host fd open; Windows programs do this at exit.
        return Some(Obj::Null);
    }
    t.objs.remove(&h)
}

pub fn exists(h: usize) -> bool {
    table().lock().unwrap().objs.contains_key(&h)
}

pub fn with<R>(h: usize, f: impl FnOnce(&mut Obj) -> R) -> Option<R> {
    let mut t = table().lock().unwrap();
    t.objs.get_mut(&h).map(f)
}

/// STD_INPUT/OUTPUT/ERROR handle (index 0, 1, 2).
pub fn std_handle(idx: usize) -> usize {
    table().lock().unwrap().std[idx]
}

pub fn set_std_handle(idx: usize, h: usize) {
    table().lock().unwrap().std[idx] = h;
}

pub fn waitable(h: usize) -> Option<(WaitKind, Arc<Signal>)> {
    with(h, |o| match o {
        Obj::Waitable(k, s) => Some((*k, s.clone())),
        Obj::Process(s, _, _) => Some((WaitKind::Process, s.clone())),
        _ => None,
    })
    .flatten()
}

/// Duplicates file-like handles (DuplicateHandle); waitables share their state.
pub fn duplicate(h: usize) -> Option<usize> {
    let dup = with(h, |o| match o {
        Obj::Std(fd) => Some(Obj::Std(*fd)),
        Obj::File(f) => Some(Obj::File(f.clone())),
        Obj::Null => Some(Obj::Null),
        Obj::Waitable(k, s) => Some(Obj::Waitable(*k, s.clone())),
        Obj::Process(s, c, pid) => Some(Obj::Process(s.clone(), c.clone(), *pid)),
        _ => None,
    })
    .flatten()?;
    Some(insert(dup))
}

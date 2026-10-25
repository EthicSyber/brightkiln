//! A stand-in for `/dev/input` and the calls the backend makes on it, that insists on being used correctly.
//!
//! Nodes are plugged in, unplugged and have their permissions changed by the tests, which raises inotify events as udev
//! would. Each open file has its own queue of events, as the kernel keeps one per reader. Every ioctl request is decoded
//! (the generic `_IOC` layout) and its direction, type and size are checked against the kernel's own sizes, written
//! here as numbers; a read when nothing is waiting (which would block) fails the test.

use super::{
    AbsInfo, Caps, FfEffect, InputEvent, InputId, PollFd, EV_ABS, EV_FF, EV_KEY, EV_SYN, POLLERR, POLLHUP, POLLIN,
    POLLNVAL, SYN_DROPPED,
};
use super::{IN_ATTRIB, IN_CREATE, IN_DELETE};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{c_ulong, c_void};
use std::sync::{Mutex, MutexGuard};

const ENOENT: i32 = 2;
const EBADF: i32 = 9;
const EACCES: i32 = 13;
const ENODEV: i32 = 19;
const EINVAL: i32 = 22;

/// The directory the backend is pointed at in the tests.
pub const DIR: &str = "/dev/input";

/// A device node the fake system can have.
#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub caps: Caps,
    pub held: HashSet<u16>,
    pub readable: bool,
    pub writable: bool,
    pub present: bool,
}

impl Node {
    pub fn new(name: &str, caps: Caps) -> Self {
        Self { name: name.into(), caps, held: HashSet::new(), readable: true, writable: true, present: true }
    }
}

struct File {
    node: usize,
    write: bool,
    queue: VecDeque<InputEvent>,
}

/// A rumble the backend uploaded: (strong, weak, length in ms).
pub type Effect = (u16, u16, u16);

pub struct Fake {
    pub nodes: Vec<Node>,
    files: HashMap<i32, File>,
    next_fd: i32,
    inotify: Option<i32>,
    watched: bool,
    notes: VecDeque<(u32, String)>,
    pub inotify_fails: bool,
    /// By (node, effect id).
    pub effects: HashMap<(String, i16), Effect>,
    /// (node, effect id, started).
    pub plays: Vec<(String, i16, bool)>,
    /// (node, for writing) of every successful open.
    pub opens: Vec<(String, bool)>,
    pub scans: usize,
}

static FAKE: Mutex<Option<Fake>> = Mutex::new(None);
/// Tests that use the fake take this first, so they do not trample each other.
pub static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, Option<Fake>> {
    FAKE.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn reset(nodes: Vec<Node>) {
    *lock() = Some(Fake {
        nodes,
        files: HashMap::new(),
        next_fd: 3,
        inotify: None,
        watched: false,
        notes: VecDeque::new(),
        inotify_fails: false,
        effects: HashMap::new(),
        plays: Vec::new(),
        opens: Vec::new(),
        scans: 0,
    });
}

pub fn with<R>(f: impl FnOnce(&mut Fake) -> R) -> R {
    f(lock().as_mut().expect("the fake must be reset first"))
}

impl Fake {
    fn index(&self, name: &str) -> usize {
        self.nodes.iter().rposition(|n| n.name == name).expect("no such node in the test")
    }

    fn note(&mut self, mask: u32, name: &str) {
        if self.watched {
            self.notes.push_back((mask, name.to_string()));
        }
    }

    /// Plug a node in (it may be new, or one unplugged before).
    pub fn plug(&mut self, node: Node) {
        // A new node, even with an old one's name: files open on the old one stay dead.
        let name = node.name.clone();
        self.nodes.push(node);
        self.note(IN_CREATE, &name);
    }

    pub fn unplug(&mut self, name: &str) {
        let i = self.index(name);
        self.nodes[i].present = false;
        self.note(IN_DELETE, name);
    }

    pub fn chmod(&mut self, name: &str, readable: bool, writable: bool) {
        let i = self.index(name);
        (self.nodes[i].readable, self.nodes[i].writable) = (readable, writable);
        self.note(IN_ATTRIB, name);
    }

    /// The device does things: each (type, code, value) changes its state and is queued for every reader.
    pub fn send(&mut self, name: &str, events: &[(u16, u16, i32)]) {
        let i = self.index(name);
        for &(kind, code, value) in events {
            self.change(i, kind, code, value);
            let e = InputEvent { time: [0; 2], kind, code, value };
            for f in self.files.values_mut().filter(|f| f.node == i) {
                f.queue.push_back(e);
            }
        }
    }

    /// The device's state changes but every reader's buffer overflows: the kernel empties it and leaves `SYN_DROPPED`.
    pub fn overflow(&mut self, name: &str, changes: &[(u16, u16, i32)]) {
        let i = self.index(name);
        for &(kind, code, value) in changes {
            self.change(i, kind, code, value);
        }
        let dropped = InputEvent { time: [0; 2], kind: EV_SYN, code: SYN_DROPPED, value: 0 };
        for f in self.files.values_mut().filter(|f| f.node == i) {
            f.queue.clear();
            f.queue.push_back(dropped);
        }
    }

    fn change(&mut self, i: usize, kind: u16, code: u16, value: i32) {
        let n = &mut self.nodes[i];
        match kind {
            EV_KEY if value != 0 => {
                n.held.insert(code);
            }
            EV_KEY => {
                n.held.remove(&code);
            }
            EV_ABS => {
                if let Some(a) = n.caps.abs.iter_mut().find(|a| a.0 == code) {
                    a.1.value = value;
                }
            }
            _ => {}
        }
    }

    /// Files still open (devices and inotify).
    pub fn open_files(&self) -> usize {
        self.files.len() + self.inotify.is_some() as usize
    }

    /// Nodes open now, by name.
    pub fn open_nodes(&self) -> Vec<String> {
        let mut v: Vec<String> = self.files.values().map(|f| self.nodes[f.node].name.clone()).collect();
        v.sort();
        v
    }
}

pub fn open(path: &str, write: bool) -> Result<i32, i32> {
    with(|f| {
        let name = path.strip_prefix(&format!("{DIR}/")).ok_or(ENOENT)?;
        let i = f.nodes.iter().rposition(|n| n.name == name && n.present).ok_or(ENOENT)?;
        let n = &f.nodes[i];
        if !n.readable || (write && !n.writable) {
            return Err(EACCES);
        }
        let fd = f.next_fd;
        f.next_fd += 1;
        f.files.insert(fd, File { node: i, write, queue: VecDeque::new() });
        f.opens.push((name.to_string(), write));
        Ok(fd)
    })
}

pub fn close(fd: i32) {
    with(|f| {
        if f.inotify == Some(fd) {
            f.inotify = None;
            f.watched = false;
            return;
        }
        let file = f.files.remove(&fd).expect("closing a file that is not open");
        // The kernel frees the effects uploaded through a file when it is closed.
        let name = f.nodes[file.node].name.clone();
        f.effects.retain(|(n, _), _| *n != name);
    })
}

pub fn read(fd: i32, buf: &mut [u8]) -> Result<usize, i32> {
    with(|f| {
        if f.inotify == Some(fd) {
            let mut n = 0;
            while let Some((mask, name)) = f.notes.front().cloned() {
                let len = (name.len() + 1).div_ceil(16) * 16;
                if n + 16 + len > buf.len() {
                    break;
                }
                f.notes.pop_front();
                buf[n..n + 4].copy_from_slice(&1i32.to_ne_bytes());
                buf[n + 4..n + 8].copy_from_slice(&mask.to_ne_bytes());
                buf[n + 8..n + 12].copy_from_slice(&0u32.to_ne_bytes());
                buf[n + 12..n + 16].copy_from_slice(&(len as u32).to_ne_bytes());
                buf[n + 16..n + 16 + len].fill(0);
                buf[n + 16..n + 16 + name.len()].copy_from_slice(name.as_bytes());
                n += 16 + len;
            }
            assert!(n > 0, "reading inotify with nothing waiting would block");
            return Ok(n);
        }
        let file = f.files.get_mut(&fd).ok_or(EBADF)?;
        if !f.nodes[file.node].present {
            return Err(ENODEV);
        }
        let size = std::mem::size_of::<InputEvent>();
        assert!(buf.len() >= size, "the kernel refuses a buffer smaller than one event");
        assert!(!file.queue.is_empty(), "reading a device with nothing waiting would block");
        let mut n = 0;
        while n + size <= buf.len() {
            let Some(e) = file.queue.pop_front() else { break };
            // SAFETY: plain old data.
            let bytes = unsafe { std::slice::from_raw_parts(&e as *const InputEvent as *const u8, size) };
            buf[n..n + size].copy_from_slice(bytes);
            n += size;
        }
        Ok(n)
    })
}

pub fn write(fd: i32, buf: &[u8]) -> Result<usize, i32> {
    with(|f| {
        let file = f.files.get(&fd).ok_or(EBADF)?;
        if !file.write {
            return Err(EBADF);
        }
        let node = &f.nodes[file.node];
        if !node.present {
            return Err(ENODEV);
        }
        assert_eq!(buf.len(), std::mem::size_of::<InputEvent>(), "write one event at a time");
        // SAFETY: the length was checked; read_unaligned copes with any alignment.
        let e: InputEvent = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const InputEvent) };
        assert_eq!(e.kind, EV_FF, "only force-feedback events are written");
        let name = node.name.clone();
        let id = e.code as i16;
        if !f.effects.contains_key(&(name.clone(), id)) {
            return Err(EINVAL);
        }
        f.plays.push((name, id, e.value != 0));
        Ok(buf.len())
    })
}

/// `struct ff_effect`'s size in the kernel's header for this pointer width.
const FF_EFFECT_SIZE: usize = if cfg!(target_pointer_width = "64") { 48 } else { 44 };

/// # Safety
/// `arg` must point to as many bytes as the request encodes.
pub unsafe fn ioctl(fd: i32, request: c_ulong, arg: *mut c_void) -> Result<i32, i32> {
    #[allow(clippy::useless_conversion)] // c_ulong is u32 on Windows
    let r = u64::from(request);
    let (dir, size, ty, nr) = (r >> 30, ((r >> 16) & 0x3fff) as usize, (r >> 8) & 0xff, r & 0xff);
    assert_eq!(ty, b'E' as u64, "not an evdev request: {r:#x}");
    with(|f| {
        let file = f.files.get(&fd).ok_or(EBADF)?;
        let i = file.node;
        let n = &f.nodes[i];
        if !n.present {
            return Err(ENODEV);
        }
        let out = |bytes: &[u8]| {
            let len = bytes.len().min(size);
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), arg as *mut u8, len);
            len as i32
        };
        let bits = |set: &mut dyn Iterator<Item = usize>| {
            let mut v = vec![0u8; size];
            for b in set {
                if b / 8 < size {
                    v[b / 8] |= 1 << (b % 8);
                }
            }
            v
        };
        match (dir, nr) {
            (2, 0x02) => {
                assert_eq!(size, 8, "struct input_id is 8 bytes");
                let id = n.caps.id;
                Ok(out(std::slice::from_raw_parts(&id as *const InputId as *const u8, 8)))
            }
            (2, 0x06) => {
                let mut s = n.caps.name.as_bytes().to_vec();
                s.push(0);
                Ok(out(&s))
            }
            (2, 0x18) => Ok(out(&bits(&mut n.held.iter().map(|&k| k as usize)))),
            (2, 0x20) => {
                let mut types = vec![EV_SYN as usize];
                types.extend((!n.caps.keys.is_empty()).then_some(EV_KEY as usize));
                types.extend((!n.caps.abs.is_empty()).then_some(EV_ABS as usize));
                types.extend(n.caps.rumble.then_some(EV_FF as usize));
                Ok(out(&bits(&mut types.into_iter())))
            }
            (2, 0x21) => Ok(out(&bits(&mut n.caps.keys.iter().map(|&k| k as usize)))),
            (2, 0x23) => Ok(out(&bits(&mut n.caps.abs.iter().map(|a| a.0 as usize)))),
            (2, 0x35) => Ok(out(&bits(&mut n.caps.rumble.then_some(0x50usize).into_iter()))),
            (2, 0x20..=0x3f) => Ok(out(&[])),
            (2, 0x40..=0x7f) => {
                assert_eq!(size, 24, "struct input_absinfo is 24 bytes");
                let a = n.caps.abs.iter().find(|a| a.0 as u64 == nr - 0x40).ok_or(EINVAL)?.1;
                Ok(out(std::slice::from_raw_parts(&a as *const AbsInfo as *const u8, 24)))
            }
            (1, 0x80) => {
                assert_eq!(size, FF_EFFECT_SIZE, "struct ff_effect's size");
                if !n.caps.rumble {
                    return Err(EINVAL);
                }
                let e = &mut *(arg as *mut FfEffect);
                assert_eq!(e.kind, 0x50, "only rumble effects");
                let name = n.name.clone();
                if e.id < 0 {
                    e.id = (0..).find(|k| !f.effects.contains_key(&(name.clone(), *k))).unwrap_or(0);
                } else if !f.effects.contains_key(&(name.clone(), e.id)) {
                    return Err(EINVAL);
                }
                f.effects.insert((name, e.id), (e.u.rumble[0], e.u.rumble[1], e.replay[0]));
                Ok(0)
            }
            _ => panic!("unexpected evdev request {r:#x}"),
        }
    })
}

pub fn poll(fds: &mut [PollFd]) -> Result<usize, i32> {
    with(|f| {
        let mut ready = 0;
        for p in fds.iter_mut() {
            p.revents = if f.inotify == Some(p.fd) {
                if f.notes.is_empty() {
                    0
                } else {
                    POLLIN
                }
            } else if let Some(file) = f.files.get(&p.fd) {
                let mut r = if file.queue.is_empty() { 0 } else { POLLIN };
                if !f.nodes[file.node].present {
                    r |= POLLHUP | POLLERR;
                }
                r
            } else {
                POLLNVAL
            };
            ready += (p.revents != 0) as usize;
        }
        Ok(ready)
    })
}

pub fn inotify_init() -> Result<i32, i32> {
    with(|f| {
        if f.inotify_fails {
            return Err(EINVAL);
        }
        let fd = f.next_fd;
        f.next_fd += 1;
        f.inotify = Some(fd);
        Ok(fd)
    })
}

pub fn inotify_watch(fd: i32, path: &str, mask: u32) -> Result<i32, i32> {
    with(|f| {
        assert_eq!(Some(fd), f.inotify);
        assert_eq!(path, DIR);
        assert_eq!(mask & (IN_CREATE | IN_DELETE | IN_ATTRIB), IN_CREATE | IN_DELETE | IN_ATTRIB);
        f.watched = true;
        Ok(1)
    })
}

pub fn list(dir: &str) -> Vec<String> {
    with(|f| {
        assert_eq!(dir, DIR);
        f.scans += 1;
        let mut v: Vec<String> = f.nodes.iter().filter(|n| n.present).map(|n| n.name.clone()).collect();
        v.dedup();
        // what else lives there, which is not looked at
        v.extend(["by-id", "by-path", "js0", "mice", "mouse0", "eventx"].map(String::from));
        v
    })
}

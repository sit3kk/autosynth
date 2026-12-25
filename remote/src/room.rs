//! Where the memory of a call comes from. The engine keeps some tables for
//! good, and between two long buffers they would cut the memory in pieces: a
//! render that fitted once would not fit again. So blocks of a megabyte and
//! more have a room of their own, which is empty again after every call.

/// The least block that goes into the room.
pub const LONG: usize = 1 << 20;
/// The size of the room. With what is beside it, it stays under the most memory
/// of `build.sh`.
pub const ROOM: usize = 60 << 20;
const MOST: usize = ROOM / LONG;

/// The blocks in the room, by where they start.
pub struct Room {
    blocks: [(usize, usize); MOST],
    n: usize,
}

impl Room {
    /// An empty one.
    pub const fn new() -> Self {
        Room {
            blocks: [(0, 0); MOST],
            n: 0,
        }
    }

    /// Where a block of `size` bytes, at least [`LONG`], starts: the first gap
    /// it fits into.
    pub fn take(&mut self, size: usize) -> Option<usize> {
        // Whole pages, so that every start is aligned.
        let size = size.checked_next_multiple_of(1 << 16)?;
        let mut start = 0;
        let mut k = 0;
        while k < self.n && self.blocks[k].0 - start < size {
            start = self.blocks[k].0 + self.blocks[k].1;
            k += 1;
        }
        if ROOM - start < size {
            return None;
        }
        self.blocks.copy_within(k..self.n, k + 1);
        self.blocks[k] = (start, size);
        self.n += 1;
        Some(start)
    }

    /// Lets go of the block that starts there.
    pub fn give(&mut self, start: usize) {
        let blocks = &self.blocks[..self.n];
        if let Ok(k) = blocks.binary_search_by_key(&start, |b| b.0) {
            self.blocks.copy_within(k + 1..self.n, k);
            self.n -= 1;
        }
    }
}

impl Default for Room {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_arch = "wasm32")]
mod global {
    use super::{Room, LONG, ROOM};
    use core::arch::wasm32::memory_grow;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::UnsafeCell;

    const PAGE: usize = 1 << 16;

    struct State {
        room: Room,
        /// Where the room is; 0 before [`open`].
        base: usize,
        short: bool,
    }

    struct Split(UnsafeCell<State>);

    // SAFETY: this WebAssembly has one thread, and no function below calls
    // itself while it holds the state.
    unsafe impl Sync for Split {}

    #[global_allocator]
    static ALL: Split = Split(UnsafeCell::new(State {
        room: Room::new(),
        base: 0,
        short: false,
    }));

    // SAFETY: a block is either of `System`, which keeps the contract, or a
    // range of the room that no other block has until it is given back. The room
    // comes from `memory_grow`, so nothing else uses it. Its blocks start at a
    // page, which is enough for any alignment that is asked for up to it.
    unsafe impl GlobalAlloc for Split {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            let s = &mut *self.0.get();
            if s.base != 0 && l.size() >= LONG && l.align() <= PAGE {
                if let Some(at) = s.room.take(l.size()) {
                    return (s.base + at) as *mut u8;
                }
            }
            let p = System.alloc(l);
            s.short |= p.is_null();
            p
        }

        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            let s = &mut *self.0.get();
            let at = (p as usize).wrapping_sub(s.base);
            if s.base != 0 && at < ROOM {
                s.room.give(at);
            } else {
                System.dealloc(p, l);
            }
        }
    }

    /// Makes the room, before anything else can take its place.
    pub fn open() {
        // SAFETY: as above; nothing is being allocated now.
        let s = unsafe { &mut *ALL.0.get() };
        if s.base == 0 {
            let at = memory_grow(0, ROOM / PAGE);
            assert!(at != usize::MAX, "a new instance has place for the room");
            s.base = at * PAGE;
        }
    }

    /// Whether memory ran out: what a call that broke down broke down of.
    #[no_mangle]
    pub extern "C" fn short() -> bool {
        // SAFETY: as above; nothing is being allocated now.
        unsafe { (*ALL.0.get()).short }
    }
}

#[cfg(target_arch = "wasm32")]
pub use global::open;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_never_overlap_and_the_room_is_whole_again() {
        let mut room = Room::new();
        let mut held: Vec<(usize, usize)> = Vec::new();
        let mut x = 1u32;
        let mut full = 0;
        for _ in 0..100_000 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            if x % 5 < 2 && !held.is_empty() {
                let (at, _) = held.swap_remove(x as usize / 7 % held.len());
                room.give(at);
                continue;
            }
            let size = LONG + x as usize % (4 * LONG);
            let Some(at) = room.take(size) else {
                full += 1;
                continue;
            };
            assert!(at % (1 << 16) == 0 && at + size <= ROOM);
            for (a, s) in &held {
                assert!(at + size <= *a || a + s <= at);
            }
            held.push((at, size));
        }
        assert!(full > 100, "it was full at times");
        for (at, _) in held {
            room.give(at);
        }
        assert_eq!(room.take(ROOM), Some(0));
        assert_eq!(room.take(LONG), None);
        room.give(0);
        assert_eq!(
            (0..).take_while(|_| room.take(LONG).is_some()).count(),
            MOST
        );
        assert_eq!(room.take(usize::MAX), None);
    }
}

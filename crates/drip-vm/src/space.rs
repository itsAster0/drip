use crate::Arena;
use std::alloc::{AllocError, Allocator, Global, Layout};
use std::cell::Cell;
use std::ptr::{self, NonNull};
use std::rc::Rc;

/// The memory behind texts, lists and maps.
pub enum Space {
    /// Gone at once when the event ends.
    Event(Arena),
    /// Stays until cleanup frees it.
    Lasts(Pool),
}

/// A block with the space it's from, so that it always goes back to the right one.
pub type Block<T> = Vec<T, Rc<Space>>;

// SAFETY: passes everything on to the one that made the block. A `Space` never changes from one to the other.
unsafe impl Allocator for Space {
    #[inline]
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        #[cfg(feature = "profile")]
        crate::profile::made(layout.size());
        match self {
            Space::Event(arena) => arena.allocate(layout),
            Space::Lasts(pool) => pool.allocate(layout),
        }
    }

    #[inline]
    unsafe fn deallocate(&self, block: NonNull<u8>, layout: Layout) {
        // SAFETY: the caller keeps the rules of `deallocate`, and the block is from this space.
        unsafe {
            match self {
                Space::Event(arena) => arena.deallocate(block, layout),
                Space::Lasts(pool) => pool.deallocate(block, layout),
            }
        }
    }

    #[inline]
    unsafe fn grow(
        &self,
        block: NonNull<u8>,
        old: Layout,
        new: Layout,
    ) -> Result<NonNull<[u8]>, AllocError> {
        #[cfg(feature = "profile")]
        crate::profile::made(new.size() - old.size());
        // SAFETY: as above.
        unsafe {
            match self {
                Space::Event(arena) => arena.grow(block, old, new),
                Space::Lasts(pool) => pool.grow(block, old, new),
            }
        }
    }
}

const SMALLEST: usize = 16;
const LARGEST: usize = 4096;
const SIZES: usize = (LARGEST / SMALLEST).ilog2() as usize + 1;

/// The bytes that a block of this many really takes.
pub fn block_size(bytes: usize) -> usize {
    match bytes {
        0 => 0,
        1..=LARGEST => bytes.next_power_of_two().max(SMALLEST),
        _ => bytes,
    }
}

/// Small blocks that cleanup freed are used again, so that an app that does the same all the time stops asking the
/// system for memory. They stay here until the pool is dropped. Large blocks are the system's.
pub struct Pool {
    chunks: Arena,
    /// The free blocks of each size. Each block holds the address of the next.
    free: [Cell<*mut u8>; SIZES],
}

impl Pool {
    pub fn new() -> Self {
        Self {
            chunks: Arena::new(usize::MAX),
            free: [const { Cell::new(ptr::null_mut()) }; SIZES],
        }
    }

    /// The list for blocks of this layout, and their size. None when the system has to do it.
    fn list(&self, layout: Layout) -> Option<(&Cell<*mut u8>, Layout)> {
        let size = block_size(layout.size());
        if size == 0 || size > LARGEST || layout.align() > SMALLEST {
            return None;
        }
        let list = &self.free[(size / SMALLEST).ilog2() as usize];
        Some((list, Layout::from_size_align(size, SMALLEST).ok()?))
    }
}

// SAFETY: a block is either in one list, or in use and in none. Two blocks from `chunks` never overlap, and `chunks`
// is only emptied when the pool is dropped. The same layout always leads to the same list, or to the system.
unsafe impl Allocator for Pool {
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        let Some((list, layout)) = self.list(layout) else {
            return Global.allocate(layout);
        };
        let Some(block) = NonNull::new(list.get()) else {
            return self.chunks.allocate(layout);
        };
        // SAFETY: `deallocate` wrote the next address here, and the block is aligned to 16.
        list.set(unsafe { block.cast::<*mut u8>().read() });
        Ok(NonNull::slice_from_raw_parts(block, layout.size()))
    }

    unsafe fn deallocate(&self, block: NonNull<u8>, layout: Layout) {
        if let Some((list, _)) = self.list(layout) {
            // SAFETY: nobody uses the block any more, and it has at least 16 bytes and is aligned to 16.
            unsafe { block.cast::<*mut u8>().write(list.get()) };
            list.set(block.as_ptr());
        } else {
            // SAFETY: `allocate` got it from the system with this layout.
            unsafe { Global.deallocate(block, layout) };
        }
    }

    unsafe fn grow(
        &self,
        block: NonNull<u8>,
        old: Layout,
        new: Layout,
    ) -> Result<NonNull<[u8]>, AllocError> {
        if self.list(old).is_none() && self.list(new).is_none() {
            // SAFETY: the system made it, and the caller keeps the rules of `grow`. It may be able to do so in place.
            return unsafe { Global.grow(block, old, new) };
        }
        let to = self.allocate(new)?;
        // SAFETY: both are at least `old.size()` long, and a new block doesn't overlap one in use. Then nobody uses
        // the old one any more.
        unsafe {
            to.cast::<u8>().copy_from_nonoverlapping(block, old.size());
            self.deallocate(block, old);
        }
        Ok(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freed_blocks_are_used_again() {
        let pool = Rc::new(Space::Lasts(Pool::new()));
        let make = |n: usize| {
            let mut list: Block<u64> = Vec::with_capacity_in(n, pool.clone());
            list.extend(0..n as u64);
            list
        };
        for n in [1, 2, 3, 100, 512] {
            let (first, second) = (make(n), make(n));
            let at = first.as_ptr();
            assert_ne!(at, second.as_ptr());
            drop(first);
            let third = make(n);
            assert_eq!(third.as_ptr(), at);
            assert!(
                second
                    .iter()
                    .chain(&third)
                    .copied()
                    .eq((0..n as u64).chain(0..n as u64))
            );
        }
        // From the smallest blocks up to those of the system, with everything still there.
        let mut grows = make(1);
        for x in 1..2000 {
            grows.push(x);
        }
        assert!(grows.into_iter().eq(0..2000));
    }
}

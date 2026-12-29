use std::alloc::{AllocError, Allocator, Layout, alloc, dealloc};
use std::cell::{Cell, RefCell};
use std::ptr::{self, NonNull};

const FIRST: usize = 16 * 1024;
/// Chunks stop doubling here, and a larger one isn't kept for the next event.
const LARGEST: usize = 1024 * 1024;
const ALIGN: usize = 16;

/// Memory for everything that one event makes and nobody keeps. Making something moves a pointer, and
/// [`Arena::reset`] frees all of it at once.
///
/// It holds at most `limit` bytes. Past that, `Vec::try_reserve` fails and plain `Vec::push` ends the
/// process, so code that runs scripts has to use the first.
pub struct Arena {
    base: Cell<*mut u8>,
    next: Cell<*mut u8>,
    end: Cell<*mut u8>,
    chunks: RefCell<Vec<(NonNull<u8>, Layout)>>,
    held: Cell<usize>,
    limit: Cell<usize>,
}

impl Arena {
    pub fn new(limit: usize) -> Self {
        Self {
            base: Cell::new(ptr::dangling_mut()),
            next: Cell::new(ptr::dangling_mut()),
            end: Cell::new(ptr::dangling_mut()),
            chunks: RefCell::new(Vec::new()),
            held: Cell::new(0),
            limit: Cell::new(limit),
        }
    }

    /// Updates the maximum bytes this arena may hold. Takes effect on subsequent chunks and resets.
    pub fn set_limit(&self, limit: usize) {
        self.limit.set(limit);
    }

    /// Bytes taken from the system.
    pub fn held(&self) -> usize {
        self.held.get()
    }

    /// Frees everything. One chunk stays, so the next event of this size asks the system for nothing.
    pub fn reset(&mut self) {
        // SAFETY: a block borrows the arena, so there are none.
        unsafe { self.clear() };
    }

    /// The same for an arena in an `Rc`, where blocks don't borrow it.
    ///
    /// # Safety
    /// No block that was made before is used or given back after this.
    pub(crate) unsafe fn clear(&self) {
        let mut chunks = self.chunks.borrow_mut();
        let cap = LARGEST.min(self.limit.get());
        chunks.sort_unstable_by_key(|(_, layout)| (layout.size() <= cap, layout.size()));
        let kept = chunks.pop_if(|(_, layout)| layout.size() <= cap);
        free(&mut chunks);
        self.empty();
        if let Some((base, layout)) = kept {
            chunks.push((base, layout));
            self.start(base, layout.size());
        }
    }

    fn empty(&self) {
        self.held.set(0);
        self.base.set(ptr::dangling_mut());
        self.next.set(ptr::dangling_mut());
        self.end.set(ptr::dangling_mut());
    }

    fn start(&self, base: NonNull<u8>, size: usize) {
        self.held.set(self.held.get() + size);
        self.base.set(base.as_ptr());
        self.next.set(base.as_ptr());
        // SAFETY: the chunk is `size` bytes long.
        self.end.set(unsafe { base.as_ptr().add(size) });
    }

    fn room(&self) -> usize {
        self.end.get().addr() - self.next.get().addr()
    }

    /// Whether the block is the last one made, so that its end can move. A block at the end of the chunk before
    /// can touch this chunk, so the end alone doesn't tell.
    fn is_last(&self, block: NonNull<u8>, size: usize) -> bool {
        let at = block.addr().get();
        size > 0 && at >= self.base.get().addr() && at + size == self.next.get().addr()
    }

    /// The same place, by a pointer for the whole chunk. Whoever has a block may name it by one that is only for its own bytes, and nothing
    /// outside of these may be touched through that. The block has to be in this chunk, as the last one is.
    #[inline]
    fn in_chunk(&self, block: NonNull<u8>) -> *mut u8 {
        self.base.get().with_addr(block.addr().get())
    }

    #[inline]
    fn take(&self, layout: Layout) -> Option<NonNull<[u8]>> {
        let next = self.next.get();
        let gap = next.addr().wrapping_neg() & (layout.align() - 1);
        if gap.checked_add(layout.size())? > self.room() {
            return None;
        }
        // SAFETY: the gap and the block both fit in the chunk.
        let block = unsafe { next.add(gap) };
        // SAFETY: as above.
        self.next.set(unsafe { block.add(layout.size()) });
        Some(NonNull::slice_from_raw_parts(
            NonNull::new(block)?,
            layout.size(),
        ))
    }

    #[cold]
    fn add_chunk(&self, layout: Layout) -> Result<(), AllocError> {
        let mut chunks = self.chunks.borrow_mut();
        // A chunk that is kept but too small would only count towards the limit.
        if chunks.len() == 1 && self.next.get() == self.base.get() {
            free(&mut chunks);
            self.empty();
        }
        chunks.try_reserve(1).map_err(|_| AllocError)?;
        let needed = layout
            .size()
            .checked_add(layout.align())
            .ok_or(AllocError)?;
        let double = chunks
            .last()
            .map_or(FIRST, |(_, last)| last.size().saturating_mul(2));
        let left = self.limit.get().saturating_sub(self.held.get());
        if needed > left {
            return Err(AllocError);
        }
        let size = needed.max(double.min(LARGEST)).min(left);
        let chunk = Layout::from_size_align(size, ALIGN).map_err(|_| AllocError)?;
        // SAFETY: `needed` is at least the alignment, so the size isn't 0.
        let base = NonNull::new(unsafe { alloc(chunk) }).ok_or(AllocError)?;
        chunks.push((base, chunk));
        self.start(base, size);
        Ok(())
    }
}

fn free(chunks: &mut Vec<(NonNull<u8>, Layout)>) {
    for (base, layout) in chunks.drain(..) {
        // SAFETY: `add_chunk` made it with this layout, and draining frees it only once.
        unsafe { dealloc(base.as_ptr(), layout) };
    }
}

impl Drop for Arena {
    fn drop(&mut self) {
        free(self.chunks.get_mut());
    }
}

// SAFETY: a block lies in a chunk that stays until `reset` or the drop, which both need the arena for
// themselves. `next` only goes back over the last block, when that one is given back or made smaller, so
// blocks never overlap. A chunk that `add_chunk` frees has no blocks except empty ones. Nothing here unwinds.
unsafe impl Allocator for Arena {
    #[inline]
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        if let Some(block) = self.take(layout) {
            return Ok(block);
        }
        self.add_chunk(layout)?;
        self.take(layout).ok_or(AllocError)
    }

    #[inline]
    unsafe fn deallocate(&self, block: NonNull<u8>, layout: Layout) {
        if self.is_last(block, layout.size()) {
            self.next.set(self.in_chunk(block));
        }
    }

    #[inline]
    unsafe fn grow(
        &self,
        block: NonNull<u8>,
        old: Layout,
        new: Layout,
    ) -> Result<NonNull<[u8]>, AllocError> {
        let more = new.size() - old.size();
        if self.is_last(block, old.size())
            && more <= self.room()
            && block.addr().get().is_multiple_of(new.align())
        {
            // SAFETY: there is room for `more` bytes in the chunk.
            self.next.set(unsafe { self.next.get().add(more) });
            let block = NonNull::new(self.in_chunk(block)).ok_or(AllocError)?;
            return Ok(NonNull::slice_from_raw_parts(block, new.size()));
        }
        let to = self.allocate(new)?;
        // SAFETY: both are at least `old.size()` long, and a new block doesn't overlap an old one.
        unsafe { to.cast::<u8>().copy_from_nonoverlapping(block, old.size()) };
        Ok(to)
    }

    #[inline]
    unsafe fn shrink(
        &self,
        block: NonNull<u8>,
        old: Layout,
        new: Layout,
    ) -> Result<NonNull<[u8]>, AllocError> {
        if !block.addr().get().is_multiple_of(new.align()) {
            let to = self.allocate(new)?;
            // SAFETY: both are at least `new.size()` long, and a new block doesn't overlap an old one.
            unsafe { to.cast::<u8>().copy_from_nonoverlapping(block, new.size()) };
            return Ok(to);
        }
        if self.is_last(block, old.size()) {
            // SAFETY: the new end lies inside the block.
            self.next
                .set(unsafe { self.in_chunk(block).add(new.size()) });
        }
        Ok(NonNull::slice_from_raw_parts(block, new.size()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same numbers on every run.
    fn random(seed: &mut u64) -> usize {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed as usize
    }

    #[test]
    fn blocks_keep_what_was_written() {
        let mut arena = Arena::new(usize::MAX);
        let mut seed = 7;
        for _ in 0..if cfg!(miri) { 3 } else { 200 } {
            let mut lists: Vec<(Vec<u64, &Arena>, Vec<u64>)> = Vec::new();
            let mut bytes: Vec<(Vec<u8, &Arena>, Vec<u8>)> = Vec::new();
            for _ in 0..300 {
                let n = random(&mut seed);
                match n % 7 {
                    0 => lists.push((Vec::new_in(&arena), Vec::new())),
                    1 => bytes.push((Vec::with_capacity_in(n % 50, &arena), Vec::new())),
                    2 if !lists.is_empty() => drop(lists.swap_remove(n / 7 % lists.len())),
                    3 if !lists.is_empty() => {
                        let at = n / 7 % lists.len();
                        lists[at].0.shrink_to_fit();
                    }
                    4 if !bytes.is_empty() => {
                        let at = n / 7 % bytes.len();
                        let more = [n as u8; 37];
                        bytes[at].0.extend_from_slice(&more);
                        bytes[at].1.extend_from_slice(&more);
                    }
                    _ if !lists.is_empty() => {
                        let at = n / 7 % lists.len();
                        for x in 0..n as u64 % 40 {
                            lists[at].0.push(x);
                            lists[at].1.push(x);
                        }
                    }
                    _ => {}
                }
            }
            assert!(lists.iter().all(|(ours, right)| ours[..] == right[..]));
            assert!(bytes.iter().all(|(ours, right)| ours[..] == right[..]));
            drop((lists, bytes));
            arena.reset();
        }
    }

    #[test]
    fn the_last_block_grows_in_place() {
        let arena = Arena::new(usize::MAX);
        let mut list = Vec::with_capacity_in(4, &arena);
        let before = list.as_ptr();
        list.extend(0..1000u64);
        assert_eq!(list.as_ptr(), before);
    }

    #[test]
    fn a_block_does_not_grow_into_the_next_chunk() {
        // The system may put a second chunk anywhere, so these two are halves of one piece.
        let mut both = vec![0u64; 2 * FIRST / 8];
        let base = NonNull::from(&mut both[..]).cast::<u8>();
        let arena = Arena::new(usize::MAX);
        arena.start(base, FIRST);
        let first = arena.allocate(Layout::new::<[u8; FIRST]>()).unwrap();
        let first = first.cast::<u8>();
        assert!(arena.is_last(first, FIRST));
        // SAFETY: the piece is twice as long.
        arena.start(unsafe { base.add(FIRST) }, FIRST);
        assert_eq!(first.addr().get() + FIRST, arena.next.get().addr());
        assert!(!arena.is_last(first, FIRST));
        let second = arena.allocate(Layout::new::<u64>()).unwrap().cast::<u8>();
        assert!(arena.is_last(second, 8));
    }

    #[test]
    fn alignment_is_kept() {
        let arena = Arena::new(usize::MAX);
        for shift in 0..13 {
            let layout = Layout::from_size_align(3, 1 << shift).unwrap();
            let block = arena.allocate(layout).unwrap();
            assert!(block.cast::<u8>().addr().get().is_multiple_of(1 << shift));
        }
    }

    #[test]
    fn a_repeated_event_needs_no_new_memory() {
        let mut arena = Arena::new(usize::MAX);
        let event = |arena: &Arena| Vec::<u8, _>::with_capacity_in(100_000, arena).len();
        event(&arena);
        arena.reset();
        let kept = (arena.held(), arena.next.get());
        assert!(kept.0 >= 100_000);
        for _ in 0..10 {
            event(&arena);
            arena.reset();
            assert_eq!((arena.held(), arena.next.get()), kept);
        }
    }

    #[test]
    fn a_huge_event_gives_its_memory_back() {
        let mut arena = Arena::new(usize::MAX);
        let small = Vec::<u8, _>::with_capacity_in(1000, &arena);
        let huge = Vec::<u8, _>::with_capacity_in(5 * LARGEST, &arena);
        drop((small, huge));
        arena.reset();
        assert_eq!(arena.held(), FIRST);
    }

    #[test]
    fn the_limit_is_an_error_and_not_a_crash() {
        let mut arena = Arena::new(100_000);
        let mut list = Vec::<u8, _>::new_in(&arena);
        assert!(list.try_reserve(200_000).is_err());
        assert!(list.try_reserve(50_000).is_ok());
        assert!(arena.held() <= 100_000);
        drop(list);
        arena.reset();
        assert!(Vec::<u8, _>::new_in(&arena).try_reserve(90_000).is_ok());
    }

    /// Whoever has a block can name it by a pointer that is only for its own bytes, such as one from a slice. What it grows into, and the
    /// block after it, still belong to the arena. Only Miri sees the difference.
    #[test]
    fn a_pointer_for_one_block_is_enough() {
        let arena = Arena::new(usize::MAX);
        let [small, large] = [8, 64].map(|size| Layout::from_size_align(size, 8).unwrap());
        let own = |mut block: NonNull<[u8]>| {
            // SAFETY: the block was just made, and nothing else uses it. A write needs nothing that was there.
            let bytes = unsafe {
                block.cast::<u8>().write_bytes(1, block.len());
                block.as_mut()
            };
            NonNull::from(bytes).cast::<u8>()
        };
        let block = own(arena.allocate(small).unwrap());
        // SAFETY: each layout is the one that the block has, and nothing uses the one before.
        unsafe {
            let block = own(arena.grow(block, small, large).unwrap());
            let block = own(arena.shrink(block, large, small).unwrap());
            let after = own(arena.allocate(large).unwrap());
            arena.deallocate(after, large);
            arena.deallocate(block, small);
        }
        let last = own(arena.allocate(large).unwrap());
        // SAFETY: as above.
        assert_eq!(unsafe { last.add(63).read() }, 1);
    }
}

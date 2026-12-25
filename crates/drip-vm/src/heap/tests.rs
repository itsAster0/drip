use super::*;

/// The three tables that an event has places in begin with a few that nobody counted. One that grew and is empty again gives back only
/// what it took. A worker also does so when only the others hold too much, and then tells what all of them share.
#[test]
fn a_table_gives_back_only_what_was_counted() {
    let events = [0, 512, 2048, 8191, 8192, 100_000];
    for (event, others) in events.into_iter().flat_map(|it| [(it, false), (it, true)]) {
        let shared = Shared::new(1 << 20);
        let mut heap = Heap::new(1 << 20, event, others.then(|| shared.clone()));
        let fixed = heap.bytes();
        assert_eq!(heap.budget.held, 0);
        let many = heap.marks.maps.first + 100;
        for _ in 0..many {
            let (text, map) = (
                Vec::new_in(heap.budget.lasts.clone()),
                Map::new(&heap.budget),
            );
            let list = List::new(&heap.budget);
            new_place(
                &mut heap.budget,
                &mut heap.marks.texts,
                &mut heap.texts,
                text,
            )
            .unwrap();
            new_place(
                &mut heap.budget,
                &mut heap.marks.lists,
                &mut heap.lists,
                list,
            )
            .unwrap();
            new_place(&mut heap.budget, &mut heap.marks.maps, &mut heap.maps, map).unwrap();
        }
        assert_eq!(heap.bytes(), fixed + heap.budget.held);
        // Nobody needs them any more, and there is no memory left. So each table gets as small as it can. The others hold more
        // than all of them may, so it stays so whatever this one gives back.
        let more = (1 << 20) + 1;
        if others {
            shared.add(more);
        } else {
            heap.budget.limit = 0;
        }
        let nothing = std::iter::empty::<(Kind, *mut u64)>();
        while {
            // SAFETY: there are no roots.
            unsafe { heap.piece(nothing.clone(), &|_| {}, Some(1 << 20)) }.unwrap();
            heap.phase != Phase::Idle
        } {}
        assert_eq!(
            heap.bytes(),
            fixed + heap.budget.held,
            "with {event} bytes for an event"
        );
        if others {
            let small = [
                heap.texts.capacity() - heap.texts.len(),
                heap.lists.capacity() - heap.lists.len(),
                heap.maps.capacity() - heap.maps.len(),
            ];
            assert_eq!(small, [0; 3], "with {event} bytes for an event");
            assert_eq!(shared.held(), more + heap.budget.held);
        }
    }
}

/// On 32-bit targets a handle past 2^32 must not wrap to place 0 and pass validation.
#[test]
fn handles_past_32_bits_are_not_valid() {
    let mut heap = Heap::new(1 << 20, 4096, None);
    let int = heap.add_type(Type::Int);
    let text = heap.add_type(Type::Text);
    let list = heap.add_type(Type::List(int));
    let map = heap.add_type(Type::Map(int, int));
    heap.add_record(&[int]);
    let record = heap.add_type(Type::Record(0));
    for handle in [1u64 << 32, (1u64 << 32) + 1, u64::MAX - 1] {
        for ty in [text, list, map, record] {
            assert!(!heap.has(handle, ty), "{handle:#x} {ty}");
        }
        assert!(!heap.marks.texts.is_event(handle));
        assert!(!heap.marks.lists.is_event(handle));
        assert!(!heap.marks.maps.is_event(handle));
    }
}

/// Falling far behind the cleanup goal must saturate `work`, not overflow a 32-bit shift.
#[test]
fn budget_work_does_not_overflow_when_far_behind() {
    let mut heap = Heap::new(1 << 20, 4096, None);
    heap.budget.goal = 0;
    heap.budget.step = 1;
    heap.budget.held = 100;
    heap.budget.piece = 1024;
    assert_eq!(heap.budget.work(), usize::MAX);
}

/// A text that is in a list many times is there once in the interpreter, and many times in its copy outside.
#[test]
fn sizes_past_32_bits_are_counted_whole() {
    const LONG: usize = 1 << 20;
    const TIMES: usize = 5_000;
    let mut heap = Heap::new(4 * LONG, 4096, None);
    let text = heap.add_type(Type::Text);
    let list = heap.add_type(Type::List(text));
    let long = heap.text_from(&"x".repeat(LONG)).unwrap();
    let many = heap.list_from(list, &[long; TIMES]).unwrap();
    let size = (LONG + size_of::<drip_code::border::Value>()) as u64 * TIMES as u64;
    assert_eq!(heap.size_outside(many, list), size);
    // 5000 items are halved 12 times.
    let steps = TIMES as u64 * 12 / 64 + LONG as u64 * TIMES as u64 * 12 / 512;
    assert_eq!(heap.steps_to_sort(many, true), steps);
}

use super::*;

/// The three tables that an event has places in begin with a few that nobody counted. One that grew and is empty again gives back only
/// what it took.
#[test]
fn a_table_gives_back_only_what_was_counted() {
    for event in [0, 512, 2048, 8191, 8192, 100_000] {
        let mut heap = Heap::new(1 << 20, event, None);
        let fixed = heap.bytes();
        assert_eq!(heap.budget.held, 0);
        let many = heap.marks.maps.first + 100;
        for _ in 0..many {
            let (text, map) = (
                Vec::new_in(heap.budget.lasts.clone()),
                Map::new(&heap.budget),
            );
            let list = List::new(&heap.budget);
            place(
                &mut heap.budget,
                &mut heap.marks.texts,
                &mut heap.texts,
                text,
            )
            .unwrap();
            place(
                &mut heap.budget,
                &mut heap.marks.lists,
                &mut heap.lists,
                list,
            )
            .unwrap();
            place(&mut heap.budget, &mut heap.marks.maps, &mut heap.maps, map).unwrap();
        }
        assert_eq!(heap.bytes(), fixed + heap.budget.held);
        // Nobody needs them any more, and there is no memory left. So each table gets as small as it can.
        heap.budget.limit = 0;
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
    }
}

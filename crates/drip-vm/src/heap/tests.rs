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

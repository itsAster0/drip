//! What a view read. One that sorts reads the same cells hundreds of thousands of times, so they are folded on the way.

use super::{Cell, keep_reads};

/// So many are noted before they are folded for the first time.
const ROOM: usize = 1024;

#[derive(Default)]
pub struct Reads {
    cells: Vec<Cell>,
    /// By column: the run that keeps it whole, so another of its cells is no news.
    whole: Vec<u64>,
    run: u64,
    /// Folds when so many are there.
    next: usize,
    /// Only keeps its room.
    spare: Vec<Cell>,
}

impl Reads {
    /// Another run begins, which read nothing yet.
    pub fn begin(&mut self) {
        self.cells.clear();
        self.run += 1;
        self.next = ROOM;
    }

    pub fn note(&mut self, cell: Cell) {
        if let Cell::Field { column, .. } = cell
            && self.whole.get(column as usize) == Some(&self.run)
        {
            return;
        }
        self.cells.push(cell);
        if self.cells.len() >= self.next {
            self.fold();
        }
    }

    #[cold]
    fn fold(&mut self) {
        let mut folded = std::mem::take(&mut self.spare);
        keep_reads(&mut self.cells, &mut folded);
        for &cell in &folded {
            if let Cell::Field { column, row: 0 } = cell {
                let at = column as usize;
                if self.whole.len() <= at {
                    self.whole.resize(at + 1, 0);
                }
                self.whole[at] = self.run;
            }
        }
        self.spare = std::mem::replace(&mut self.cells, folded);
        // As many again, so that this takes no more time than the notes themselves.
        self.next = ROOM.max(2 * self.cells.len());
    }

    /// What the view keeps of it.
    pub fn end(&mut self, keeps: &mut Vec<Cell>) {
        keep_reads(&mut self.cells, keeps);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use drip_code::border::APP;

    /// Folding on the way leaves the same as folding once at the end.
    #[test]
    fn folding_on_the_way_changes_nothing() {
        let mut n = 7_u32;
        let mut random = |below: u32| {
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (n >> 16) % below
        };
        let mut reads = Reads::default();
        for round in 0..200 {
            let mut all = vec![];
            reads.begin();
            // Few rows of some columns, many of others, and some states.
            for _ in 0..random(8 * ROOM as u32) {
                let column = random(12);
                let cell = match random(9) {
                    0 => Cell::State {
                        scope: APP + u64::from(random(40)),
                        value: random(40),
                    },
                    1 if round % 5 == 0 => Cell::Field { column, row: 0 },
                    _ => Cell::Field {
                        column,
                        row: 1 + random(1 << column),
                    },
                };
                all.push(cell);
                reads.note(cell);
                assert!(reads.cells.len() < 8 * ROOM);
            }
            let (mut one, mut other) = (vec![], vec![]);
            keep_reads(&mut all, &mut one);
            reads.end(&mut other);
            assert_eq!(one, other, "round {round}");
        }
    }
}

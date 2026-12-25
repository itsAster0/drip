//! What a view read. One that sorts reads the same cells hundreds of thousands of times, so they are folded on the way.

use super::{Cell, MOST_CELLS, keep_reads};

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
    /// Where each part that is still open begins.
    parts: Vec<usize>,
    // These only keep their room.
    spare: Vec<Cell>,
    folded: Vec<Cell>,
}

impl Reads {
    /// Another run begins, which read nothing yet.
    pub fn begin(&mut self) {
        self.cells.clear();
        self.parts.clear();
        self.run += 1;
        self.next = ROOM;
    }

    /// What comes from here on is noted by itself, until `end_part`.
    pub fn begin_part(&mut self) {
        self.parts.push(self.cells.len());
        self.run += 1;
        self.next = self.cells.len() + ROOM;
    }

    /// Gives what was read since the last `begin_part`, which counts for the part around it too.
    pub fn end_part(&mut self) -> Vec<Cell> {
        self.fold();
        let from = self.parts.pop().unwrap_or(0);
        // The part around it keeps other columns whole.
        self.run += 1;
        self.cells[from..].to_vec()
    }

    /// All of these again.
    pub fn again(&mut self, cells: &[Cell]) {
        cells.iter().for_each(|&cell| self.note(cell));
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

    /// So many reads of a column at once. Many count as all of it, also when some are of the same row.
    pub fn note_rows(&mut self, column: u32, count: usize, rows: impl Iterator<Item = u32>) {
        if self.whole.get(column as usize) == Some(&self.run) {
            return;
        }
        if count > MOST_CELLS {
            self.note(Cell::Field { column, row: 0 });
            self.is_whole(column);
        } else {
            rows.for_each(|row| self.note(Cell::Field { column, row }));
        }
    }

    fn is_whole(&mut self, column: u32) {
        let at = column as usize;
        if self.whole.len() <= at {
            self.whole.resize(at + 1, 0);
        }
        self.whole[at] = self.run;
    }

    #[cold]
    fn fold(&mut self) {
        let from = self.parts.last().copied().unwrap_or(0);
        let mut read = std::mem::take(&mut self.spare);
        read.extend(self.cells.drain(from..));
        let mut folded = std::mem::take(&mut self.folded);
        keep_reads(&mut read, &mut folded);
        for &cell in &folded {
            if let Cell::Field { column, row: 0 } = cell {
                self.is_whole(column);
            }
        }
        self.cells.extend(&folded);
        // As many again, so that this takes no more time than the notes themselves.
        self.next = self.cells.len() + ROOM.max(folded.len());
        (self.spare, self.folded) = (read, folded);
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

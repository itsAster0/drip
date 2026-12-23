//! The same work in ordinary Rust. Its whole numbers don't check for overflow, and Drip's do.

pub fn calls(n: i64) -> i64 {
    if n < 2 {
        return n;
    }
    calls(n - 1) + calls(n - 2)
}

pub fn whole(n: i64) -> i64 {
    let mut t = 0;
    for i in 0..n {
        t += i % 7;
    }
    t
}

pub fn decimals(n: i64) -> f64 {
    let mut t = 0.0;
    for i in 0..n {
        t = t * 0.999 + i as f64 * 0.5;
    }
    t
}

/// Clears the list but keeps its memory, as the others do.
#[allow(clippy::manual_swap)]
pub fn sort(xs: &mut Vec<i64>, n: i64) -> i64 {
    xs.clear();
    for i in 0..n {
        xs.push((i * 7919) % 1009);
    }
    for _ in 0..n {
        for j in 0..xs.len() - 1 {
            if xs[j] > xs[j + 1] {
                let x = xs[j];
                xs[j] = xs[j + 1];
                xs[j + 1] = x;
            }
        }
    }
    let mut t = 0;
    for (i, x) in xs.iter().enumerate() {
        t += i as i64 * x;
    }
    t
}

/// Only `likes` is read. The other two are there because every record in the trial has them.
#[allow(dead_code)]
pub struct Card {
    title: i64,
    body: i64,
    likes: i64,
}

pub fn cards() -> Vec<Card> {
    (0..10_000)
        .map(|likes| Card {
            title: 1,
            body: 2,
            likes,
        })
        .collect()
}

pub fn fields(cards: &[Card]) -> i64 {
    let mut t = 0;
    for card in cards {
        t += card.likes;
    }
    t
}

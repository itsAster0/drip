//! Exact for small sets, then HyperLogLog with 12 index bits.
//! Union is idempotent, so daily sketches also answer monthly questions.
#[derive(Clone)]
pub(super) enum Sketch {
    Exact(Vec<u64>),
    Large(Box<[u8; 4096]>),
}

impl Default for Sketch {
    fn default() -> Self {
        Self::Exact(vec![])
    }
}

impl Sketch {
    pub fn insert(&mut self, hash: u64) {
        match self {
            Self::Exact(values) => {
                let Err(i) = values.binary_search(&hash) else {
                    return;
                };
                values.insert(i, hash);
                if values.len() > 256 {
                    let mut large = Self::Large(Box::new([0; 4096]));
                    large.join(self);
                    *self = large;
                }
            }
            Self::Large(registers) => {
                let r = &mut registers[(hash & 4095) as usize];
                *r = (*r).max(((hash >> 12).leading_zeros() - 11) as u8);
            }
        }
    }

    pub fn join(&mut self, other: &Self) {
        match (&mut *self, other) {
            (_, Self::Exact(values)) => {
                for &value in values {
                    self.insert(value)
                }
            }
            (Self::Large(a), Self::Large(b)) => {
                for (x, &y) in a.iter_mut().zip(b.iter()) {
                    *x = (*x).max(y)
                }
            }
            (Self::Exact(_), Self::Large(_)) => {
                let mut large = other.clone();
                large.join(self);
                *self = large;
            }
        }
    }

    pub fn count(&self) -> u64 {
        let r = match self {
            Self::Exact(v) => return v.len() as u64,
            Self::Large(r) => r,
        };
        let m = 4096.0;
        let sum: f64 = r.iter().map(|&x| 2f64.powi(-i32::from(x))).sum();
        let raw = 0.7213 / (1.0 + 1.079 / m) * m * m / sum;
        let empty = r.iter().filter(|&&x| x == 0).count() as f64;
        if raw <= 2.5 * m && empty > 0.0 {
            (m * (m / empty).ln()).round() as u64
        } else {
            raw.round() as u64
        }
    }
}

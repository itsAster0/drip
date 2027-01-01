//! One bounded set of nonblocking sockets, separate from ordinary HTTP slots.
//! Send the published revision on connect, on change and as a heartbeat.
use crate::keeper::Keeper;
use std::collections::BTreeSet;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// So many phones hear of something new in one tick. All of them ask for files right after that, and at once they would take every place that
/// the server has for requests. With 4 ticks a second, 4096 phones know it after 32 seconds.
const AT_ONCE: usize = 32;

#[derive(Default)]
pub struct Watches {
    phones: Mutex<Vec<Phone>>,
    counter: Mutex<Option<std::thread::Thread>>,
}

struct Phone {
    stream: TcpStream,
    app: String,
    sent: u64,
    at: Instant,
    input: Vec<u8>,
}

impl Watches {
    pub fn open(&self, mut stream: TcpStream, app: &str, key: &str) {
        let Some(accept) = accept(key) else { return };
        if stream.set_nonblocking(true).is_err() {
            return;
        }
        let mut phones = self.phones.lock().unwrap();
        if phones.len() >= 4096 {
            let _ =
                stream.write_all(b"HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\n\r\n");
            return;
        }
        let reply = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        if stream.write_all(reply.as_bytes()).is_ok() {
            let first = !phones.iter().any(|it| it.app == app);
            phones.push(Phone {
                stream,
                app: app.into(),
                sent: 0,
                at: Instant::now(),
                input: vec![],
            });
            drop(phones);
            // For the others the count is there already.
            if first
                && let Some(thread) = self
                    .counter
                    .lock()
                    .unwrap_or_else(|it| it.into_inner())
                    .as_ref()
            {
                thread.unpark();
            }
        }
    }

    /// The counter thread parks here and wakes at once when a watch opens.
    pub fn set_counter_thread(&self, thread: std::thread::Thread) {
        *self.counter.lock().unwrap_or_else(|it| it.into_inner()) = Some(thread);
    }

    pub fn tick(&self, keeper: &Keeper) {
        let mut left = AT_ONCE;
        self.phones
            .lock()
            .unwrap()
            .retain_mut(|p| p.tick(keeper.watch_revision(&p.app), &mut left));
    }

    /// Reads notice counts for apps that somebody watches, without holding the watch lock.
    pub fn sync_notices(&self, keeper: &Keeper) {
        let apps: BTreeSet<String> = {
            let phones = self.phones.lock().unwrap();
            phones.iter().map(|p| p.app.clone()).collect()
        };
        for app in apps {
            let _ = keeper.sync_notices(&app);
        }
    }
}

impl Phone {
    /// `left` is how many more may hear of something new in this tick.
    fn tick(&mut self, published: Option<u64>, left: &mut usize) -> bool {
        // Only masked control frames come back. Bound work even for a noisy peer.
        let mut buf = [0; 256];
        match self.stream.read(&mut buf) {
            Ok(0) => return false,
            Ok(n) => self.input.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == ErrorKind::WouldBlock => (),
            Err(_) => return false,
        }
        while self.input.len() >= 2 {
            let op = self.input[0];
            let len = (self.input[1] & 127) as usize;
            if !matches!(op, 0x88..=0x8a) || self.input[1] < 128 || len > 125 {
                return false;
            }
            if self.input.len() < 6 + len {
                break;
            }
            if op != 0x8a {
                let mut reply = vec![if op == 0x89 { 0x8a } else { 0x88 }, len as u8];
                for i in 0..len {
                    reply.push(self.input[6 + i] ^ self.input[2 + i % 4]);
                }
                if self.stream.write_all(&reply).is_err() || op == 0x88 {
                    return false;
                }
            }
            self.input.drain(..6 + len);
        }
        let Some(n) = published else {
            // Not ready yet for a watch that is already open, or the app isn't published.
            return true;
        };
        if n != self.sent {
            if *left == 0 {
                return true;
            }
            *left -= 1;
        }
        if n != self.sent || self.at.elapsed() >= Duration::from_secs(25) {
            let mut frame = [0x82, 8, 0, 0, 0, 0, 0, 0, 0, 0];
            frame[2..].copy_from_slice(&n.to_be_bytes());
            if self.stream.write_all(&frame).is_err() {
                return false;
            }
            self.sent = n;
            self.at = Instant::now();
        }
        true
    }
}

// RFC 6455 handshake only. SHA-1 always has exactly two blocks here.
fn accept(key: &str) -> Option<String> {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = key.as_bytes();
    if bytes.len() != 24
        || !bytes.ends_with(b"==")
        || !bytes[..22].iter().all(|c| ABC.contains(c))
        || !b"AQgw".contains(&bytes[21])
    {
        return None;
    }
    let mut data = [0u8; 128];
    data[..24].copy_from_slice(bytes);
    data[24..60].copy_from_slice(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    data[60] = 128;
    data[126..].copy_from_slice(&480u16.to_be_bytes());
    let mut h = [
        0x67452301u32,
        0xefcdab89,
        0x98badcfe,
        0x10325476,
        0xc3d2e1f0,
    ];
    for block in data.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (word, bytes) in w.iter_mut().zip(block.as_chunks::<4>().0) {
            *word = u32::from_be_bytes(*bytes);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, word) in w.into_iter().enumerate() {
            let (f, k) = match i {
                0..20 => ((b & c) | (!b & d), 0x5a827999),
                20..40 => (b ^ c ^ d, 0x6ed9eba1),
                40..60 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6),
            };
            let next = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            [a, b, c, d, e] = [next, a, b.rotate_left(30), c, d];
        }
        for (v, x) in h.iter_mut().zip([a, b, c, d, e]) {
            *v = v.wrapping_add(x);
        }
    }
    let mut out = String::new();
    let mut bits = 0u32;
    let mut left = 0;
    for byte in h.into_iter().flat_map(u32::to_be_bytes).chain([0]) {
        bits = (bits << 8) | byte as u32;
        left += 8;
        while left >= 6 {
            left -= 6;
            out.push(ABC[((bits >> left) & 63) as usize] as char);
        }
    }
    out.pop();
    out.push('=');
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn something_new_goes_to_a_few_phones_at_a_time() {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut phones = Vec::new();
        let mut ends = Vec::new();
        for _ in 0..5 {
            ends.push(TcpStream::connect(door.local_addr().unwrap()).unwrap());
            let stream = door.accept().unwrap().0;
            stream.set_nonblocking(true).unwrap();
            phones.push(Phone {
                stream,
                app: "in.example".into(),
                sent: 0,
                at: Instant::now(),
                input: vec![],
            });
        }
        let mut heard = |published| {
            let mut left = 2;
            phones.retain_mut(|p| p.tick(Some(published), &mut left));
            assert_eq!(phones.len(), 5);
            phones.iter().filter(|p| p.sent == published).count()
        };
        assert_eq!([heard(7), heard(7), heard(7), heard(7)], [2, 4, 5, 5]);
        // One that waited hears only of the newest.
        assert_eq!([heard(8), heard(9), heard(9), heard(9)], [2, 2, 4, 5]);
        let mut frame = [0; 10];
        ends[4].read_exact(&mut frame).unwrap();
        assert_eq!(frame, [0x82, 8, 0, 0, 0, 0, 0, 0, 0, 7]);
        ends[4].read_exact(&mut frame).unwrap();
        assert_eq!(frame[9], 9);
    }
}

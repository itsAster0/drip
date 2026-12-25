//! The few things a store asks of a disk, so that tests can put a pretend one in its place.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

const LOCK_POLL: Duration = Duration::from_millis(20);

/// Files in one folder, by name. What was written is only safe from a loss of power after `sync`, and a new name, a
/// changed one or a removed one only after `sync_folder`.
pub trait Disk: Send + 'static {
    fn read(&self, name: &str) -> io::Result<Vec<u8>>;
    fn names(&self) -> io::Result<Vec<String>>;
    /// Makes an empty file, also when there is one already.
    fn create(&mut self, name: &str) -> io::Result<()>;
    /// After an error, a part of `bytes` may be there.
    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()>;
    fn sync(&mut self, name: &str) -> io::Result<()>;
    fn sync_folder(&mut self) -> io::Result<()>;
    /// Replaces `to`, which is always either the old file or the new one.
    fn rename(&mut self, from: &str, to: &str) -> io::Result<()>;
    fn remove(&mut self, name: &str) -> io::Result<()>;
}

/// A real folder. It's made when it isn't there.
pub struct Folder {
    path: PathBuf,
    /// The folder is new, so its own name isn't safe yet.
    new: bool,
    /// Held while a store uses the folder, so two processes can't damage the same files.
    _lock: Option<File>,
}

impl Folder {
    pub fn new(path: &Path) -> io::Result<Self> {
        let new = !path.exists();
        fs::create_dir_all(path)?;
        let path = path.canonicalize()?;
        Ok(Folder {
            path,
            new,
            _lock: None,
        })
    }

    /// Takes an exclusive non-blocking lock on the folder itself, without adding a file to it.
    pub fn locked(path: &Path) -> io::Result<Self> {
        Self::locked_for(path, Duration::ZERO)
    }

    /// The same, retrying every 20 ms for up to `wait` while another process finishes releasing the lock.
    pub fn locked_for(path: &Path, wait: Duration) -> io::Result<Self> {
        let mut folder = Self::new(path)?;
        folder.lock_for(wait)?;
        Ok(folder)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn lock_for(&mut self, wait: Duration) -> io::Result<()> {
        let dir = File::open(&self.path)?;
        if try_lock_for(wait, || dir.try_lock())? {
            self._lock = Some(dir);
        }
        Ok(())
    }
}

/// Whether an `io::Error` means this filesystem or kernel does not support `flock`.
fn lock_unsupported(error: &io::Error) -> bool {
    if matches!(
        error.kind(),
        ErrorKind::Unsupported | ErrorKind::InvalidInput
    ) {
        return true;
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const ENOLCK: i32 = 37;
    #[cfg(target_os = "macos")]
    const ENOLCK: i32 = 77;
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
    {
        error.raw_os_error() == Some(ENOLCK)
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
    {
        false
    }
}

/// Retries `attempt` for up to `wait`. Gives `Ok(true)` when locked, `Ok(false)` when locks aren't supported.
fn try_lock_for(
    wait: Duration,
    mut attempt: impl FnMut() -> Result<(), TryLockError>,
) -> io::Result<bool> {
    let began = Instant::now();
    loop {
        match attempt() {
            Ok(()) => return Ok(true),
            Err(TryLockError::Error(error)) if lock_unsupported(&error) => return Ok(false),
            Err(TryLockError::Error(error)) => return Err(error),
            Err(TryLockError::WouldBlock) => {
                let left = wait.saturating_sub(began.elapsed());
                if left.is_zero() {
                    return Err(io::Error::new(
                        ErrorKind::WouldBlock,
                        "the folder is in use",
                    ));
                }
                thread::sleep(LOCK_POLL.min(left));
            }
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if let Some(lock) = &self._lock {
            // Release explicitly so a concurrent fork/exec in another thread cannot hold the lock
            // until execve closes O_CLOEXEC descriptors.
            let _ = lock.unlock();
        }
    }
}

impl Disk for Folder {
    fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        fs::read(self.path.join(name))
    }

    fn names(&self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        let entries = match fs::read_dir(&self.path) {
            // The phone cleared all of its cache.
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(names),
            entries => entries?,
        };
        for entry in entries {
            // A name that isn't text isn't one of ours.
            names.extend(entry?.file_name().into_string().ok());
        }
        Ok(names)
    }

    fn create(&mut self, name: &str) -> io::Result<()> {
        let path = self.path.join(name);
        let made = File::create(&path);
        if let Err(error) = &made
            && error.kind() == ErrorKind::NotFound
        {
            fs::create_dir_all(&self.path)?;
            self.new = true;
            File::create(&path)?;
            return Ok(());
        }
        made.map(|_| ())
    }

    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.path.join(name);
        OpenOptions::new().append(true).open(path)?.write_all(bytes)
    }

    fn sync(&mut self, name: &str) -> io::Result<()> {
        File::open(self.path.join(name))?.sync_all()
    }

    fn sync_folder(&mut self) -> io::Result<()> {
        File::open(&self.path)?.sync_all()?;
        if self.new
            && let Some(parent) = self.path.parent()
        {
            File::open(parent)?.sync_all()?;
        }
        self.new = false;
        Ok(())
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        fs::rename(self.path.join(from), self.path.join(to))
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        fs::remove_file(self.path.join(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_lock_errors_proceed_without_a_lock() {
        let mut errors = vec![
            io::Error::new(ErrorKind::Unsupported, "unsupported"),
            io::Error::new(ErrorKind::InvalidInput, "einval"),
        ];
        #[cfg(any(target_os = "linux", target_os = "android"))]
        errors.push(io::Error::from_raw_os_error(37)); // ENOLCK
        #[cfg(target_os = "macos")]
        errors.push(io::Error::from_raw_os_error(77)); // ENOLCK

        for error in errors {
            let mut once = Some(error);
            let result = try_lock_for(Duration::from_millis(50), || {
                Err(TryLockError::Error(once.take().unwrap()))
            });
            assert!(!result.unwrap());
        }

        let denied = try_lock_for(Duration::from_millis(50), || {
            Err(TryLockError::Error(io::Error::new(
                ErrorKind::PermissionDenied,
                "denied",
            )))
        });
        assert_eq!(denied.unwrap_err().kind(), ErrorKind::PermissionDenied);
    }

    #[test]
    fn waiting_lock_retries_until_released_or_times_out() {
        let mut tries = 0;
        let locked = try_lock_for(Duration::from_millis(200), || {
            tries += 1;
            if tries < 3 {
                Err(TryLockError::WouldBlock)
            } else {
                Ok(())
            }
        });
        assert!(locked.unwrap());
        assert_eq!(tries, 3);

        let began = Instant::now();
        let busy = try_lock_for(Duration::from_millis(60), || Err(TryLockError::WouldBlock));
        assert_eq!(busy.unwrap_err().kind(), ErrorKind::WouldBlock);
        assert!(began.elapsed() >= Duration::from_millis(50));
    }
}

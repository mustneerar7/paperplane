//! Keeps one copy of Paperplane running on a data folder.
//!
//! The first copy locks a file there and listens on a local port, which it writes to a second
//! file together with a random word. A later copy finds the lock taken, sends the word to that
//! port and ends, and the first one comes to the front. The system frees the lock with the
//! process, so a crash leaves nothing behind that blocks the next start.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::hash::{BuildHasher as _, RandomState};
use std::io::{self, Read as _, Write as _};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};

const LOCK_FILE: &str = "paperplane.lock";
// Apart from the lock, since Windows lets nobody read a locked file.
const PORT_FILE: &str = "paperplane.port";

// The first copy may still be starting, or quitting, for which core alone may take 2 seconds.
const PATIENCE: Duration = Duration::from_secs(4);
const RETRY: Duration = Duration::from_millis(50);
const TALK_TIME: Duration = Duration::from_secs(1);

const MAX_MESSAGE: usize = 64;
// Tells our first copy from another program that has since been given its port.
const ANSWER: &[u8] = b"shown";

pub struct Instance {
    _lock: Option<File>,
}

/// Returns `None` once another copy, which has the lock, has shown itself. `show` does that for
/// this copy, and returns whether it still can.
pub fn claim(folder: &Path, show: impl Fn() -> bool + Send + 'static) -> Result<Option<Instance>> {
    claim_within(PATIENCE, folder, show)
}

fn claim_within(
    patience: Duration,
    folder: &Path,
    show: impl Fn() -> bool + Send + 'static,
) -> Result<Option<Instance>> {
    let deadline = Instant::now() + patience;
    loop {
        match lock(folder) {
            Ok(Some(lock)) => {
                if let Err(error) = listen(folder, show) {
                    tracing::warn!(%error, "a second start cannot bring this copy to the front");
                }
                return Ok(Some(Instance { _lock: Some(lock) }));
            }
            Ok(None) => {}
            // Some network folders have no locks. That should not keep the app from starting.
            Err(error) => {
                tracing::warn!(%error, "could not lock the data folder");
                return Ok(Some(Instance { _lock: None }));
            }
        }
        if signal(folder).unwrap_or(false) {
            return Ok(None);
        }
        if Instant::now() >= deadline {
            bail!(
                "another copy is using {} and does not answer",
                folder.display()
            );
        }
        thread::sleep(RETRY);
    }
}

fn lock(folder: &Path) -> io::Result<Option<File>> {
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).write(true);
    let file = options.open(folder.join(LOCK_FILE))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

fn listen(folder: &Path, show: impl Fn() -> bool + Send + 'static) -> io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    let word = random_word();
    fs::write(folder.join(PORT_FILE), format!("{port} {word}"))?;
    let answer = move || {
        loop {
            let Ok((mut stream, _)) = listener.accept() else {
                thread::sleep(RETRY);
                continue;
            };
            if read_message(&mut stream).is_ok_and(|m| m == word.as_bytes()) && show() {
                let _ = stream.write_all(ANSWER);
            }
        }
    };
    thread::Builder::new()
        .name("second-start".to_owned())
        .spawn(answer)?;
    Ok(())
}

fn read_message(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    let deadline = Instant::now() + TALK_TIME;
    let mut buffer = [0; MAX_MESSAGE];
    let mut length = 0;
    while length < MAX_MESSAGE {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left))?;
        match stream.read(&mut buffer[length..])? {
            0 => break,
            read => length += read,
        }
    }
    Ok(buffer[..length].to_vec())
}

fn signal(folder: &Path) -> io::Result<bool> {
    let file = fs::read_to_string(folder.join(PORT_FILE))?;
    let Some((port, word)) = file.split_once(' ') else {
        return Ok(false);
    };
    let Ok(port) = port.parse::<u16>() else {
        return Ok(false);
    };
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&address, TALK_TIME)?;
    stream.set_read_timeout(Some(TALK_TIME))?;
    stream.write_all(word.as_bytes())?;
    stream.shutdown(Shutdown::Write)?;
    let mut answer = [0; ANSWER.len()];
    stream.read_exact(&mut answer)?;
    Ok(answer == ANSWER)
}

// std has no random numbers, but the system seeds the keys of its hash maps.
fn random_word() -> String {
    let part = || RandomState::new().hash_one(0);
    format!("{:016x}{:016x}", part(), part())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    const SHORT: Duration = Duration::from_millis(200);

    fn send(port: u16, message: &[u8]) -> Vec<u8> {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        let _ = stream.write_all(message);
        let _ = stream.shutdown(Shutdown::Write);
        let mut answer = vec![];
        let _ = stream.read_to_end(&mut answer);
        answer
    }

    #[test]
    fn a_second_copy_shows_the_first_and_can_start_once_it_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let shown = Arc::new(AtomicUsize::new(0));
        let count = shown.clone();
        let show = move || {
            count.fetch_add(1, Ordering::SeqCst);
            true
        };
        let first = claim(dir.path(), show).unwrap();
        assert!(first.is_some());
        for starts in 1..=2 {
            assert!(claim(dir.path(), || true).unwrap().is_none());
            assert_eq!(shown.load(Ordering::SeqCst), starts);
        }
        drop(first);
        assert!(claim(dir.path(), || true).unwrap().is_some());
    }

    #[test]
    fn copies_on_different_folders_run_side_by_side() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let a = claim(a.path(), || true).unwrap();
        let b = claim(b.path(), || true).unwrap();
        assert!(a.is_some() && b.is_some());
    }

    #[test]
    fn of_copies_that_start_together_one_runs() {
        let dir = tempfile::tempdir().unwrap();
        let claims: Vec<_> = thread::scope(|scope| {
            let start = || scope.spawn(|| claim(dir.path(), || true).unwrap());
            let starts: Vec<_> = (0..8).map(|_| start()).collect();
            starts.into_iter().map(|s| s.join().unwrap()).collect()
        });
        assert_eq!(claims.iter().flatten().count(), 1);
    }

    #[test]
    fn only_the_right_word_is_a_signal() {
        let dir = tempfile::tempdir().unwrap();
        let shown = Arc::new(AtomicUsize::new(0));
        let count = shown.clone();
        let show = move || {
            count.fetch_add(1, Ordering::SeqCst);
            true
        };
        let _first = claim(dir.path(), show).unwrap();
        let file = fs::read_to_string(dir.path().join(PORT_FILE)).unwrap();
        let (port, word) = file.split_once(' ').unwrap();
        let port = port.parse().unwrap();

        for wrong in ["", "wrong", &word[1..], &word.repeat(20)] {
            assert_eq!(send(port, wrong.as_bytes()), b"", "{wrong}");
        }
        assert_eq!(shown.load(Ordering::SeqCst), 0);
        assert_eq!(send(port, word.as_bytes()), ANSWER);
        assert_eq!(shown.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_first_copy_that_does_not_answer_ends_the_second() {
        let dir = tempfile::tempdir().unwrap();
        let _lock = lock(dir.path()).unwrap().unwrap();
        assert!(claim_within(SHORT, dir.path(), || true).is_err());

        // Another program has the port of a copy that crashed.
        let other = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = other.local_addr().unwrap().port();
        fs::write(dir.path().join(PORT_FILE), format!("{port} word")).unwrap();
        thread::spawn(move || {
            for stream in other.incoming() {
                let _ = stream.unwrap().write_all(b"hello");
            }
        });
        assert!(claim_within(SHORT, dir.path(), || true).is_err());
    }

    #[test]
    fn a_start_while_the_first_copy_quits_takes_over() {
        let dir = tempfile::tempdir().unwrap();
        let first = claim(dir.path(), || false).unwrap();
        let quits = thread::spawn(move || {
            thread::sleep(SHORT);
            drop(first);
        });
        assert!(claim(dir.path(), || true).unwrap().is_some());
        quits.join().unwrap();
    }
}

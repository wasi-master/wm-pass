//! The clipboard, on this side of the bridge, so a secret bound for it never reaches the page.
//! Marked to stay out of clipboard history, and cleared on a timer only if it is still ours.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use arboard::Clipboard;
use zeroize::Zeroizing;

/// On Linux the contents last only as long as this object does.
static BOARD: Mutex<Option<Clipboard>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);

fn with_board<T>(run: impl FnOnce(&mut Clipboard) -> Result<T, arboard::Error>) -> Result<T, String> {
    let mut guard = BOARD.lock().map_err(|_| "the clipboard is busy".to_owned())?;
    if guard.is_none() {
        *guard = Some(Clipboard::new().map_err(|e| e.to_string())?);
    }
    let board = guard.as_mut().ok_or("the clipboard is not available")?;
    run(board).map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
fn set_hidden(board: &mut Clipboard, text: &str) -> Result<(), arboard::Error> {
    use arboard::SetExtApple;
    board.set().exclude_from_history().text(text)
}

#[cfg(target_os = "windows")]
fn set_hidden(board: &mut Clipboard, text: &str) -> Result<(), arboard::Error> {
    use arboard::SetExtWindows;
    board.set().exclude_from_cloud().exclude_from_history().exclude_from_monitoring().text(text)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn set_hidden(board: &mut Clipboard, text: &str) -> Result<(), arboard::Error> {
    use arboard::SetExtLinux;
    board.set().exclude_from_history().text(text)
}

/// A copy waiting to be cleared: which one it is, and a hash of what it put there.
struct Pending {
    generation: u64,
    fingerprint: blake3::Hash,
}

/// The last copy, while its timer runs. A later copy or a clear takes its place, so an old timer
/// finds nothing of its own here.
static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

/// Notes a copy to clear later and says which it is, or forgets the last one when nothing clears it.
fn arm(pending: &mut Option<Pending>, text: &str, clear_after_seconds: u64) -> Option<u64> {
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    *pending = (clear_after_seconds > 0).then(|| Pending { generation, fingerprint: blake3::hash(text.as_bytes()) });
    pending.as_ref().map(|p| p.generation)
}

/// Takes the waiting copy, or only the one numbered `generation`.
fn take(pending: &mut Option<Pending>, generation: Option<u64>) -> Option<blake3::Hash> {
    pending.take_if(|p| generation.is_none_or(|wanted| p.generation == wanted)).map(|p| p.fingerprint)
}

/// Empties the clipboard only if it still holds what was put there: never something copied since.
fn clear_if_ours(fingerprint: blake3::Hash) {
    let still_ours = with_board(|board| board.get_text()).map(Zeroizing::new).is_ok_and(|now| blake3::hash(now.as_bytes()) == fingerprint);
    if still_ours {
        let _ = with_board(Clipboard::clear);
    }
}

/// Puts text on the clipboard. A sensitive value stays out of history and goes after the timer.
pub fn copy(text: &str, sensitive: bool, clear_after_seconds: u64) -> Result<(), String> {
    with_board(|board| if sensitive { set_hidden(board, text) } else { board.set_text(text) })?;
    let armed = PENDING.lock().map_or(None, |mut pending| arm(&mut pending, text, clear_after_seconds));
    if let Some(generation) = armed {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(clear_after_seconds));
            let due = PENDING.lock().map_or(None, |mut pending| take(&mut pending, Some(generation)));
            if let Some(fingerprint) = due {
                clear_if_ours(fingerprint);
            }
        });
    }
    Ok(())
}

pub fn clear() -> Result<(), String> {
    if let Ok(mut pending) = PENDING.lock() {
        *pending = None;
    }
    with_board(Clipboard::clear)
}

/// For quitting, which ends the timers: clears a waiting copy now. A clipboard that does not
/// answer is given up on, so the app still closes.
pub fn clear_pending_now() {
    let Some(fingerprint) = PENDING.lock().map_or(None, |mut pending| take(&mut pending, None)) else {
        return;
    };
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        clear_if_ours(fingerprint);
        let _ = done.send(());
    });
    let _ = wait.recv_timeout(Duration::from_secs(1));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_copy_waits_to_be_cleared() {
        let mut pending = None;
        let first = arm(&mut pending, "one", 30);
        let second = arm(&mut pending, "two", 30);
        assert!(take(&mut pending, first).is_none(), "an earlier timer has nothing to clear");
        assert_eq!(take(&mut pending, second), Some(blake3::hash(b"two")));
        assert!(take(&mut pending, None).is_none(), "it is cleared once");
    }

    #[test]
    fn quitting_takes_whatever_waits() {
        let mut pending = None;
        arm(&mut pending, "one", 30);
        assert_eq!(take(&mut pending, None), Some(blake3::hash(b"one")));
        arm(&mut pending, "two", 30);
        // Copied with no timer, such as when it is set to never clear: it stays, and so ends the last.
        assert_eq!(arm(&mut pending, "three", 0), None);
        assert!(take(&mut pending, None).is_none());
    }
}

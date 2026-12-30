use std::fs::{File, TryLockError};
use std::time::{Duration, Instant};

// A child starting in another test can inherit a locked descriptor until exec.
pub fn acquire(file: &File) -> Result<(), TryLockError> {
    let deadline = Instant::now() + Duration::from_secs(1);
    let mut result = file.try_lock();
    while matches!(result, Err(TryLockError::WouldBlock)) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        std::thread::sleep(remaining.min(Duration::from_millis(5)));
        if Instant::now() >= deadline {
            break;
        }
        result = file.try_lock();
    }
    result
}

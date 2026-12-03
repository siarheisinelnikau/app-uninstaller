//! Exclusive ownership of a user's live AppUninstaller session.

use anyhow::{Context, Result};
use std::{
    fs::{self, File, TryLockError},
    path::Path,
    sync::Arc,
};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{request_foreground, window_handle};

/// Keep the lock alive while either the desktop or its worker can access application data.
#[derive(Clone, Debug)]
pub struct InstanceGuard {
    _lock: Arc<File>,
    #[cfg(windows)]
    pub(crate) activation: Arc<windows::Activation>,
    #[cfg(windows)]
    pub(crate) profile: Arc<Path>,
}

impl InstanceGuard {
    /// Returns `None` if another process owns the session in this data directory.
    pub fn try_acquire(data: &Path) -> Result<Option<Self>> {
        fs::create_dir_all(data).context("Could not open the application data directory")?;
        let mut options = File::options();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Share reads and writes so contenders reach try_lock, but prevent replacing
            // the lock file while any process still has it open.
            const SHARE_READ_WRITE: u32 = 0x0000_0001 | 0x0000_0002;
            options.share_mode(SHARE_READ_WRITE);
        }
        let lock = options
            .open(data.join("instance.lock"))
            .context("Could not open the application lock")?;
        // Create the signal before attempting ownership so a second launch can
        // queue activation even while the primary is still creating its window.
        #[cfg(windows)]
        let activation = windows::Activation::new(&lock)?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(Self {
                _lock: Arc::new(lock),
                #[cfg(windows)]
                activation: Arc::new(activation),
                #[cfg(windows)]
                profile: Arc::from(data),
            })),
            Err(TryLockError::WouldBlock) => {
                #[cfg(windows)]
                activation.request()?;
                Ok(None)
            }
            Err(TryLockError::Error(error)) => {
                Err(error).context("Could not lock application data")
            }
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn contender_can_signal_before_the_primary_creates_a_window() {
        let directory = tempfile::tempdir().unwrap();
        let primary = InstanceGuard::try_acquire(directory.path())
            .unwrap()
            .unwrap();
        assert!(
            InstanceGuard::try_acquire(directory.path())
                .unwrap()
                .is_none()
        );
        assert!(primary.activation.take_request());
        assert!(!primary.activation.take_request());
        drop(primary);

        let next = InstanceGuard::try_acquire(directory.path())
            .unwrap()
            .unwrap();
        assert!(!next.activation.take_request());
    }
}

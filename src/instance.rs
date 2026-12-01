//! Exclusive ownership of a user's live AppUninstaller session.

use anyhow::{Context, Result};
use std::{
    fs::{self, File, TryLockError},
    path::Path,
    sync::Arc,
};

/// Keep the lock alive while either the desktop or its worker can access application data.
#[derive(Clone, Debug)]
pub struct InstanceGuard {
    _lock: Arc<File>,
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
        match lock.try_lock() {
            Ok(()) => Ok(Some(Self {
                _lock: Arc::new(lock),
            })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => {
                Err(error).context("Could not lock application data")
            }
        }
    }
}

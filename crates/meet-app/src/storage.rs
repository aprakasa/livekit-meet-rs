//! Small files with the choices that outlive the app.

use std::path::{Path, PathBuf};
use std::{fs, io};

/// Where the choice called `name` is kept.
pub fn file(name: &str) -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("livekit-meet").join(name))
}

/// Writes the file, and its folder if need be.
pub fn write(file: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(file, text)
}

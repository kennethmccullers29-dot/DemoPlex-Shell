//! The slideshow of the Pictures folder.

use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS};
use windows::Win32::UI::Shell::FOLDERID_Pictures;

pub fn folder() -> Option<PathBuf> {
    crate::shell::known(&FOLDERID_Pictures)
}

/// Whether a file is only in OneDrive, so that reading it would download it.
pub fn away(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & (FILE_ATTRIBUTE_OFFLINE.0 | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0) != 0
}

/// Photos in `folder` and the folders in it.
/// shortcut: the first 2000, three folders deep, until someone misses a photo.
pub fn list(folder: &Path) -> Vec<PathBuf> {
    fn add(folder: &Path, depth: u32, to: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let (path, Ok(meta)) = (e.path(), e.metadata()) else { continue };
            if to.len() >= 2000 {
                return;
            }
            if meta.is_dir() && depth > 0 {
                add(&path, depth - 1, to);
            }
            let kind = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
            if meta.is_file() && !away(&meta) && ["jpg", "jpeg", "png", "webp", "heic", "bmp"].contains(&kind.as_str()) {
                to.push(path);
            }
        }
    }
    let mut found = Vec::new();
    add(folder, 3, &mut found);
    found
}

/// The first photo after number `after` that `read` can read, going around. Starts with the first if `after` is `None`.
pub fn next<T>(photos: &[PathBuf], after: Option<usize>, read: impl Fn(&Path) -> Option<T>) -> Option<(usize, T)> {
    let n = photos.len();
    let from = after.map_or(0, |a| a + 1);
    // A folder full of broken files must not keep the disk busy.
    (0..n.min(20)).map(|i| (from + i) % n).find_map(|i| Some((i, read(&photos[i])?)))
}

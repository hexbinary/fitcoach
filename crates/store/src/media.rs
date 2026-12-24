//! Images and videos: each file once, named by its checksum (ADR-0007).
//!
//! `media/<first two hex digits>/<sha256>.<ext>` in the data folder. A file
//! is never changed; reading it can check it against its name.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};

use crate::raw::Problem;
use crate::{DataFolder, Verified};

const FOLDER: &str = "media";

/// What went wrong with a media file.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MediaError {
    /// The file system refused.
    #[error("media: {0}")]
    Io(#[from] std::io::Error),
    /// Not a name this store would give a file.
    #[error("media: {0} is not a checksum and extension")]
    Name(String),
    /// It is not in the folder.
    #[error("media: the file {0} is missing")]
    Missing(String),
    /// Its content is not what its name says.
    #[error("media: the file {0} is damaged")]
    Damaged(String),
}

/// A file that was stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    /// Its SHA-256, lowercase hex.
    pub hash: String,
    /// Its size in bytes.
    pub size: u64,
    /// Whether it was already there.
    pub already: bool,
}

/// The media folder of a data folder.
#[derive(Debug, Clone)]
pub struct MediaStore {
    root: PathBuf,
}

impl MediaStore {
    /// The media folder; nothing is created until a file is stored.
    #[must_use]
    pub fn of(folder: &DataFolder) -> Self {
        Self {
            root: folder.path().join(FOLDER),
        }
    }

    /// Copies a file in under its checksum. Storing it again changes
    /// nothing.
    ///
    /// # Errors
    ///
    /// If the file cannot be read, or the extension is not plain lowercase
    /// letters and digits.
    pub fn put(&self, from: &Path, ext: &str) -> Result<Stored, MediaError> {
        if ext.is_empty()
            || !ext
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        {
            return Err(MediaError::Name(format!("an extension {ext:?}")));
        }
        let (hash, size) = checksum_of(from)?;
        let target = self.path(&hash, ext)?;
        if target.exists() {
            return Ok(Stored {
                hash,
                size,
                already: true,
            });
        }
        let dir = target
            .parent()
            .ok_or_else(|| MediaError::Name(hash.clone()))?;
        private_dir(&self.root)?;
        private_dir(dir)?;
        // Copied under another name first, then checked: a file with the
        // final name is always complete.
        let partial = target.with_extension("partial");
        copy_private(from, &partial)?;
        if checksum_of(&partial)?.0 != hash {
            std::fs::remove_file(&partial)?;
            return Err(MediaError::Io(std::io::Error::other(
                "the file changed while it was copied",
            )));
        }
        std::fs::rename(&partial, &target)?;
        Ok(Stored {
            hash,
            size,
            already: false,
        })
    }

    /// Where a file is kept.
    ///
    /// # Errors
    ///
    /// If `hash` is not a lowercase SHA-256.
    pub fn path(&self, hash: &str, ext: &str) -> Result<PathBuf, MediaError> {
        let fine = hash.len() == 64
            && hash
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !fine {
            return Err(MediaError::Name(hash.to_owned()));
        }
        Ok(self.root.join(&hash[..2]).join(format!("{hash}.{ext}")))
    }

    /// Where a file is kept, once its content was checked against its name.
    ///
    /// # Errors
    ///
    /// If it is missing or damaged.
    pub fn checked(&self, hash: &str, ext: &str) -> Result<PathBuf, MediaError> {
        let path = self.path(hash, ext)?;
        if !path.exists() {
            return Err(MediaError::Missing(hash.to_owned()));
        }
        if checksum_of(&path)?.0 != hash {
            return Err(MediaError::Damaged(hash.to_owned()));
        }
        Ok(path)
    }

    /// Every stored file: its checksum and path.
    ///
    /// # Errors
    ///
    /// If the folder cannot be read.
    pub fn files(&self) -> Result<Vec<(String, PathBuf)>, MediaError> {
        let mut files = Vec::new();
        if !self.root.is_dir() {
            return Ok(files);
        }
        for dir in std::fs::read_dir(&self.root)? {
            let dir = dir?.path();
            if !dir.is_dir() {
                continue;
            }
            for file in std::fs::read_dir(&dir)? {
                let path = file?.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if name.ends_with(".partial") {
                    continue;
                }
                if let Some((hash, _)) = name.split_once('.') {
                    files.push((hash.to_owned(), path.clone()));
                }
            }
        }
        files.sort();
        Ok(files)
    }

    /// Checks every file against its name.
    ///
    /// # Errors
    ///
    /// If the folder cannot be read. A damaged file is a problem, not an
    /// error.
    pub fn verify(&self) -> Result<Verified, MediaError> {
        let mut problems = Vec::new();
        let mut contents = 0;
        for (hash, path) in self.files()? {
            contents += 1;
            match checksum_of(&path) {
                Ok((found, _)) if found == hash => {}
                Ok(_) => problems.push(Problem(format!(
                    "media {hash}: its content does not match its name"
                ))),
                Err(err) => problems.push(Problem(format!("media {hash}: {err}"))),
            }
        }
        Ok(Verified { contents, problems })
    }

    /// Copies every file the backup does not have yet into `media` there.
    /// Returns how many were copied.
    ///
    /// # Errors
    ///
    /// If a file cannot be read or written.
    pub fn backup(&self, to: &Path) -> Result<u64, MediaError> {
        let target = Self {
            root: to.join(FOLDER),
        };
        let mut copied = 0;
        for (hash, path) in self.files()? {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default();
            if target.path(&hash, ext)?.exists() {
                continue;
            }
            target.put(&path, ext)?;
            copied += 1;
        }
        Ok(copied)
    }

    /// Deletes a file for good. Nothing happens if it is not there.
    ///
    /// # Errors
    ///
    /// If the file system refuses.
    pub fn remove(&self, hash: &str) -> Result<bool, MediaError> {
        let mut removed = false;
        for (found, path) in self.files()? {
            if found == hash {
                std::fs::remove_file(path)?;
                removed = true;
            }
        }
        Ok(removed)
    }
}

/// A file's SHA-256 in lowercase hex, and its size.
///
/// # Errors
///
/// If it cannot be read.
pub fn checksum_of(path: &Path) -> std::io::Result<(String, u64)> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    let mut size = 0;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        size += read as u64;
    }
    let hash = hasher
        .finalize()
        .iter()
        .fold(String::new(), |mut text, byte| {
            use std::fmt::Write as _;
            let _ = write!(text, "{byte:02x}");
            text
        });
    Ok((hash, size))
}

fn copy_private(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        // Read-only: a program that opens it, such as Preview, cannot save
        // over it.
        options.mode(0o400);
    }
    let mut out = options.open(to)?;
    std::io::copy(&mut std::fs::File::open(from)?, &mut out)?;
    out.flush()?;
    out.sync_all()
}

fn private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, MediaStore, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let folder = DataFolder::at(tmp.path().join("data")).unwrap();
        let file = tmp.path().join("clip.mp4");
        // Not a real video: the store does not look inside.
        std::fs::write(&file, b"generated test bytes").unwrap();
        (tmp, MediaStore::of(&folder), file)
    }

    #[test]
    fn a_file_is_kept_once_under_its_checksum() {
        let (_tmp, media, file) = store();
        let first = media.put(&file, "mp4").unwrap();
        assert!(!first.already);
        assert_eq!(first.size, 20);
        let again = media.put(&file, "mp4").unwrap();
        assert!(again.already);
        assert_eq!(again.hash, first.hash);
        let path = media.path(&first.hash, "mp4").unwrap();
        assert!(path.ends_with(format!("{}/{}.mp4", &first.hash[..2], first.hash)));
        assert_eq!(media.files().unwrap().len(), 1);
        assert_eq!(media.verify().unwrap().problems, []);
    }

    #[test]
    fn damage_is_found_and_a_backup_copies_only_what_is_new() {
        let (tmp, media, file) = store();
        let stored = media.put(&file, "mp4").unwrap();
        let backup = tmp.path().join("backup");
        std::fs::create_dir(&backup).unwrap();
        assert_eq!(media.backup(&backup).unwrap(), 1);
        assert_eq!(media.backup(&backup).unwrap(), 0);
        let path = media.path(&stored.hash, "mp4").unwrap();
        assert!(std::fs::metadata(&path).unwrap().permissions().readonly());
        assert_eq!(media.checked(&stored.hash, "mp4").unwrap(), path);
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(
            media.checked(&stored.hash, "mp4"),
            Err(MediaError::Missing(_))
        ));
        std::fs::write(&path, b"changed").unwrap();
        assert!(matches!(
            media.checked(&stored.hash, "mp4"),
            Err(MediaError::Damaged(_))
        ));
        assert_eq!(media.verify().unwrap().problems.len(), 1);
        assert!(media.remove(&stored.hash).unwrap());
        assert_eq!(media.files().unwrap(), []);
    }

    #[test]
    fn names_that_could_escape_the_folder_are_refused() {
        let (_tmp, media, file) = store();
        assert!(media.path("../../etc", "mp4").is_err());
        assert!(media.put(&file, "../x").is_err());
    }
}

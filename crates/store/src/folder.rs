//! The data folder: one place, private to the user, never in a repository.

use std::io;
use std::path::{Path, PathBuf};

/// Why a data folder was refused or could not be made.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FolderError {
    /// A relative path would mean a different folder in each directory.
    #[error("the data folder must be an absolute path, not {}", .0.display())]
    Relative(PathBuf),
    /// Personal data could be committed and published by accident.
    #[error("the data folder {} is inside the git repository {}", folder.display(), repository.display())]
    InsideRepository {
        /// The folder that was asked for.
        folder: PathBuf,
        /// The repository it is in.
        repository: PathBuf,
    },
    /// Something that is not a folder has that name.
    #[error("{} is not a folder", .0.display())]
    NotAFolder(PathBuf),
    /// The file system refused.
    #[error("the data folder {}: {source}", folder.display())]
    Io {
        /// The folder that was asked for.
        folder: PathBuf,
        /// What the file system said.
        source: io::Error,
    },
}

/// A data folder that has been checked. It may not exist yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataFolder {
    path: PathBuf,
}

impl DataFolder {
    /// Checks `path` without creating or changing anything.
    ///
    /// Symbolic links are followed first, so a link cannot hide that the
    /// folder is really inside a repository.
    ///
    /// # Errors
    ///
    /// If `path` is relative, is not a folder, is inside a git repository,
    /// or cannot be read.
    pub fn at(path: impl Into<PathBuf>) -> Result<Self, FolderError> {
        let path = path.into();
        if !path.is_absolute() {
            return Err(FolderError::Relative(path));
        }
        let real = resolve(&path).map_err(|source| FolderError::Io {
            folder: path.clone(),
            source,
        })?;
        if real.exists() && !real.is_dir() {
            return Err(FolderError::NotAFolder(path));
        }
        // `.git` is a file, not a folder, in worktrees and submodules.
        if let Some(repository) = real.ancestors().find(|dir| dir.join(".git").exists()) {
            return Err(FolderError::InsideRepository {
                folder: path,
                repository: repository.to_path_buf(),
            });
        }
        Ok(Self { path: real })
    }

    /// Where the folder is, with symbolic links followed.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether the folder has been created.
    #[must_use]
    pub fn exists(&self) -> bool {
        self.path.is_dir()
    }

    /// Creates the folder if needed, readable only by the user.
    ///
    /// # Errors
    ///
    /// If the file system refuses.
    pub fn create(&self) -> Result<(), FolderError> {
        private_dir(&self.path).map_err(|source| FolderError::Io {
            folder: self.path.clone(),
            source,
        })
    }
}

/// Follows symbolic links in the part of `path` that exists, and keeps the
/// rest as it is.
fn resolve(path: &Path) -> io::Result<PathBuf> {
    let mut missing = Vec::new();
    let mut existing = path;
    loop {
        // A dangling link exists as a link but has no target: an error, not
        // a folder still to be created.
        match existing.symlink_metadata() {
            Ok(_) => {
                let mut real = existing.canonicalize()?;
                real.extend(missing.iter().rev());
                return Ok(real);
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                // `..` after a missing folder has no certain meaning.
                let (Some(name), Some(parent)) = (existing.file_name(), existing.parent()) else {
                    return Err(err);
                };
                missing.push(name);
                existing = parent;
            }
            Err(err) => return Err(err),
        }
    }
}

fn private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
        builder.mode(0o700).create(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    builder.create(dir)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relative_path_is_refused() {
        assert!(matches!(
            DataFolder::at("data"),
            Err(FolderError::Relative(_))
        ));
    }

    #[test]
    fn checking_creates_nothing_and_create_can_be_repeated() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = DataFolder::at(tmp.path().join("a/b")).unwrap();
        assert!(!folder.exists());
        assert!(!tmp.path().join("a").exists());
        folder.create().unwrap();
        folder.create().unwrap();
        assert!(folder.exists());
    }

    #[test]
    fn a_folder_in_a_repository_is_refused_before_it_exists() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join(".git")).unwrap();
        let err = DataFolder::at(tmp.path().join("deep/data")).unwrap_err();
        assert!(matches!(err, FolderError::InsideRepository { .. }));
    }

    #[test]
    fn a_worktree_counts_as_a_repository() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join(".git"), "gitdir: elsewhere").unwrap();
        let err = DataFolder::at(tmp.path()).unwrap_err();
        assert!(matches!(err, FolderError::InsideRepository { .. }));
    }

    #[test]
    fn a_file_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("file");
        std::fs::write(&file, "").unwrap();
        assert!(matches!(
            DataFolder::at(file),
            Err(FolderError::NotAFolder(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_into_a_repository_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&repo, &link).unwrap();
        let err = DataFolder::at(link.join("data")).unwrap_err();
        assert!(matches!(err, FolderError::InsideRepository { .. }));
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_can_read_it() {
        use std::os::unix::fs::PermissionsExt as _;
        let tmp = tempfile::tempdir().unwrap();
        let folder = DataFolder::at(tmp.path().join("data")).unwrap();
        folder.create().unwrap();
        let mode = folder.path().metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
}

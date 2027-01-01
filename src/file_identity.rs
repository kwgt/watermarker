use std::fs::File;
use std::io;
use std::path::Path;

#[cfg(unix)]
use std::{fs, os::unix::fs::MetadataExt};

#[cfg(unix)]
#[derive(Eq, Hash, PartialEq)]
pub(crate) struct FileIdentity(u64, u64);

#[cfg(unix)]
impl FileIdentity {
    fn from_metadata(metadata: fs::Metadata) -> Self {
        Self(metadata.dev(), metadata.ino())
    }

    pub(crate) fn from_path(path: &Path) -> io::Result<Self> {
        Ok(Self::from_metadata(fs::metadata(path)?))
    }

    pub(crate) fn from_file(file: &File) -> io::Result<Self> {
        Ok(Self::from_metadata(file.metadata()?))
    }
}

#[cfg(not(unix))]
#[derive(Eq, Hash, PartialEq)]
pub(crate) struct FileIdentity(same_file::Handle);

#[cfg(not(unix))]
impl FileIdentity {
    pub(crate) fn from_path(path: &Path) -> io::Result<Self> {
        same_file::Handle::from_path(path).map(Self)
    }

    pub(crate) fn from_file(file: &File) -> io::Result<Self> {
        same_file::Handle::from_file(file.try_clone()?).map(Self)
    }
}

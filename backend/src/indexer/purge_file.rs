//! Verify identity before deletion. Windows deletes by handle; Linux moves the
//! entry to a private directory on the same filesystem and verifies it again.
use std::{fs, io, path::Path};

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Identity {
    volume: u64,
    file: u64,
    created: u64,
    modified: u64,
    size: u64,
    digest: String,
}

type FileKey = (u64, u64);
impl Identity {
    pub(super) fn file_key(&self) -> FileKey {
        (self.volume, self.file)
    }
}

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub(super) enum Probe {
    Missing,
    Protected(&'static str),
    File(Identity),
}

#[cfg(any(windows, target_os = "linux"))]
fn verified_hash(file: &fs::File) -> io::Result<Option<String>> {
    use io::Read;
    let mut reader = io::BufReader::new(file);
    let mut header = [0; 16];
    let mut n = 0;
    while n < header.len() {
        let count = reader.read(&mut header[n..])?;
        if count == 0 {
            break;
        }
        n += count;
    }
    if &header == b"SQLite format 3\0"
        || matches!(header[..4], [0x37, 0x7f, 0x06, 0x82 | 0x83])
        || header.starts_with(&[0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7])
    {
        return Ok(None);
    }
    let mut hash = blake3::Hasher::new();
    hash.update(&header[..n]);
    io::copy(&mut reader, &mut hash)?;
    Ok(Some(hash.finalize().to_hex().to_string()))
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle},
        path::{Component, Prefix},
    };
    use windows_sys::Win32::Storage::FileSystem::*;

    const READ_DATA: u32 = 1;
    const DELETE_ACCESS: u32 = 0x10000;

    fn open(path: &Path, access: u32, sharing: u32) -> io::Result<fs::File> {
        fs::OpenOptions::new()
            .access_mode(access)
            .share_mode(sharing)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
    }

    fn info(file: &fs::File) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info)
    }

    pub(in super::super) fn pin_directory(path: &Path) -> io::Result<Vec<fs::File>> {
        if !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
            || !path.is_absolute()
            || path.components().any(|c| match c {
                Component::Normal(name) => !safe_name(name),
                Component::ParentDir | Component::CurDir => true,
                _ => false,
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Not a local absolute path",
            ));
        }
        let ancestors: Vec<_> = path.ancestors().collect();
        let mut pins = Vec::new();
        for ancestor in ancestors.into_iter().rev() {
            // Deny writes/rename of these directory objects while validating descendants.
            let handle = open(ancestor, FILE_READ_ATTRIBUTES, FILE_SHARE_READ)?;
            let attrs = info(&handle)?.dwFileAttributes;
            if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 || attrs & FILE_ATTRIBUTE_DIRECTORY == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Redirected or non-directory parent",
                ));
            }
            pins.push(handle);
        }
        Ok(pins)
    }

    pub(in super::super) struct Pinned {
        file: fs::File,
        _parents: Vec<fs::File>,
    }

    fn safe_name(name: &std::ffi::OsStr) -> bool {
        name.to_str()
            .is_some_and(|s| !s.is_empty() && !s.ends_with(['.', ' ']) && !s.contains(':'))
    }

    fn final_path(file: &fs::File) -> io::Result<std::path::PathBuf> {
        let mut buf = vec![0u16; 32768];
        let n = unsafe {
            GetFinalPathNameByHandleW(
                file.as_raw_handle(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                FILE_NAME_NORMALIZED,
            )
        } as usize;
        if n == 0 {
            return Err(io::Error::last_os_error());
        }
        if n >= buf.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "File path is too long",
            ));
        }
        Ok(std::path::PathBuf::from(std::ffi::OsString::from_wide(
            &buf[..n],
        )))
    }

    fn wide(high: u32, low: u32) -> u64 {
        (u64::from(high) << 32) | u64::from(low)
    }

    pub(in super::super) fn reference_id(path: &Path) -> io::Result<Option<FileKey>> {
        if !path.file_name().is_some_and(safe_name) {
            return Ok(None);
        }
        let _parents = match pin_directory(path.parent().unwrap_or(path)) {
            Ok(pins) => pins,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::InvalidInput
                ) =>
            {
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        let file = match open(
            path,
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        ) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let stat = info(&file)?;
        Ok(
            (stat.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY)
                == 0)
                .then(|| {
                    (
                        u64::from(stat.dwVolumeSerialNumber),
                        wide(stat.nFileIndexHigh, stat.nFileIndexLow),
                    )
                }),
        )
    }

    fn inspect(path: &Path, deleting: bool) -> io::Result<(Probe, Option<Pinned>)> {
        if !path.file_name().is_some_and(safe_name) {
            return Ok((Probe::Protected("Unsafe filename"), None));
        }
        let parents = match pin_directory(path.parent().unwrap_or(path)) {
            Ok(pins) => pins,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((Probe::Missing, None)),
            Err(e) if e.kind() == io::ErrorKind::InvalidInput => {
                return Ok((Probe::Protected("Redirected or unsupported path"), None));
            }
            Err(e) => return Err(e),
        };
        let file = match open(
            path,
            READ_DATA | FILE_READ_ATTRIBUTES | if deleting { DELETE_ACCESS } else { 0 },
            if deleting {
                0
            } else {
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
            },
        ) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((Probe::Missing, None)),
            Err(e) => return Err(e),
        };
        let stat = info(&file)?;
        if stat.dwFileAttributes
            & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_DEVICE)
            != 0
            || stat.nNumberOfLinks != 1
            || unsafe { GetFileType(file.as_raw_handle()) } != FILE_TYPE_DISK
        {
            return Ok((
                Probe::Protected("Redirect, directory, device or hard link"),
                None,
            ));
        }
        use crate::indexer::{local_path, path_key};
        if path_key(&local_path(path)) != path_key(&local_path(&final_path(&file)?)) {
            return Ok((
                Probe::Protected("Path alias does not identify a trusted location"),
                None,
            ));
        }
        let Some(digest) = verified_hash(&file)? else {
            return Ok((Probe::Protected("SQLite database or recovery file"), None));
        };
        let identity = Identity {
            volume: u64::from(stat.dwVolumeSerialNumber),
            file: wide(stat.nFileIndexHigh, stat.nFileIndexLow),
            created: wide(
                stat.ftCreationTime.dwHighDateTime,
                stat.ftCreationTime.dwLowDateTime,
            ),
            modified: wide(
                stat.ftLastWriteTime.dwHighDateTime,
                stat.ftLastWriteTime.dwLowDateTime,
            ),
            size: wide(stat.nFileSizeHigh, stat.nFileSizeLow),
            digest,
        };
        Ok((
            Probe::File(identity),
            Some(Pinned {
                file,
                _parents: parents,
            }),
        ))
    }

    pub(in super::super) fn probe(path: &Path) -> io::Result<Probe> {
        Ok(inspect(path, false)?.0)
    }

    pub(in super::super) fn pin_for_delete(path: &Path, expected: &Identity) -> io::Result<Pinned> {
        match inspect(path, true)? {
            (Probe::File(current), Some(file)) if &current == expected => Ok(file),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "File changed; request another preview",
            )),
        }
    }

    impl Pinned {
        pub(in super::super) fn unlink(self, path: &Path) -> io::Result<()> {
            let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
            if unsafe {
                SetFileInformationByHandle(
                    self.file.as_raw_handle(),
                    FileDispositionInfo,
                    (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                    size_of::<FILE_DISPOSITION_INFO>() as u32,
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            let Pinned { file, _parents } = self;
            drop(file);
            match fs::symlink_metadata(path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e),
                Ok(_) => Err(io::Error::other(
                    "The file name is still present after unlink",
                )),
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[path = "purge_linux.rs"]
mod platform;

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    use super::*;
    pub(in super::super) struct Pinned;
    impl Pinned {
        pub(in super::super) fn unlink(self, _: &Path) -> io::Result<()> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }
    pub(in super::super) fn pin_directory(_: &Path) -> io::Result<Vec<fs::File>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    pub(in super::super) fn pin_for_delete(_: &Path, _: &Identity) -> io::Result<Pinned> {
        Err(io::ErrorKind::Unsupported.into())
    }
    pub(in super::super) fn reference_id(_: &Path) -> io::Result<Option<FileKey>> {
        Ok(None)
    }
    pub(in super::super) fn probe(_: &Path) -> io::Result<Probe> {
        Ok(Probe::Protected(
            "Safe file deletion is unavailable on this host",
        ))
    }
}

pub(super) use platform::{pin_directory, pin_for_delete, probe, reference_id};

pub(super) fn verified_digest(identity: &Identity, checksum: &str) -> bool {
    !checksum.is_empty() && identity.digest == checksum
}

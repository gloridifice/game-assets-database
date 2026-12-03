use super::*;
use rustix::{
    fd::{AsRawFd, OwnedFd},
    fs::{self as at, AtFlags, Mode, OFlags, RenameFlags},
    io::Errno,
};
use std::{
    ffi::OsStr,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::Component,
};

const DIR: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);
const ENTRY: OFlags = OFlags::PATH.union(OFlags::NOFOLLOW).union(OFlags::CLOEXEC);

pub(in super::super) fn pin_directory(path: &Path) -> io::Result<Vec<fs::File>> {
    let mut parts = path.components();
    if parts.next() != Some(Component::RootDir) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut dirs = vec![at::open("/", DIR, Mode::empty())?.into()];
    for component in parts {
        let Component::Normal(name) = component else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        let next = at::openat(dirs.last().unwrap(), name, DIR, Mode::empty()).map_err(|e| {
            if matches!(e, Errno::LOOP | Errno::NOTDIR) {
                io::Error::from(io::ErrorKind::InvalidInput)
            } else {
                e.into()
            }
        })?;
        dirs.push(next.into());
    }
    Ok(dirs)
}

fn key(meta: &fs::Metadata) -> FileKey {
    (meta.dev(), meta.ino())
}

pub(in super::super) fn reference_id(path: &Path) -> io::Result<Option<FileKey>> {
    // Surviving records may name aliases (including bind mounts); follow them here,
    // unlike deletion candidates, so they can protect the underlying inode.
    match fs::metadata(path) {
        Ok(meta) => Ok(meta.is_file().then(|| key(&meta))),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) || e.raw_os_error() == Some(Errno::LOOP.raw_os_error()) =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

fn stamp(sec: i64, ns: i64) -> u64 {
    (sec as u64)
        .wrapping_mul(1_000_000_000)
        .wrapping_add(ns as u64)
}

fn identity(handle: &fs::File) -> io::Result<Probe> {
    let before = handle.metadata()?;
    if !before.is_file() || before.nlink() != 1 {
        return Ok(Probe::Protected("Redirect, directory, device or hard link"));
    }
    // Reopen the O_PATH handle, not the original name. Never open a substituted
    // device/FIFO or follow a substituted symlink for reading.
    let file = fs::File::open(format!("/proc/self/fd/{}", handle.as_raw_fd()))?;
    let Some(digest) = verified_hash(&file)? else {
        return Ok(Probe::Protected("SQLite database or recovery file"));
    };
    let after = handle.metadata()?;
    let stamps = |m: &fs::Metadata| {
        (
            stamp(m.ctime(), m.ctime_nsec()),
            stamp(m.mtime(), m.mtime_nsec()),
            m.len(),
            m.nlink(),
        )
    };
    let (created, modified, size, _) = stamps(&after);
    if stamps(&before) != stamps(&after) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "File changed while verifying its contents",
        ));
    }
    Ok(Probe::File(Identity {
        volume: after.dev(),
        file: after.ino(),
        created,
        modified,
        size,
        digest,
    }))
}

fn supported(parent: &fs::File) -> io::Result<bool> {
    // Local filesystems with private POSIX directories and RENAME_NOREPLACE.
    // In particular, do not delete via WSL's Windows mounts or network shares.
    Ok(matches!(
        at::fstatfs(parent)?.f_type as u32,
        0xef53 | 0x58465342 | 0x9123683e | 0x01021994 // ext-family, XFS, Btrfs, tmpfs
    ))
}

fn quarantine(name: &OsStr) -> String {
    format!(
        ".asset-atlas-purge-{}",
        &blake3::hash(name.as_bytes()).to_hex()[..32]
    )
}

fn inspect(path: &Path) -> io::Result<(Probe, Option<Pinned>)> {
    let Some((parent, name)) = path.parent().zip(path.file_name()) else {
        return Ok((Probe::Protected("Unsafe filename"), None));
    };
    let dirs = match pin_directory(parent) {
        Ok(dirs) => dirs,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((Probe::Missing, None)),
        Err(e) if e.kind() == io::ErrorKind::InvalidInput => {
            return Ok((Probe::Protected("Redirected or unsupported path"), None));
        }
        Err(e) => return Err(e),
    };
    let parent = dirs.into_iter().last().unwrap();
    if !supported(&parent)? {
        return Ok((
            Probe::Protected("Safe file deletion is unavailable on this filesystem"),
            None,
        ));
    }
    let recovery = quarantine(name);
    match at::statat(&parent, recovery.as_str(), AtFlags::SYMLINK_NOFOLLOW) {
        Ok(_) => {
            return Err(io::Error::other(format!(
                "Inspect and resolve pending purge directory {}",
                path.with_file_name(recovery).display()
            )));
        }
        Err(Errno::NOENT) => (),
        Err(e) => return Err(e.into()),
    }
    let file = match at::openat(&parent, name, ENTRY, Mode::empty()) {
        Ok(file) => fs::File::from(file),
        Err(Errno::NOENT) => return Ok((Probe::Missing, None)),
        Err(e) => return Err(e.into()),
    };
    let probe = identity(&file)?;
    let pinned = match &probe {
        Probe::File(expected) => Some(Pinned {
            _file: file,
            parent,
            expected: expected.clone(),
        }),
        _ => None,
    };
    Ok((probe, pinned))
}

pub(in super::super) struct Pinned {
    _file: fs::File, // Prevent inode reuse until the moved entry is verified.
    parent: fs::File,
    expected: Identity,
}

pub(in super::super) fn probe(path: &Path) -> io::Result<Probe> {
    Ok(inspect(path)?.0)
}

pub(in super::super) fn pin_for_delete(path: &Path, expected: &Identity) -> io::Result<Pinned> {
    match inspect(path)? {
        (Probe::File(current), Some(file)) if &current == expected => Ok(file),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "File changed; request another preview",
        )),
    }
}

impl Pinned {
    pub(in super::super) fn unlink(self, path: &Path) -> io::Result<()> {
        let name = path.file_name().unwrap();
        let moved = quarantine(name);
        let dirs = pin_directory(path.parent().unwrap())?;
        if key(&dirs.last().unwrap().metadata()?) != key(&self.parent.metadata()?) {
            return Err(io::Error::other("Parent directory changed"));
        }
        let dir = moved.as_str();
        at::mkdirat(&self.parent, dir, Mode::RWXU)?;
        let result = (|| -> io::Result<()> {
            let dest = fs::File::from(at::openat(&self.parent, dir, DIR, Mode::empty())?);
            let meta = dest.metadata()?;
            if meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o777 != 0o700 {
                return Err(io::Error::other("Purge directory is not private"));
            }
            at::renameat_with(&self.parent, name, &dest, name, RenameFlags::NOREPLACE)?;
            let remove = (|| -> io::Result<()> {
                let fd: OwnedFd = at::openat(&dest, name, ENTRY, Mode::empty())?;
                if let Probe::File(mut actual) = identity(&fd.into())? {
                    actual.created = self.expected.created; // rename updates ctime, not inode or contents
                    if actual == self.expected {
                        at::unlinkat(&dest, name, AtFlags::empty())?;
                        return Ok(());
                    }
                }
                Err(io::Error::other("File changed during the purge"))
            })();
            if let Err(error) = remove {
                // Restore an unapproved entry without overwriting anything recreated at
                // its old name. If that fails, leave it intact for manual recovery.
                at::renameat_with(&dest, name, &self.parent, name, RenameFlags::NOREPLACE)
                    .map_err(|e| {
                        io::Error::other(format!(
                            "{error}; restore manually from {}: {e}",
                            path.with_file_name(&moved).display()
                        ))
                    })?;
                return Err(error);
            }
            Ok(())
        })();
        // Never recursively remove the quarantine, even on an error path.
        let cleanup = at::unlinkat(&self.parent, dir, AtFlags::REMOVEDIR);
        result?;
        Ok(cleanup?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacement_after_pinning_is_not_unlinked() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let original = dir.path().join("source.obj");
        let saved = dir.path().join("original.obj");
        fs::write(&original, b"registered")?;
        let Probe::File(expected) = probe(&original)? else {
            panic!("expected a local registered file");
        };
        let pinned = pin_for_delete(&original, &expected)?;
        fs::rename(&original, &saved)?;
        std::os::unix::fs::symlink(&saved, &original)?;
        assert!(pinned.unlink(&original).is_err());
        assert_eq!(fs::read_link(&original)?, saved);
        assert_eq!(fs::read(saved)?, b"registered");
        assert_eq!(fs::read_dir(dir.path())?.count(), 2);
        Ok(())
    }
}

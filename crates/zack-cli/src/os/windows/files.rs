//! Files below the handle of their folder. Every name is one entry, and no link is followed.
use super::security::Descriptor;
use std::{
    ffi::OsStr,
    fs::File,
    io,
    mem::offset_of,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle},
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr::{null, null_mut},
    time::Duration,
};
use windows_sys::{
    Wdk::{
        Foundation::OBJECT_ATTRIBUTES,
        Storage::FileSystem::{
            FILE_CREATE, FILE_DIRECTORY_FILE, FILE_DISPOSITION_DELETE,
            FILE_DISPOSITION_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_POSIX_SEMANTICS,
            FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_IF, FILE_OPEN_REPARSE_POINT,
            FILE_RENAME_POSIX_SEMANTICS, FILE_RENAME_REPLACE_IF_EXISTS,
            FILE_SYNCHRONOUS_IO_NONALERT, FileDispositionInformation, FileDispositionInformationEx,
            FileRenameInformation, FileRenameInformationEx, NtCreateFile, NtSetInformationFile,
        },
    },
    Win32::{
        Foundation::{OBJ_CASE_INSENSITIVE, RtlNtStatusToDosError, UNICODE_STRING},
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_NORMAL, FILE_BASIC_INFO,
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
            FILE_RENAME_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileBasicInfo,
            GetFileInformationByHandle, GetFileInformationByHandleEx, SYNCHRONIZE,
        },
        System::IO::IO_STATUS_BLOCK,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Any,
    File,
    Folder,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Make {
    /// It has to be there.
    No,
    IfMissing,
    /// It must not be there.
    New,
}

/// One entry of a folder, never a path and never a second stream of a file. This is what keeps
/// every call inside its handle. A name that other programs could not open is none either.
pub fn entry_name(name: &OsStr) -> io::Result<Vec<u16>> {
    let wide: Vec<u16> = name.encode_wide().collect();
    let odd = |c: &u16| *c < 32 || u8::try_from(*c).is_ok_and(|c| br#"<>:"/\|?*"#.contains(&c));
    let end = wide.last().is_none_or(|c| b". ".map(u16::from).contains(c));
    let stem = name.to_string_lossy().to_ascii_uppercase();
    let stem = stem.split('.').next().unwrap_or_default().trim_end();
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&stem)
        || ["COM", "LPT"].iter().any(|port| {
            let number = stem
                .strip_prefix(port)
                .map(|n| n.chars().collect::<Vec<_>>());
            number.is_some_and(|n| matches!(n[..], ['1'..='9' | '¹' | '²' | '³']))
        });
    if end || device || wide.iter().any(odd) || wide.len() > 255 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a name that this system can have",
        ));
    }
    Ok(wide)
}
fn done(status: i32) -> io::Result<()> {
    if status >= 0 {
        return Ok(());
    }
    // SAFETY: this only looks a number up.
    let error = unsafe { RtlNtStatusToDosError(status) };
    Err(io::Error::from_raw_os_error(error as i32))
}
/// `private`: what is made is for this user only. Everything else gets the rights of its folder.
pub fn open_in(
    folder: &File,
    name: &OsStr,
    access: u32,
    make: Make,
    kind: Kind,
    private: bool,
) -> io::Result<File> {
    let mut name = entry_name(name)?;
    let bytes = (name.len() * 2) as u16;
    let name = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: name.as_mut_ptr(),
    };
    let rights = match (private && make != Make::No, kind) {
        (false, _) => None,
        (true, Kind::Folder) => Some(Descriptor::private_folder()?),
        (true, _) => Some(Descriptor::private_file()?),
    };
    let place = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: folder.as_raw_handle(),
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE,
        SecurityDescriptor: rights
            .as_ref()
            .map_or(null(), |r| r.as_ptr().cast_const().cast()),
        SecurityQualityOfService: null(),
    };
    let make = match make {
        Make::No => FILE_OPEN,
        Make::IfMissing => FILE_OPEN_IF,
        Make::New => FILE_CREATE,
    };
    let kind = match kind {
        Kind::Any => 0,
        Kind::File => FILE_NON_DIRECTORY_FILE,
        Kind::Folder => FILE_DIRECTORY_FILE,
    };
    let (mut handle, mut state) = (null_mut(), IO_STATUS_BLOCK::default());
    // SAFETY: the name, the rights and the handle of the folder live until the call is over.
    done(unsafe {
        NtCreateFile(
            &mut handle,
            access | SYNCHRONIZE,
            &place,
            &mut state,
            null(),
            FILE_ATTRIBUTE_NORMAL,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            make,
            kind | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            null(),
            0,
        )
    })?;
    // SAFETY: a new handle that nothing else owns.
    Ok(unsafe { File::from_raw_handle(handle) })
}
/// A scanner or an indexer opens a new file for a moment, and then nobody else can move it.
pub fn patiently<T>(mut act: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    const REFUSED: i32 = 5;
    const SHARED: i32 = 32;
    for _ in 0..75 {
        match act() {
            Err(e) if matches!(e.raw_os_error(), Some(REFUSED | SHARED)) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            done => return done,
        }
    }
    act()
}
/// Gives an open file another name in its folder. Whatever has that name goes, also while somebody
/// reads it. The handle may delete.
pub fn rename(file: &File, to: &OsStr) -> io::Result<()> {
    rename_as(file, to, FILE_RENAME_REPLACE_IF_EXISTS)
}
/// The same, but only if nothing has that name.
pub fn rename_new(file: &File, to: &OsStr) -> io::Result<()> {
    rename_as(file, to, 0)
}
fn rename_as(file: &File, to: &OsStr, replace: u32) -> io::Result<()> {
    let name = entry_name(to)?;
    let start = offset_of!(FILE_RENAME_INFO, FileName);
    let len = start + name.len() * 2;
    // Aligned like the pointer in it, and never shorter than the whole form.
    let mut form = vec![0_u64; len.max(size_of::<FILE_RENAME_INFO>()).div_ceil(8)];
    let at = form.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: the form has room for its head and the name behind it. Without a folder in it the
    // file stays in its own.
    unsafe {
        (*at).FileNameLength = (name.len() * 2) as u32;
        let to = at.cast::<u8>().add(start).cast::<u16>();
        to.copy_from_nonoverlapping(name.as_ptr(), name.len());
    }
    let size = size_of_val(form.as_slice()) as u32;
    let set = |class, flags| {
        let mut state = IO_STATUS_BLOCK::default();
        // SAFETY: the form is as above, the handle is open, and the size is that of the form.
        done(unsafe {
            (*at).Anonymous.Flags = flags;
            NtSetInformationFile(
                file.as_raw_handle(),
                &mut state,
                at.cast_const().cast(),
                size,
                class,
            )
        })
    };
    // A file system that does not know the first kind reads any flag as "replace".
    set(
        FileRenameInformationEx,
        replace | FILE_RENAME_POSIX_SEMANTICS,
    )
    .or_else(|e| match unknown(&e) {
        true => set(FileRenameInformation, replace),
        false => Err(e),
    })
}
/// What a file system says to a question that it does not know.
fn unknown(error: &io::Error) -> bool {
    const FUNCTION: i32 = 1;
    const SUPPORTED: i32 = 50;
    const PARAMETER: i32 = 87;
    matches!(error.raw_os_error(), Some(FUNCTION | SUPPORTED | PARAMETER))
}
/// Removes the entry of an open file, link or empty folder. Its name is free at once, also while
/// somebody else has it open. The handle may delete.
pub fn remove(file: &File) -> io::Result<()> {
    let set = |class, how: &[u8]| {
        let mut state = IO_STATUS_BLOCK::default();
        // SAFETY: the handle is open, and the size is that of the bytes.
        done(unsafe {
            NtSetInformationFile(
                file.as_raw_handle(),
                &mut state,
                how.as_ptr().cast(),
                how.len() as u32,
                class,
            )
        })
    };
    let how = FILE_DISPOSITION_DELETE
        | FILE_DISPOSITION_POSIX_SEMANTICS
        | FILE_DISPOSITION_IGNORE_READONLY_ATTRIBUTE;
    set(FileDispositionInformationEx, &how.to_ne_bytes()).or_else(|e| match unknown(&e) {
        true => set(FileDispositionInformation, &[1]),
        false => Err(e),
    })
}
/// The disk and the file on it. Another file has another one, also under the same name.
pub fn identity(file: &File) -> io::Result<(u64, u64)> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open, and `info` is where the answer goes.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let number = u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow);
    Ok((info.dwVolumeSerialNumber.into(), number))
}
/// Whether this is a folder, and what changes with every change of it, also with one that nobody wants seen: the file on
/// the disk, its size and its times.
pub fn stamp(path: &Path) -> io::Result<(bool, String)> {
    use std::os::windows::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let mut basic = FILE_BASIC_INFO::default();
    let size = size_of::<FILE_BASIC_INFO>() as u32;
    // SAFETY: the handle is open, and `basic` is where the answer of this size goes.
    let known = unsafe {
        let into = (&raw mut basic).cast();
        GetFileInformationByHandleEx(file.as_raw_handle(), FileBasicInfo, into, size)
    };
    if known == 0 {
        return Err(io::Error::last_os_error());
    }
    let meta = file.metadata()?;
    let times = (basic.LastWriteTime, basic.ChangeTime);
    let stamp = format!("{:?}", (identity(&file)?, meta.len(), times));
    Ok((meta.is_dir(), stamp))
}
/// Where a path leads behind all links, in the form that people and other programs know.
pub fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    let full = std::fs::canonicalize(path)?;
    let mut parts = full.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return Ok(full);
    };
    let mut plain = match prefix.kind() {
        Prefix::VerbatimDisk(disk) => format!("{}:", char::from(disk)).into(),
        Prefix::VerbatimUNC(server, share) => {
            let mut plain = std::ffi::OsString::from(r"\\");
            plain.push(server);
            plain.push(r"\");
            plain.push(share);
            plain
        }
        _ => return Ok(full),
    };
    for part in parts {
        match part {
            Component::RootDir => plain.push(r"\"),
            // Only the long form can have such a name.
            Component::Normal(name) if entry_name(name).is_err() => return Ok(full),
            Component::Normal(name) => {
                if !plain.to_string_lossy().ends_with('\\') {
                    plain.push(r"\");
                }
                plain.push(name);
            }
            _ => return Ok(full),
        }
    }
    Ok(plain.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::door::{Ours, dir::Dir, own, take};
    use std::{fs, os::windows::fs::OpenOptionsExt, thread};
    /// A scanner lets others read, and nobody can move or remove the file until it is done.
    #[test]
    fn a_file_that_somebody_reads_for_a_second_is_waited_for() {
        let dir = std::env::temp_dir().join(format!("zack-held-{}", zack_proto::Id::new_v4()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("a.txt");
        fs::write(&file, "old").unwrap();
        let hold = || {
            let mut open = fs::OpenOptions::new();
            let held = open.read(true).share_mode(FILE_SHARE_READ).open(&file);
            let held = held.unwrap();
            assert!(fs::remove_file(&file).is_err());
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(1));
                drop(held);
            })
        };
        let scanner = hold();
        own::write(&Dir::open(&dir).unwrap(), "a.txt", b"new").unwrap();
        scanner.join().unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        let scanner = hold();
        assert!(take(&file, Ours::File(&|bytes| bytes == b"new")).unwrap());
        scanner.join().unwrap();
        assert!(!file.exists());
        fs::remove_dir(&dir).unwrap();
    }
}

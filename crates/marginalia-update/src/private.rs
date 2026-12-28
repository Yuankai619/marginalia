//! Folders only this user can write to. What is verified in one stays as it was until it runs.

use std::{io, path::Path};

/// Makes a new folder nobody else can enter; fails when there is anything at `path` already.
pub fn create(path: &Path) -> io::Result<()> {
    imp::create(path)
}

/// Whether `path` is a real folder of this user's that nobody else can change, or put another one in the place of.
pub fn is_private(path: &Path) -> io::Result<bool> {
    imp::is_private(path)
}

#[cfg(unix)]
mod imp {
    use std::{
        fs, io,
        os::unix::fs::{DirBuilderExt as _, MetadataExt as _},
        path::Path,
    };

    pub fn create(path: &Path) -> io::Result<()> {
        fs::DirBuilder::new().mode(0o700).create(path)
    }

    pub fn is_private(path: &Path) -> io::Result<bool> {
        let own = fs::symlink_metadata(path)?;
        let (user, group) = (rustix::process::geteuid().as_raw(), rustix::process::getegid().as_raw());
        if !own.is_dir() || own.uid() != user || own.mode() & 0o077 != 0 {
            return Ok(false);
        }
        for folder in path.canonicalize()?.ancestors().skip(1) {
            let above = fs::symlink_metadata(folder)?;
            // Where many Linux systems give each user a group of their own, `umask 0002` is the usual setting.
            let own_group = above.uid() == user && above.gid() == group && group == user;
            let others = if own_group { 0o002 } else { 0o022 };
            let sticky = above.mode() & 0o1000 != 0;
            if ![0, user].contains(&above.uid()) || (above.mode() & others != 0 && !sticky) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

#[cfg(windows)]
mod imp {
    use std::{
        ffi::OsStr, fs, io, os::windows::ffi::OsStrExt as _, os::windows::fs::MetadataExt as _, path::Path, ptr,
    };

    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::{
            Authorization::{
                ConvertSecurityDescriptorToStringSecurityDescriptorW,
                ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SDDL_REVISION_1,
                SE_FILE_OBJECT,
            },
            DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        },
        Storage::FileSystem::{CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT},
    };

    /// The owner, the system and administrators; nothing is inherited from the folder above.
    const RULES: &str = "D:P(A;OICI;FA;;;OW)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain([0]).collect()
    }

    pub fn create(path: &Path) -> io::Result<()> {
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: every pointer is valid for its call; the descriptor is freed once.
        unsafe {
            let rules = wide(OsStr::new(RULES));
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                rules.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                ptr::null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            let made = CreateDirectoryW(wide(path.as_os_str()).as_ptr(), &attributes);
            let error = io::Error::last_os_error();
            LocalFree(descriptor);
            if made == 0 { Err(error) } else { Ok(()) }
        }
    }

    pub fn is_private(path: &Path) -> io::Result<bool> {
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Ok(false);
        }
        let rules = rules(path)?;
        // `D:PAI(A;OICI;FA;;;OW)…`: protected from inheritance, and every entry for one of the three above.
        let known = |entry: &str| ["OW", "SY", "BA"].iter().any(|who| entry.ends_with(&format!(";;;{who}")));
        let (head, entries) = rules.split_once('(').unwrap_or((&rules, ""));
        Ok(head.starts_with("D:P") && !entries.is_empty() && entries.trim_end_matches(')').split(")(").all(known))
    }

    fn rules(path: &Path) -> io::Result<String> {
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: every pointer is valid for its call; both results are freed once.
        unsafe {
            let status = GetNamedSecurityInfoW(
                wide(path.as_os_str()).as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                &mut descriptor,
            );
            if status != 0 {
                return Err(io::Error::from_raw_os_error(status as i32));
            }
            let (mut text, mut length) = (ptr::null_mut(), 0);
            let made = ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &mut text,
                &mut length,
            );
            let error = io::Error::last_os_error();
            LocalFree(descriptor);
            if made == 0 {
                return Err(error);
            }
            let rules = String::from_utf16_lossy(std::slice::from_raw_parts(text, length as usize));
            LocalFree(text.cast());
            Ok(rules.trim_end_matches('\0').to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_folder_is_private_and_a_shared_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        create(&own).unwrap();
        assert!(is_private(&own).unwrap());
        assert!(create(&own).is_err(), "never takes over what is there");
        #[cfg(unix)]
        {
            use std::{fs, os::unix::fs::PermissionsExt as _};
            fs::set_permissions(&own, fs::Permissions::from_mode(0o770)).unwrap();
            assert!(!is_private(&own).unwrap());
            fs::set_permissions(&own, fs::Permissions::from_mode(0o700)).unwrap();
            std::os::unix::fs::symlink(&own, dir.path().join("link")).unwrap();
            assert!(!is_private(&dir.path().join("link")).unwrap());
            // Someone who can write above it can put another folder in its place.
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o777)).unwrap();
            assert!(!is_private(&own).unwrap());
        }
        #[cfg(windows)]
        {
            let shared = dir.path().join("shared");
            std::fs::create_dir(&shared).unwrap();
            let mut icacls = std::process::Command::new("icacls");
            assert!(icacls.arg(&shared).args(["/grant", "*S-1-1-0:(OI)(CI)M"]).status().unwrap().success());
            assert!(!is_private(&shared).unwrap());
        }
    }
}

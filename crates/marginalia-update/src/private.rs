//! Folders only this user can write to. What is verified in one stays as it was until it runs.
//!
//! The folders above count too: who can rename one of them can put another in its place. Administrators always can.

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
        collections::HashSet,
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
        if !own.is_dir() || own.uid() != user || own.mode() & 0o077 != 0 || super::acl::lets_others_write(path, user)? {
            return Ok(false);
        }
        // A link can be replaced in its own parent, which canonicalize would skip.
        // Follow each target as well, including a link pointing to another link.
        let mut parent = std::path::absolute(path)?;
        parent.pop();
        let mut paths = vec![parent];
        let mut seen = HashSet::new();
        while let Some(path) = paths.pop() {
            for folder in path.ancestors() {
                if !seen.insert(folder.to_owned()) {
                    break;
                }
                let above = fs::symlink_metadata(folder)?;
                if ![0, user].contains(&above.uid()) {
                    return Ok(false);
                }
                if above.is_symlink() {
                    paths.push(folder.parent().unwrap().join(fs::read_link(folder)?));
                    continue;
                }
                // In a sticky folder, such as `/tmp`, nobody can replace what belongs to someone else.
                if above.mode() & 0o1000 != 0 {
                    continue;
                }
                // Where many Linux systems give each user a group of their own, `umask 0002` is the usual setting.
                let own_group = above.uid() == user && above.gid() == group && group == user;
                let group_writes = above.mode() & 0o020 != 0 && !(own_group && super::acl::only_member(user, group));
                if above.mode() & 0o002 != 0 || group_writes || super::acl::lets_others_write(folder, user)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

/// What the permission bits do not say.
#[cfg(target_os = "linux")]
mod acl {
    use std::{fs, io, path::Path};

    /// Whether nobody else is in this user's own group, by the files of this computer: accounts that only a directory
    /// service knows are not seen. A group these files do not have does not count as one's own.
    pub fn only_member(user: u32, group: u32) -> bool {
        let read = |file: &str| fs::read_to_string(file).unwrap_or_default();
        alone(&read("/etc/passwd"), &read("/etc/group"), user, group)
    }

    pub(super) fn alone(users: &str, groups: &str, user: u32, group: u32) -> bool {
        let fields = |line: &str| -> Vec<String> { line.split(':').map(str::to_owned).collect() };
        let is = |field: Option<&String>, id: u32| field.is_some_and(|field| *field == id.to_string());
        let users: Vec<_> = users.lines().map(fields).collect();
        let name = users.iter().find(|entry| is(entry.get(2), user)).map(|entry| entry[0].as_str());
        let mut entries = groups.lines().map(fields).filter(|entry| is(entry.get(2), group)).peekable();
        entries.peek().is_some()
            && entries.all(|entry| {
                let members = entry.get(3).map_or("", String::as_str).split(',');
                members.filter(|member| !member.is_empty()).all(|member| Some(member) == name)
            })
            && users.iter().all(|entry| !is(entry.get(3), group) || is(entry.get(2), user))
    }

    /// Whether an entry for a certain user or group lets them write. `system.posix_acl_access`: a version, then per
    /// entry its tag, permissions and id.
    pub fn lets_others_write(folder: &Path, user: u32) -> io::Result<bool> {
        use rustix::io::Errno;
        const USER: u16 = 0x02;
        const GROUP: u16 = 0x08;
        const MASK: u16 = 0x10;
        let mut buffer = vec![0; 64 * 1024];
        let list = match rustix::fs::getxattr(folder, "system.posix_acl_access", &mut buffer[..]) {
            Ok(size) => &buffer[..size],
            Err(Errno::NODATA | Errno::OPNOTSUPP) => return Ok(false),
            Err(error) => return Err(error.into()),
        };
        let entries = list.get(4..).unwrap_or_default().as_chunks::<8>().0.iter().map(|entry| {
            let number = |at: usize| u16::from_le_bytes([entry[at], entry[at + 1]]);
            (number(0), number(2), u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]))
        });
        let mask = entries.clone().find(|(tag, ..)| *tag == MASK).map_or(7, |(_, allowed, _)| allowed);
        Ok(entries.into_iter().any(|(tag, allowed, id)| {
            allowed & mask & 2 != 0 && (tag == GROUP || (tag == USER && ![0, user].contains(&id)))
        }))
    }
}

#[cfg(target_os = "macos")]
mod acl {
    use std::{
        ffi::{CStr, CString, c_char, c_int, c_void},
        io,
        os::unix::ffi::OsStrExt as _,
        path::Path,
        ptr,
    };

    // <sys/acl.h>, in the library every program is linked with.
    unsafe extern "C" {
        fn acl_get_link_np(path: *const c_char, kind: c_int) -> *mut c_void;
        fn acl_to_text(acl: *mut c_void, length: *mut isize) -> *mut c_char;
        fn acl_free(object: *mut c_void) -> c_int;
    }
    const EXTENDED: c_int = 0x100;

    /// macOS has no groups of one's own.
    pub fn only_member(_: u32, _: u32) -> bool {
        false
    }

    pub fn lets_others_write(folder: &Path, _: u32) -> io::Result<bool> {
        let path = CString::new(folder.as_os_str().as_bytes())?;
        // SAFETY: the path is a C string; both results are checked, only read, and freed once.
        unsafe {
            let list = acl_get_link_np(path.as_ptr(), EXTENDED);
            if list.is_null() {
                let error = io::Error::last_os_error();
                // No list, or a file system without them.
                let none = [io::ErrorKind::NotFound, io::ErrorKind::Unsupported].contains(&error.kind());
                return if none { Ok(false) } else { Err(error) };
            }
            let text = acl_to_text(list, ptr::null_mut());
            let error = io::Error::last_os_error();
            acl_free(list);
            if text.is_null() {
                return Err(error);
            }
            let allowed = lets_write(&CStr::from_ptr(text).to_string_lossy());
            acl_free(text.cast());
            Ok(allowed)
        }
    }

    /// `group:ABCD…:everyone:12:deny:delete`, one entry a line. Any that allows changes is one too many: the owner
    /// needs none.
    pub(super) fn lets_write(list: &str) -> bool {
        const CHANGES: [&str; 7] =
            ["write", "append", "delete", "delete_child", "writesecurity", "chown", "writeextattr"];
        list.lines().any(|entry| {
            let mut fields = entry.rsplit(':');
            let rights = fields.next().unwrap_or_default();
            let kind = fields.next().unwrap_or_default();
            kind.split(',').next() == Some("allow") && rights.split(',').any(|right| CHANGES.contains(&right))
        })
    }
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
mod acl {
    pub fn only_member(_: u32, _: u32) -> bool {
        false
    }

    /// Unknown here, so never private.
    pub fn lets_others_write(_: &std::path::Path, _: u32) -> std::io::Result<bool> {
        Ok(true)
    }
}

#[cfg(windows)]
mod imp {
    use std::{
        ffi::OsStr, fs, io, os::windows::ffi::OsStrExt as _, os::windows::fs::MetadataExt as _, path::Path, ptr,
    };

    use windows_sys::Win32::{
        Foundation::{CloseHandle, LocalFree},
        Security::{
            ACCESS_ALLOWED_ACE,
            Authorization::{
                ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW,
                ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SDDL_REVISION_1,
                SE_FILE_OBJECT,
            },
            DACL_SECURITY_INFORMATION, GetAce, GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
            PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::{CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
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
        if !head.starts_with("D:P") || entries.is_empty() || !entries.trim_end_matches(')').split(")(").all(known) {
            return Ok(false);
        }
        let me = current_user()?;
        for folder in path.canonicalize()?.ancestors().skip(1) {
            if others_can_replace(folder, &me)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether anyone but this user, the system and administrators can rename `folder` or what is in it, or give
    /// themselves the right to.
    fn others_can_replace(folder: &Path, me: &str) -> io::Result<bool> {
        const DELETE: u32 = 0x1_0000;
        // FILE_DELETE_CHILD, WRITE_DAC, WRITE_OWNER, GENERIC_ALL
        const ALWAYS: u32 = 0x40 | 0x4_0000 | 0x8_0000 | 0x1000_0000;
        // A drive itself cannot be renamed.
        let dangerous = if folder.parent().is_some() { ALWAYS | DELETE } else { ALWAYS };
        // The system, administrators, Windows itself, and whoever owns the thing (checked first).
        let trusted = |who: &str| {
            const TRUSTED: [&str; 5] = [
                "S-1-5-18",
                "S-1-5-32-544",
                "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
                "S-1-3-0",
                "S-1-3-4",
            ];
            who == me || TRUSTED.contains(&who)
        };
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: every pointer is valid for its call and stays so until the descriptor is freed, once. The entries of
        // a list are read by the layout their type stands for.
        unsafe {
            let (mut owner, mut list) = (ptr::null_mut(), ptr::null_mut());
            let status = GetNamedSecurityInfoW(
                wide(plain(folder).as_os_str()).as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                ptr::null_mut(),
                &mut list,
                ptr::null_mut(),
                &mut descriptor,
            );
            if status != 0 {
                return Err(io::Error::from_raw_os_error(status as i32));
            }
            let result = (|| {
                // Without a list everybody may do everything.
                if list.is_null() || !trusted(&text_of(owner)?) {
                    return Ok(true);
                }
                for n in 0..u32::from((*list).AceCount) {
                    let mut entry = ptr::null_mut();
                    if GetAce(list, n, &mut entry) == 0 {
                        return Err(io::Error::last_os_error());
                    }
                    let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
                    let (kind, flags) = ((*entry).Header.AceType, (*entry).Header.AceFlags);
                    // 0 allows, 9 allows under a condition; the others refuse, or only log. Bit 8 is for what is made
                    // inside.
                    if ![0, 9].contains(&kind) || flags & 8 != 0 {
                        continue;
                    }
                    let who = text_of((&raw const (*entry).SidStart).cast_mut().cast())?;
                    if (*entry).Mask & dangerous != 0 && !trusted(&who) {
                        return Ok(true);
                    }
                }
                Ok(false)
            })();
            LocalFree(descriptor);
            result
        }
    }

    /// `C:\Users` for `\\?\C:\Users`, which not every function takes.
    fn plain(path: &Path) -> std::path::PathBuf {
        match path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
            Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest.into(),
            _ => path.to_owned(),
        }
    }

    /// `S-1-5-…`.
    ///
    /// # Safety
    /// `sid` has to point to a valid SID.
    unsafe fn text_of(sid: PSID) -> io::Result<String> {
        let mut text = ptr::null_mut();
        // SAFETY: by the caller; the result ends with a zero and is freed once.
        unsafe {
            if ConvertSidToStringSidW(sid, &mut text) == 0 {
                return Err(io::Error::last_os_error());
            }
            let length = (0..).take_while(|n| *text.add(*n) != 0).count();
            let result = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
            LocalFree(text.cast());
            Ok(result)
        }
    }

    fn current_user() -> io::Result<String> {
        let mut token = ptr::null_mut();
        // u64: the result begins with a pointer.
        let mut buffer = [0u64; 32];
        // SAFETY: the buffer is large enough for any SID and aligned; the token is closed once.
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(io::Error::last_os_error());
            }
            let size = size_of_val(&buffer) as u32;
            let got = GetTokenInformation(token, TokenUser, buffer.as_mut_ptr().cast(), size, &mut 0);
            let error = io::Error::last_os_error();
            CloseHandle(token);
            if got == 0 {
                return Err(error);
            }
            text_of((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid)
        }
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
            // Its own rules stay as they were; whoever can rename the folder above can still replace it.
            let mut icacls = std::process::Command::new("icacls");
            assert!(icacls.arg(dir.path()).args(["/grant", "*S-1-1-0:(OI)(CI)M"]).status().unwrap().success());
            assert!(!is_private(&own).unwrap());
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_containing_a_link_must_protect_it() {
        use std::{
            fs,
            os::unix::fs::{PermissionsExt as _, symlink},
        };
        let dir = tempfile::tempdir().unwrap();
        let shared = dir.path().join("shared");
        create(&shared).unwrap();
        let target = dir.path().join("target");
        create(&target).unwrap();
        create(&target.join("versions")).unwrap();
        symlink("../target", shared.join("link")).unwrap();
        symlink("shared/link", dir.path().join("alias")).unwrap();
        let versions = |through: &str| dir.path().join(through).join("versions");
        assert!(is_private(&versions("shared/link")).unwrap());
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(is_private(&versions("target")).unwrap());
        assert!(!is_private(&versions("shared/link")).unwrap());
        assert!(!is_private(&versions("alias")).unwrap());
    }

    /// Another account that may write to a folder above, by a rule the permission bits do not show.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_access_list_above_counts() {
        use std::{fs, os::unix::fs::PermissionsExt as _};
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        create(&own).unwrap();
        let user = rustix::process::geteuid().as_raw();
        let list = |entries: &[(u16, u16, u32)]| {
            let mut bytes = 2u32.to_le_bytes().to_vec();
            for (tag, allowed, id) in entries {
                bytes.extend(tag.to_le_bytes().into_iter().chain(allowed.to_le_bytes()).chain(id.to_le_bytes()));
            }
            bytes
        };
        let none = u32::MAX;
        for (tag, id, allowed, private) in
            [(2, 65534, 7, false), (8, 65534, 7, false), (2, 65534, 5, true), (2, user, 7, true)]
        {
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
            let mut entries = vec![(1, 7, none), (4, 0, none), (0x10, 7, none), (0x20, 0, none)];
            entries.insert(if tag == 2 { 1 } else { 2 }, (tag, allowed, id));
            let flags = rustix::fs::XattrFlags::empty();
            if rustix::fs::setxattr(dir.path(), "system.posix_acl_access", &list(&entries), flags).is_err() {
                return eprintln!("skipped: this file system has no access lists");
            }
            let alone = acl::only_member(user, rustix::process::getegid().as_raw());
            // The mask shows as the group's permission, which only an own group may have.
            assert_eq!(is_private(&own).unwrap(), private && alone, "{tag} {id} {allowed}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_group_is_ones_own_only_without_anybody_else() {
        let users = "root:x:0:0::/root:/bin/sh\nme:x:1000:1000::/home/me:/bin/sh\nyou:x:1001:1001::/:/bin/sh\n";
        assert!(acl::alone(users, "me:x:1000:\n", 1000, 1000));
        assert!(acl::alone(users, "me:x:1000:me\n", 1000, 1000));
        assert!(!acl::alone(users, "me:x:1000:me,you\n", 1000, 1000));
        assert!(!acl::alone(users, "", 1000, 1000), "nobody can say who is in it");
        let shared = users.replace(":1001:1001:", ":1001:1000:");
        assert!(!acl::alone(&shared, "me:x:1000:\n", 1000, 1000));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_version_folder_itself_can_have_an_access_list() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        create(&own).unwrap();
        assert!(is_private(&own).unwrap());
        assert!(
            std::process::Command::new("chmod")
                .args(["+a", "everyone allow add_subdirectory,delete_child"])
                .arg(&own)
                .status()
                .unwrap()
                .success()
        );
        assert!(!is_private(&own).unwrap());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_access_list_above_counts() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        create(&own).unwrap();
        let allow = |rule: &str| {
            assert!(std::process::Command::new("chmod").args(["+a", rule]).arg(dir.path()).status().unwrap().success());
        };
        // The usual rule of the folders in a home folder.
        allow("everyone deny delete");
        allow("everyone allow list,search");
        assert!(is_private(&own).unwrap());
        allow("everyone allow add_subdirectory,delete_child");
        assert!(!is_private(&own).unwrap());
    }
}

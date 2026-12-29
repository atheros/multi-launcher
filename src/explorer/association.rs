use super::tr;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Available,
    Missing,
    Unknown,
    Executable,
}

impl Status {
    pub fn can_open(self) -> bool {
        matches!(self, Self::Available | Self::Unknown)
    }

    pub fn message(self) -> Option<&'static str> {
        match self {
            Self::Missing => Some(tr("No default app is configured for this file type.")),
            Self::Executable => Some(tr("Use the file manager to open executable files.")),
            _ => None,
        }
    }
}

pub fn check(path: &Path) -> Status {
    // A shell's default action can run a program instead of opening a document.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if path
            .metadata()
            .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
        {
            return Status::Executable;
        }
    }
    platform_status(path).unwrap_or(Status::Unknown)
}

#[cfg(windows)]
fn platform_status(path: &Path) -> Option<Status> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        ASSOCF_NONE, ASSOCSTR_PROGID, AssocIsDangerous, AssocQueryStringW,
    };

    let ext = path.extension()?;
    let key: Vec<u16> = std::iter::once(b'.' as u16)
        .chain(ext.encode_wide())
        .chain([0])
        .collect();
    let mut name = [0u16; 512];
    let mut len = name.len() as u32;
    // SAFETY: key is NUL-terminated. len is the writable size in UTF-16 units.
    let result = unsafe {
        if AssocIsDangerous(key.as_ptr()) != 0 {
            return Some(Status::Executable);
        }
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_PROGID,
            key.as_ptr(),
            std::ptr::null(),
            name.as_mut_ptr(),
            &mut len,
        )
    };
    match result as u32 {
        0 if name[0] != 0 => {
            // Windows resolves unregistered extensions to the Open With chooser.
            let id = String::from_utf16_lossy(&name[..len as usize - 1]);
            Some(if id.eq_ignore_ascii_case("Unknown") {
                Status::Missing
            } else {
                Status::Available
            })
        }
        // HRESULT_FROM_WIN32(ERROR_NO_ASSOCIATION / ERROR_FILE_NOT_FOUND).
        0x80070483 | 0x80070002 => Some(Status::Missing),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn platform_status(path: &Path) -> Option<Status> {
    use std::{ffi::OsStr, process::Command};
    fn query(kind: &str, value: &OsStr) -> Option<String> {
        let out = Command::new("xdg-mime")
            .args(["query", kind])
            .arg(value)
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }
    let mime = query("filetype", path.as_os_str())?;
    if mime.is_empty() || mime.starts_with('-') {
        return None;
    }
    if matches!(
        mime.as_str(),
        "application/x-executable" | "application/x-desktop" | "application/x-pie-executable"
    ) {
        return Some(Status::Executable);
    }
    Some(if query("default", OsStr::new(&mime))?.is_empty() {
        Status::Missing
    } else {
        Status::Available
    })
}

#[cfg(target_os = "macos")]
fn platform_status(path: &Path) -> Option<Status> {
    use objc2::{
        class, msg_send,
        rc::{Retained, autoreleasepool},
        runtime::AnyObject,
    };
    use objc2_foundation::{NSString, NSURL};

    let path = path.to_str()?;
    autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        // SAFETY: NSWorkspace's shared instance and this read-only URL lookup
        // are thread-safe. Both selectors return Objective-C objects.
        let handler: Option<Retained<NSURL>> = unsafe {
            let workspace: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
            msg_send![&*workspace, URLForApplicationToOpenURL: &*url]
        };
        Some(if handler.is_some() {
            Status::Available
        } else {
            Status::Missing
        })
    })
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn platform_status(_: &Path) -> Option<Status> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_documents_with_a_possible_handler_can_open() {
        assert!(Status::Available.can_open());
        assert!(Status::Unknown.can_open());
        assert!(!Status::Missing.can_open());
        assert!(!Status::Executable.can_open());
    }

    #[cfg(windows)]
    #[test]
    fn windows_checks_associations_without_launching_files() {
        assert_eq!(check(Path::new("program.exe")), Status::Executable);
        assert_eq!(
            check(Path::new("test.multi-launcher-no-handler")),
            Status::Missing
        );
        assert_eq!(check(Path::new("sample.txt")), Status::Available);
    }
}

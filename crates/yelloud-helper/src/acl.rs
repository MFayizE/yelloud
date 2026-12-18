//! Handle-based Windows ACL locking and reparse-point-safe file cleanup for `C:\ProgramData\Yelloud`.
//!
//! Operates directly on opened file/directory handles (`FILE_FLAG_OPEN_REPARSE_POINT` +
//! `SetSecurityInfo` / `SetFileInformationByHandle`) so an unprivileged user cannot win a TOCTOU
//! race by swapping a directory or file for an NTFS junction, symlink, or hardlink.

use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_SUCCESS, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SetSecurityInfo, SDDL_REVISION_1,
    SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    GetSecurityDescriptorDacl, GetSecurityDescriptorOwner, ACL, DACL_SECURITY_INFORMATION,
    OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FileDispositionInfo, GetFileInformationByHandle, SetFileInformationByHandle,
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, READ_CONTROL,
    WRITE_DAC, WRITE_OWNER,
};

/// Protected DACL for `C:\ProgramData\Yelloud`:
/// - Owner: Builtin Administrators (`BA`)
/// - SYSTEM (`SY`) & Administrators (`BA`): Full Control (inherited)
/// - LOCAL SERVICE (`LS`): Modify (inherited, for `audiodg.exe`)
/// - BUILTIN\Users (`BU`): Read & Execute ONLY on this directory (no DELETE, no file creation,
///   no inheritance of Modify; ALL APPLICATION PACKAGES has no write access).
const DIR_SDDL: &str =
    "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1301bf;;;LS)(A;;0x1200a9;;;BU)";

/// Protected DACL for `C:\ProgramData\Yelloud\state.shm`:
/// - Owner: Builtin Administrators (`BA`)
/// - SYSTEM (`SY`) & Administrators (`BA`): Full Control
/// - LOCAL SERVICE (`LS`) & BUILTIN\Users (`BU`): Data Read + Data Write (`0x12019f`, NO DELETE,
///   NO WRITE_DAC, NO WRITE_OWNER).
const FILE_SDDL: &str = "O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;0x12019f;;;LS)(A;;0x12019f;;;BU)";

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn open_no_follow(path: &Path, access: u32, flags: u32) -> io::Result<OwnedHandle> {
    let w = wide(path.as_os_str());
    let handle = unsafe {
        CreateFileW(
            w.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            flags | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(OwnedHandle(handle))
}

fn file_info(handle: HANDLE) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info)
}

fn apply_sddl_to_handle(handle: HANDLE, sddl: &str) -> io::Result<()> {
    let sddl_w = wide(OsStr::new(sddl));
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl_w.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 || sd.is_null() {
        return Err(io::Error::last_os_error());
    }

    let result = (|| -> io::Result<()> {
        let mut owner: PSID = std::ptr::null_mut();
        let mut owner_defaulted = 0;
        if unsafe { GetSecurityDescriptorOwner(sd, &mut owner, &mut owner_defaulted) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut dacl_present = 0;
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut dacl_defaulted = 0;
        if unsafe { GetSecurityDescriptorDacl(sd, &mut dacl_present, &mut dacl, &mut dacl_defaulted) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        let status = unsafe {
            SetSecurityInfo(
                handle,
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION
                    | DACL_SECURITY_INFORMATION
                    | PROTECTED_DACL_SECURITY_INFORMATION,
                owner,
                std::ptr::null_mut(),
                dacl,
                std::ptr::null(),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        Ok(())
    })();

    unsafe {
        LocalFree(sd);
    }
    result
}

/// Ensures `dir` exists, is a real directory (not a junction/symlink), and applies a strict
/// handle-based protected DACL so unprivileged users cannot delete or replace files inside it.
pub fn lock_shared_state_dir(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let handle = open_no_follow(
        dir,
        READ_CONTROL | WRITE_DAC | WRITE_OWNER,
        FILE_FLAG_BACKUP_SEMANTICS,
    )?;
    let info = file_info(handle.0)?;
    if (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) == 0
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is a link to another folder. Remove it and try again.", dir.display()),
        ));
    }
    apply_sddl_to_handle(handle.0, DIR_SDDL)
}

/// Locks down `state.shm` directly via its handle after verifying it is a regular, non-reparse,
/// non-hardlinked file.
pub fn lock_shared_state_file(path: &Path) -> io::Result<()> {
    let handle = open_no_follow(path, READ_CONTROL | WRITE_DAC | WRITE_OWNER, 0)?;
    let info = file_info(handle.0)?;
    if (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0
        || info.nNumberOfLinks > 1
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is a symlink or hardlink; refusing to use it.", path.display()),
        ));
    }
    apply_sddl_to_handle(handle.0, FILE_SDDL)
}

/// Verifies `path` is a real file (not a symlink/junction).
pub fn ensure_regular_file(path: &Path) -> io::Result<()> {
    let handle = open_no_follow(path, FILE_READ_ATTRIBUTES, 0)?;
    let info = file_info(handle.0)?;
    if (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a regular file", path.display()),
        ));
    }
    Ok(())
}

/// Deletes a single file by handle after verifying it is neither a reparse point nor hardlinked.
fn delete_regular_file_no_follow(path: &Path) -> io::Result<()> {
    let handle = match open_no_follow(path, DELETE | FILE_READ_ATTRIBUTES, 0) {
        Ok(h) => h,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let info = file_info(handle.0)?;
    if (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0
        || info.nNumberOfLinks > 1
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("refusing to delete link {}", path.display()),
        ));
    }
    let disp = FILE_DISPOSITION_INFO { DeleteFile: true };
    let ok = unsafe {
        SetFileInformationByHandle(
            handle.0,
            FileDispositionInfo,
            (&disp as *const FILE_DISPOSITION_INFO).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::from_raw_os_error(unsafe { GetLastError() } as i32));
    }
    Ok(())
}

/// Safely removes `state.shm`, `apo.log`, and the empty `C:\ProgramData\Yelloud` folder during
/// uninstall without following junctions, symlinks, or hardlinks.
pub fn remove_shared_state_dir(dir: &Path) -> io::Result<()> {
    let handle = match open_no_follow(dir, FILE_READ_ATTRIBUTES, FILE_FLAG_BACKUP_SEMANTICS) {
        Ok(h) => h,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let info = file_info(handle.0)?;
    if (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) == 0
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("refusing to clean up non-directory or link {}", dir.display()),
        ));
    }
    drop(handle);

    let _ = delete_regular_file_no_follow(&dir.join("state.shm"));
    let _ = delete_regular_file_no_follow(&dir.join("apo.log"));
    let _ = std::fs::remove_dir(dir);
    Ok(())
}

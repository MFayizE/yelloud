//! [`Registry`] backed by the real `HKEY_LOCAL_MACHINE`.

use crate::registry::{Registry, Value};
use std::io;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL, LUID, WIN32_ERROR};
use windows::Win32::Security::Authorization::{
    ConvertStringSidToSidW, GetNamedSecurityInfoW, SetEntriesInAclW, SetNamedSecurityInfoW,
    EXPLICIT_ACCESS_W, GRANT_ACCESS, SE_REGISTRY_KEY, TRUSTEE_IS_GROUP, TRUSTEE_IS_SID, TRUSTEE_W,
};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, ACL, DACL_SECURITY_INFORMATION,
    LUID_AND_ATTRIBUTES, NO_INHERITANCE, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use winreg::enums::{
    HKEY_LOCAL_MACHINE, KEY_CREATE_SUB_KEY, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_EXPAND_SZ,
    REG_MULTI_SZ, REG_SZ,
};
use winreg::types::FromRegValue;
use winreg::RegKey;

#[derive(Clone, Copy)]
pub struct WindowsRegistry;

fn hklm() -> RegKey {
    RegKey::predef(HKEY_LOCAL_MACHINE)
}

fn missing_is_ok(r: io::Result<()>) -> io::Result<()> {
    match r {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Runs `op`, and if it is denied grants Administrators access to `key` and tries once more.
fn with_access<T>(key: &str, op: impl Fn() -> io::Result<T>) -> io::Result<T> {
    match op() {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            grant_administrators(key)?;
            op()
        }
        other => other,
    }
}

impl Registry for WindowsRegistry {
    fn subkeys(&self, key: &str) -> Vec<String> {
        hklm()
            .open_subkey_with_flags(key, KEY_READ)
            .map(|k| k.enum_keys().flatten().collect())
            .unwrap_or_default()
    }

    fn exists(&self, key: &str) -> bool {
        hklm().open_subkey_with_flags(key, KEY_READ).is_ok()
    }

    fn get(&self, key: &str, name: &str) -> Option<Value> {
        let raw = hklm()
            .open_subkey_with_flags(key, KEY_READ)
            .ok()?
            .get_raw_value(name)
            .ok()?;
        match raw.vtype {
            REG_SZ | REG_EXPAND_SZ => String::from_reg_value(&raw).ok().map(Value::Str),
            REG_MULTI_SZ => Vec::<String>::from_reg_value(&raw).ok().map(Value::List),
            REG_DWORD => u32::from_reg_value(&raw).ok().map(Value::Dword),
            _ => None,
        }
    }

    fn set(&self, key: &str, name: &str, value: &Value) -> io::Result<()> {
        with_access(key, || {
            // Ask for nothing beyond KEY_SET_VALUE: Administrators already hold that on the audio
            // keys, so a wider request would force an ownership change for no reason.
            let k = hklm().open_subkey_with_flags(key, KEY_SET_VALUE)?;
            match value {
                Value::Str(s) => k.set_value(name, s),
                Value::List(l) => k.set_value(name, l),
                Value::Dword(d) => k.set_value(name, d),
            }
        })
    }

    fn delete_value(&self, key: &str, name: &str) -> io::Result<()> {
        missing_is_ok(with_access(key, || {
            hklm()
                .open_subkey_with_flags(key, KEY_SET_VALUE)?
                .delete_value(name)
        }))
    }

    fn create_key(&self, key: &str) -> io::Result<()> {
        if self.exists(key) {
            return Ok(());
        }
        let (parent, child) = key.rsplit_once('\\').unwrap_or(("", key));
        if !parent.is_empty() {
            self.create_key(parent)?;
        }
        with_access(parent, || {
            hklm()
                .open_subkey_with_flags(parent, KEY_CREATE_SUB_KEY)?
                .create_subkey_with_flags(child, KEY_READ)
                .map(drop)
        })
    }

    fn delete_key(&self, key: &str) -> io::Result<()> {
        missing_is_ok(with_access(key, || hklm().delete_subkey_all(key)))
    }
}

fn check(code: WIN32_ERROR) -> io::Result<()> {
    if code.is_ok() {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code.0 as i32))
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn enable_privilege(name: &str) {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .is_err()
        {
            return;
        }
        let name = wide(name);
        let mut luid = LUID::default();
        if LookupPrivilegeValueW(PCWSTR::null(), PCWSTR(name.as_ptr()), &mut luid).is_ok() {
            let tp = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            let _ = AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None);
        }
        let _ = CloseHandle(token);
    }
}

/// Adds full control for Administrators to a key owned by SYSTEM or TrustedInstaller. Existing
/// permissions are kept and the original owner is put back.
fn grant_administrators(key: &str) -> io::Result<()> {
    enable_privilege("SeTakeOwnershipPrivilege");
    enable_privilege("SeRestorePrivilege");

    let object = wide(&format!("MACHINE\\{key}"));
    let object = PCWSTR(object.as_ptr());
    let sid_text = wide("S-1-5-32-544");

    unsafe {
        let mut admins = PSID::default();
        ConvertStringSidToSidW(PCWSTR(sid_text.as_ptr()), &mut admins)?;

        let mut owner = PSID::default();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        let result = check(GetNamedSecurityInfoW(
            object,
            SE_REGISTRY_KEY,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            Some(&mut dacl),
            None,
            &mut descriptor,
        ))
        .and_then(|()| {
            check(SetNamedSecurityInfoW(
                object,
                SE_REGISTRY_KEY,
                OWNER_SECURITY_INFORMATION,
                admins,
                PSID::default(),
                None,
                None,
            ))
        })
        .and_then(|()| {
            let grant = EXPLICIT_ACCESS_W {
                grfAccessPermissions: 0x000F_003F, // KEY_ALL_ACCESS
                grfAccessMode: GRANT_ACCESS,
                grfInheritance: NO_INHERITANCE,
                Trustee: TRUSTEE_W {
                    TrusteeForm: TRUSTEE_IS_SID,
                    TrusteeType: TRUSTEE_IS_GROUP,
                    ptstrName: PWSTR(admins.0 as *mut u16),
                    ..Default::default()
                },
            };
            let mut merged: *mut ACL = std::ptr::null_mut();
            check(SetEntriesInAclW(Some(&[grant]), Some(dacl), &mut merged))?;
            let applied = check(SetNamedSecurityInfoW(
                object,
                SE_REGISTRY_KEY,
                DACL_SECURITY_INFORMATION,
                PSID::default(),
                PSID::default(),
                Some(merged),
                None,
            ));
            let _ = LocalFree(HLOCAL(merged as *mut _));
            if let Err(err) = check(SetNamedSecurityInfoW(
                object,
                SE_REGISTRY_KEY,
                OWNER_SECURITY_INFORMATION,
                owner,
                PSID::default(),
                None,
                None,
            )) {
                eprintln!("yelloud-endpoints: could not restore registry key owner: {err}");
            }
            applied
        });

        if !descriptor.0.is_null() {
            let _ = LocalFree(HLOCAL(descriptor.0));
        }
        let _ = LocalFree(HLOCAL(admins.0));
        result
    }
}

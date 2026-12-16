//! Elevated Windows System APO Configurator (`osb-apo-setup.exe`).
//!
//! Commands:
//! - `install [--dll-path <path>]`: configures ACLs, `state.shm`, COM registration,
//!   `DisableProtectedAudioDG`, active Render endpoint `FxProperties` (with backup), and restarts `Audiosrv`.
//! - `uninstall`: restores original `FxProperties` from backup, unregisters COM APO, and restarts `Audiosrv`.
//! - `status`: prints JSON diagnostics of the current APO installation.

use clap::{Parser, Subcommand};
use osb_shm::{ShmView, SHM_DIR, SHM_PATH};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, LUID};
use windows::Win32::Media::Audio::Apo::IAudioProcessingObject;
use windows::Win32::Security::Authorization::{
    ConvertStringSidToSidW, SetEntriesInAclW, SetNamedSecurityInfoW, EXPLICIT_ACCESS_W,
    GRANT_ACCESS, SE_REGISTRY_KEY, TRUSTEE_IS_SID, TRUSTEE_IS_WELL_KNOWN_GROUP, TRUSTEE_W,
};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, ACL, DACL_SECURITY_INFORMATION, NO_INHERITANCE,
    OWNER_SECURITY_INFORMATION, PSID, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES,
    TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_MULTI_SZ, REG_SZ};
use winreg::{RegKey, RegValue};

const APO_CLSID: &str = "{7E5A9B2C-4F18-4D9A-9C3E-8B7F2A1D6E40}";
const MODE_DEFAULT: &str = "{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}";

const KEY_EFX_SINGLE: &str = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},7";
const KEY_EFX_LIST: &str = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},15";
const KEY_EFX_MODES: &str = "{d3993a3f-99c2-4402-b5ec-a92a0367664b},7";
const KEY_DISABLE_SYSFX: &str = "{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},5";

const BACKUP_FILE: &str = r"C:\ProgramData\OpenSoundBooster\fx_backup.json";
const MM_RENDER_ROOT: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render";
const AUDIO_DG_REG: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Audio";

#[derive(Parser)]
#[command(name = "osb-apo-setup", about = "Open Sound Booster APO installer & configurator")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    Install {
        #[arg(long)]
        dll_path: Option<PathBuf>,
        #[arg(long, default_value_t = false)]
        no_restart: bool,
    },
    Uninstall {
        #[arg(long, default_value_t = false)]
        no_restart: bool,
    },
    Status,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct EndpointBackup {
    efx_single: Option<String>,
    efx_list: Option<Vec<String>>,
    efx_modes: Option<Vec<String>>,
    disable_sysfx: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct BackupStore {
    prev_disable_protected_dg: Option<u32>,
    endpoints: BTreeMap<String, EndpointBackup>,
}

#[derive(Debug, Serialize)]
struct StatusReport {
    com_registered: bool,
    dll_path: Option<String>,
    protected_dg_disabled: bool,
    shm_exists: bool,
    apo_stage: u32,
    apo_sample_rate: u32,
    apo_channels: u32,
    apo_heartbeat: u64,
    hooked_endpoints: Vec<String>,
}

fn format_guid(g: &windows_core::GUID) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7]
    )
}

fn encode_multi_sz(items: &[String]) -> Vec<u8> {
    let mut wide = Vec::<u16>::new();
    for s in items {
        wide.extend(s.encode_utf16());
        wide.push(0);
    }
    wide.push(0);
    let mut bytes = Vec::with_capacity(wide.len() * 2);
    for w in wide {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    bytes
}

fn decode_multi_sz(raw: &RegValue) -> Vec<String> {
    if raw.vtype != REG_MULTI_SZ && raw.vtype != REG_SZ {
        return Vec::new();
    }
    let mut u16s = Vec::with_capacity(raw.bytes.len() / 2);
    for chunk in raw.bytes.chunks_exact(2) {
        u16s.push(u16::from_le_bytes([chunk[0], chunk[1]]));
    }
    let mut out = Vec::new();
    let mut cur = Vec::new();
    for ch in u16s {
        if ch == 0 {
            if !cur.is_empty() {
                out.push(String::from_utf16_lossy(&cur));
                cur.clear();
            }
        } else {
            cur.push(ch);
        }
    }
    out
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
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let mut luid = LUID::default();
        if LookupPrivilegeValueW(PCWSTR::null(), PCWSTR(wide.as_ptr()), &mut luid).is_ok() {
            let tp = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [windows::Win32::Security::LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            let _ = AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None);
        }
        let _ = CloseHandle(token);
    }
}

/// Ensures Administrators can write to a TrustedInstaller-owned HKLM registry key (e.g. `FxProperties`).
fn ensure_reg_key_writable(subkey: &str) {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    if hklm.open_subkey_with_flags(subkey, KEY_READ | KEY_WRITE).is_ok() {
        return;
    }

    enable_privilege("SeTakeOwnershipPrivilege");
    enable_privilege("SeRestorePrivilege");

    let full_obj = format!("MACHINE\\{subkey}");
    let mut obj_wide: Vec<u16> = full_obj.encode_utf16().chain(std::iter::once(0)).collect();
    let admin_sid_str: Vec<u16> = "S-1-5-32-544\0".encode_utf16().collect();

    unsafe {
        let mut admin_sid = PSID::default();
        if ConvertStringSidToSidW(PCWSTR(admin_sid_str.as_ptr()), &mut admin_sid).is_err() {
            return;
        }

        // 1. Take ownership
        let _ = SetNamedSecurityInfoW(
            PCWSTR(obj_wide.as_mut_ptr()),
            SE_REGISTRY_KEY,
            OWNER_SECURITY_INFORMATION,
            admin_sid,
            PSID::default(),
            None,
            None,
        );

        // 2. Grant Administrators Full Control (KEY_ALL_ACCESS = 0xF003F)
        let ea = EXPLICIT_ACCESS_W {
            grfAccessPermissions: 0x000F_003F,
            grfAccessMode: GRANT_ACCESS,
            grfInheritance: NO_INHERITANCE,
            Trustee: TRUSTEE_W {
                pMultipleTrustee: std::ptr::null_mut(),
                MultipleTrusteeOperation: Default::default(),
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_WELL_KNOWN_GROUP,
                ptstrName: PWSTR(admin_sid.0 as *mut u16),
            },
        };
        let mut new_dacl: *mut ACL = std::ptr::null_mut();
        if SetEntriesInAclW(Some(&[ea]), None, &mut new_dacl) == ERROR_SUCCESS {
            let _ = SetNamedSecurityInfoW(
                PCWSTR(obj_wide.as_mut_ptr()),
                SE_REGISTRY_KEY,
                DACL_SECURITY_INFORMATION,
                PSID::default(),
                PSID::default(),
                Some(new_dacl),
                None,
            );
        }
    }
}

fn prepare_shm_and_acls(dll_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(SHM_DIR)?;

    // Initialize state.shm if missing
    if ShmView::open(true).is_none() {
        return Err("Failed to create or map C:\\ProgramData\\OpenSoundBooster\\state.shm".into());
    }

    // Grant LOCAL SERVICE (S-1-5-19), Users (S-1-5-32-545), and ALL APPLICATION PACKAGES (S-1-15-2-1)
    let _ = Command::new("icacls")
        .args([
            SHM_DIR,
            "/grant",
            "*S-1-5-19:(OI)(CI)(M)",
            "/grant",
            "*S-1-5-32-545:(OI)(CI)(M)",
            "/grant",
            "*S-1-15-2-1:(OI)(CI)(M)",
            "/T",
            "/Q",
        ])
        .status();

    if let Some(dll_str) = dll_path.to_str() {
        let _ = Command::new("icacls")
            .args([
                dll_str,
                "/grant",
                "*S-1-5-19:(RX)",
                "/grant",
                "*S-1-5-32-545:(RX)",
                "/grant",
                "*S-1-15-2-1:(RX)",
                "/Q",
            ])
            .status();
    }

    let _ = Path::new(SHM_PATH).exists();
    Ok(())
}

fn register_com_apo(dll_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let clsid_key_path = format!(r"SOFTWARE\Classes\CLSID\{APO_CLSID}");
    let (clsid_key, _) = hklm.create_subkey(&clsid_key_path)?;
    clsid_key.set_value("", &"Open Sound Booster System APO")?;

    let (inproc, _) = clsid_key.create_subkey("InprocServer32")?;
    let clean_dll = dll_path.to_string_lossy();
    let clean_dll = clean_dll.strip_prefix(r"\\?\").unwrap_or(&clean_dll);
    inproc.set_value("", &clean_dll)?;
    inproc.set_value("ThreadingModel", &"Both")?;

    let apo_reg_path =
        format!(r"SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\{APO_CLSID}");
    let (apo_key, _) = hklm.create_subkey(&apo_reg_path)?;
    apo_key.set_value("FriendlyName", &"Open Sound Booster System APO")?;
    apo_key.set_value("Copyright", &"Open Sound Booster Contributors")?;
    apo_key.set_value("MajorVersion", &1_u32)?;
    apo_key.set_value("MinorVersion", &0_u32)?;
    apo_key.set_value("Flags", &13_u32)?; // INPLACE | FPS_MATCH | BPS_MATCH (matches WMALFXGFXDSP & Sbapo)
    apo_key.set_value("MinInputConnections", &1_u32)?;
    apo_key.set_value("MaxInputConnections", &1_u32)?;
    apo_key.set_value("MinOutputConnections", &1_u32)?;
    apo_key.set_value("MaxOutputConnections", &1_u32)?;
    apo_key.set_value("MaxInstances", &u32::MAX)?;
    apo_key.set_value("NumAPOInterfaces", &1_u32)?;
    apo_key.set_value("APOInterface0", &format_guid(&IAudioProcessingObject::IID))?;
    let _ = apo_key.delete_value("APOInterface1");
    let _ = apo_key.delete_value("APOInterface2");
    let _ = apo_key.delete_value("APOInterface3");

    Ok(())
}

fn unregister_com_apo() {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let _ = hklm.delete_subkey_all(format!(r"SOFTWARE\Classes\CLSID\{APO_CLSID}"));
    let _ = hklm.delete_subkey_all(format!(
        r"SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\{APO_CLSID}"
    ));
}

fn restart_audio_service() {
    let _ = Command::new("net").args(["stop", "Audiosrv", "/y"]).status();
    std::thread::sleep(std::time::Duration::from_millis(400));
    let _ = Command::new("net").args(["start", "Audiosrv"]).status();
}

fn resolve_dll_path(cli_path: Option<PathBuf>) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let strip_unc = |p: PathBuf| -> PathBuf {
        let s = p.to_string_lossy();
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            PathBuf::from(stripped)
        } else {
            p
        }
    };
    if let Some(p) = cli_path {
        if p.exists() {
            return Ok(strip_unc(fs::canonicalize(p)?));
        }
    }
    let exe_dir = std::env::current_exe()?
        .parent()
        .ok_or("No exe parent")?
        .to_path_buf();
    for candidate in [
        exe_dir.join("osb_win_apo.dll"),
        exe_dir.join("resources").join("osb_win_apo.dll"),
    ] {
        if candidate.exists() {
            return Ok(strip_unc(fs::canonicalize(candidate)?));
        }
    }
    Err("Could not locate osb_win_apo.dll".into())
}

fn cmd_install(
    dll_path_arg: Option<PathBuf>,
    no_restart: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let dll_path = resolve_dll_path(dll_path_arg)?;
    prepare_shm_and_acls(&dll_path)?;
    register_com_apo(&dll_path)?;

    let mut backup: BackupStore = if Path::new(BACKUP_FILE).exists() {
        serde_json::from_str(&fs::read_to_string(BACKUP_FILE).unwrap_or_default())
            .unwrap_or_default()
    } else {
        BackupStore::default()
    };

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let (dg_key, _) = hklm.create_subkey(AUDIO_DG_REG)?;
    if backup.prev_disable_protected_dg.is_none() {
        backup.prev_disable_protected_dg = dg_key.get_value::<u32, _>("DisableProtectedAudioDG").ok();
    }
    dg_key.set_value("DisableProtectedAudioDG", &1_u32)?;

    let render_root = hklm.open_subkey_with_flags(MM_RENDER_ROOT, KEY_READ)?;
    let mut hooked = Vec::new();

    for ep_name in render_root.enum_keys().flatten() {
        let ep_path = format!("{MM_RENDER_ROOT}\\{ep_name}");
        let Ok(ep_key) = hklm.open_subkey_with_flags(&ep_path, KEY_READ) else {
            continue;
        };
        let state: u32 = ep_key.get_value("DeviceState").unwrap_or(0);
        if state != 1 {
            // Only hook active playback endpoints
            continue;
        }

        let fx_path = format!("{ep_path}\\FxProperties");
        ensure_reg_key_writable(&fx_path);
        let Ok((fx_key, _)) = hklm.create_subkey(&fx_path) else {
            continue;
        };

        // Snapshot stock FxProperties once before modifying
        if !backup.endpoints.contains_key(&ep_name) {
            let efx_single = fx_key.get_value::<String, _>(KEY_EFX_SINGLE).ok();
            let efx_list = fx_key.get_raw_value(KEY_EFX_LIST).ok().map(|v| decode_multi_sz(&v));
            let efx_modes = fx_key.get_raw_value(KEY_EFX_MODES).ok().map(|v| decode_multi_sz(&v));
            let disable_sysfx = fx_key.get_value::<u32, _>(KEY_DISABLE_SYSFX).ok();
            backup.endpoints.insert(
                ep_name.clone(),
                EndpointBackup {
                    efx_single,
                    efx_list,
                    efx_modes,
                    disable_sysfx,
                },
            );
        }

        // Ensure enhancements are enabled
        let _ = fx_key.set_value(KEY_DISABLE_SYSFX, &0_u32);

        // Attach APO cleanly at Endpoint Effect (EFX) slot
        if let Ok(raw_list) = fx_key.get_raw_value(KEY_EFX_LIST) {
            let mut list = decode_multi_sz(&raw_list);
            if !list.iter().any(|x| x.eq_ignore_ascii_case(APO_CLSID)) {
                list.push(APO_CLSID.to_string());
                let _ = fx_key.set_raw_value(
                    KEY_EFX_LIST,
                    &RegValue {
                        bytes: encode_multi_sz(&list),
                        vtype: REG_MULTI_SZ,
                    },
                );
            }
        } else if let Ok(existing_single) = fx_key.get_value::<String, _>(KEY_EFX_SINGLE) {
            if !existing_single.eq_ignore_ascii_case(APO_CLSID) {
                if existing_single.is_empty()
                    || existing_single == "{00000000-0000-0000-0000-000000000000}"
                {
                    let _ = fx_key.set_value(KEY_EFX_SINGLE, &APO_CLSID);
                } else {
                    // Promote single vendor EFX + our EFX into composite list
                    let list = vec![existing_single, APO_CLSID.to_string()];
                    let _ = fx_key.delete_value(KEY_EFX_SINGLE);
                    let _ = fx_key.set_raw_value(
                        KEY_EFX_LIST,
                        &RegValue {
                            bytes: encode_multi_sz(&list),
                            vtype: REG_MULTI_SZ,
                        },
                    );
                }
            }
        } else {
            let _ = fx_key.set_value(KEY_EFX_SINGLE, &APO_CLSID);
        }

        // Ensure DEFAULT processing mode is declared on EFX
        let mut modes = fx_key
            .get_raw_value(KEY_EFX_MODES)
            .ok()
            .map(|v| decode_multi_sz(&v))
            .unwrap_or_default();
        if !modes.iter().any(|m| m.eq_ignore_ascii_case(MODE_DEFAULT)) {
            modes.push(MODE_DEFAULT.to_string());
            let _ = fx_key.set_raw_value(
                KEY_EFX_MODES,
                &RegValue {
                    bytes: encode_multi_sz(&modes),
                    vtype: REG_MULTI_SZ,
                },
            );
        }

        hooked.push(ep_name);
    }

    fs::write(BACKUP_FILE, serde_json::to_string_pretty(&backup)?)?;

    if !no_restart {
        restart_audio_service();
    }

    println!(
        "Installed Open Sound Booster System APO onto {} active endpoint(s).",
        hooked.len()
    );
    Ok(())
}

fn cmd_uninstall(no_restart: bool) -> Result<(), Box<dyn std::error::Error>> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);

    if Path::new(BACKUP_FILE).exists() {
        if let Ok(raw) = fs::read_to_string(BACKUP_FILE) {
            if let Ok(backup) = serde_json::from_str::<BackupStore>(&raw) {
                for (ep_name, ep_bkp) in backup.endpoints {
                    let fx_path = format!("{MM_RENDER_ROOT}\\{ep_name}\\FxProperties");
                    ensure_reg_key_writable(&fx_path);
                    let Ok(fx_key) = hklm.open_subkey_with_flags(&fx_path, KEY_READ | KEY_WRITE)
                    else {
                        continue;
                    };

                    match ep_bkp.efx_single {
                        Some(v) => {
                            let _ = fx_key.set_value(KEY_EFX_SINGLE, &v);
                        }
                        None => {
                            let _ = fx_key.delete_value(KEY_EFX_SINGLE);
                        }
                    }

                    match ep_bkp.efx_list {
                        Some(list) => {
                            let _ = fx_key.set_raw_value(
                                KEY_EFX_LIST,
                                &RegValue {
                                    bytes: encode_multi_sz(&list),
                                    vtype: REG_MULTI_SZ,
                                },
                            );
                        }
                        None => {
                            let _ = fx_key.delete_value(KEY_EFX_LIST);
                        }
                    }

                    match ep_bkp.efx_modes {
                        Some(modes) => {
                            let _ = fx_key.set_raw_value(
                                KEY_EFX_MODES,
                                &RegValue {
                                    bytes: encode_multi_sz(&modes),
                                    vtype: REG_MULTI_SZ,
                                },
                            );
                        }
                        None => {
                            let _ = fx_key.delete_value(KEY_EFX_MODES);
                        }
                    }

                    match ep_bkp.disable_sysfx {
                        Some(v) => {
                            let _ = fx_key.set_value(KEY_DISABLE_SYSFX, &v);
                        }
                        None => {
                            let _ = fx_key.delete_value(KEY_DISABLE_SYSFX);
                        }
                    }
                }

                if let Ok(dg_key) = hklm.open_subkey_with_flags(AUDIO_DG_REG, KEY_WRITE) {
                    match backup.prev_disable_protected_dg {
                        Some(v) => {
                            let _ = dg_key.set_value("DisableProtectedAudioDG", &v);
                        }
                        None => {
                            let _ = dg_key.delete_value("DisableProtectedAudioDG");
                        }
                    }
                }
            }
        }
        let _ = fs::remove_file(BACKUP_FILE);
    }

    unregister_com_apo();
    if !no_restart {
        restart_audio_service();
    }

    println!("Uninstalled Open Sound Booster System APO and restored original FxProperties.");
    Ok(())
}

fn cmd_status() -> Result<(), Box<dyn std::error::Error>> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let com_registered = hklm
        .open_subkey_with_flags(format!(r"SOFTWARE\Classes\CLSID\{APO_CLSID}"), KEY_READ)
        .is_ok();

    let protected_dg_disabled = hklm
        .open_subkey_with_flags(AUDIO_DG_REG, KEY_READ)
        .and_then(|k| k.get_value::<u32, _>("DisableProtectedAudioDG"))
        .unwrap_or(0)
        == 1;

    let mut hooked_endpoints = Vec::new();
    if let Ok(render_root) = hklm.open_subkey_with_flags(MM_RENDER_ROOT, KEY_READ) {
        for ep_name in render_root.enum_keys().flatten() {
            let fx_path = format!("{MM_RENDER_ROOT}\\{ep_name}\\FxProperties");
            if let Ok(fx_key) = hklm.open_subkey_with_flags(&fx_path, KEY_READ) {
                let single_hit = fx_key
                    .get_value::<String, _>(KEY_EFX_SINGLE)
                    .map(|s| s.eq_ignore_ascii_case(APO_CLSID))
                    .unwrap_or(false);
                let list_hit = fx_key
                    .get_raw_value(KEY_EFX_LIST)
                    .map(|v| {
                        decode_multi_sz(&v)
                            .iter()
                            .any(|s| s.eq_ignore_ascii_case(APO_CLSID))
                    })
                    .unwrap_or(false);
                if single_hit || list_hit {
                    hooked_endpoints.push(ep_name);
                }
            }
        }
    }

    let dll_path = hklm
        .open_subkey_with_flags(
            format!(r"SOFTWARE\Classes\CLSID\{APO_CLSID}\InprocServer32"),
            KEY_READ,
        )
        .and_then(|k| k.get_value::<String, _>(""))
        .ok();

    let (apo_stage, apo_sample_rate, apo_channels, apo_heartbeat) = match ShmView::open(false) {
        Some(v) if v.state().is_valid() => {
            let s = v.state();
            (
                s.apo_stage.load(std::sync::atomic::Ordering::Relaxed),
                s.apo_sample_rate.load(std::sync::atomic::Ordering::Relaxed),
                s.apo_channels.load(std::sync::atomic::Ordering::Relaxed),
                s.heartbeat_counter.load(std::sync::atomic::Ordering::Relaxed),
            )
        }
        _ => (0, 0, 0, 0),
    };

    let report = StatusReport {
        com_registered,
        dll_path,
        protected_dg_disabled,
        shm_exists: Path::new(SHM_PATH).exists(),
        apo_stage,
        apo_sample_rate,
        apo_channels,
        apo_heartbeat,
        hooked_endpoints,
    };
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

fn main() {
    let cli = Cli::parse();
    let res = match cli.cmd {
        Cmd::Install {
            dll_path,
            no_restart,
        } => cmd_install(dll_path, no_restart),
        Cmd::Uninstall { no_restart } => cmd_uninstall(no_restart),
        Cmd::Status => cmd_status(),
    };
    if let Err(e) = res {
        eprintln!("osb-apo-setup error: {e}");
        std::process::exit(1);
    }
}

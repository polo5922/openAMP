//! Installe et retire le micro « openAMP » de Windows : un câble virtuel dont le
//! pilote, signé par Microsoft, est embarqué dans l'exécutable (drivers/unitramic).
//! Tout ce qui touche au système passe par une copie élevée de l'app.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::time::{Duration, Instant};
use windows::core::{w, Error, IUnknown, Interface, Result, GUID, HRESULT, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::{CloseHandle, ERROR_NOT_FOUND, ERROR_SUCCESS, PROPERTYKEY};
use windows::Win32::Media::Audio::{eAll, eCapture, eCommunications, eConsole, eMultimedia, eRender, EDataFlow, ERole, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE};
use windows::Win32::System::Com::StructuredStorage::{PropVariantToStringAlloc, PROPVARIANT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemAlloc, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ, STGM_READWRITE,
};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// Windows affiche « nom (périphérique) » : les deux ensemble donnent
/// `openamp_audio::MIC_NAME` et `FEED_NAME` (vérifié par un test).
const MIC: &str = "openAMP";
const FEED: &str = "Entrée du micro openAMP";
const DEVICE_NAME: &str = "Micro virtuel";

const HARDWARE_ID: &str = r"ROOT\UnitraVirtualAudioCable";
/// Présente seulement si c'est openAMP qui a créé le périphérique.
const STATE_KEY: PCWSTR = w!(r"SOFTWARE\openAMP\Micro");

const REBOOT: i32 = 3010;

const FILES: [(&str, &[u8]); 3] = [
    ("VirtualAudioDriver.inf", include_bytes!("../../../drivers/unitramic/VirtualAudioDriver.inf")),
    ("VirtualAudioDriver.sys", include_bytes!("../../../drivers/unitramic/VirtualAudioDriver.sys")),
    ("virtualaudiodriver.cat", include_bytes!("../../../drivers/unitramic/virtualaudiodriver.cat")),
];

/// Traite les commandes de l'installeur et de la copie élevée. `None` : lancement normal.
pub fn run_command() -> Option<i32> {
    let arg = std::env::args().nth(1)?;
    Some(match arg.as_str() {
        "--installer-micro" => match is_installed() {
            true => 0,
            false => elevated("--installer-micro-admin").unwrap_or_else(|e| code(&e)),
        },
        "--retirer-micro" => match owned_device() {
            None => 0,
            Some(_) => elevated("--retirer-micro-admin").unwrap_or_else(|e| code(&e)),
        },
        "--installer-micro-admin" => install().unwrap_or_else(|e| code(&e)),
        "--retirer-micro-admin" => remove().unwrap_or_else(|e| code(&e)),
        _ => return None,
    })
}

fn code(e: &Error) -> i32 {
    let c = e.code().0;
    if c == 0 { 1 } else { c }
}

/// Installe le micro depuis l'interface : Windows demande l'accord, puis on attend la fin.
/// `Ok(true)` : il faut redémarrer Windows.
pub fn install_from_app() -> std::result::Result<bool, String> {
    match elevated("--installer-micro-admin") {
        Ok(0) => Ok(false),
        Ok(REBOOT) => Ok(true),
        Ok(c) => Err(Error::from_hresult(HRESULT(c)).message()),
        Err(e) => Err(e.message()),
    }
}

fn elevated(arg: &str) -> Result<i32> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let exe = std::env::current_exe()?;
    let exe: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let arg = HSTRING::from(arg);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(arg.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info)?;
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut exit = 1;
        let r = GetExitCodeProcess(info.hProcess, &mut exit);
        let _ = CloseHandle(info.hProcess);
        r?;
        Ok(exit as i32)
    }
}

pub fn is_installed() -> bool {
    owned_device().is_some_and(|id| Devices::ours().is_ok_and(|d| d.iter().any(|(_, i)| i.eq_ignore_ascii_case(&id))))
}

/// Les périphériques, présents ou non, qui utilisent ce pilote.
struct Devices(HDEVINFO);

impl Drop for Devices {
    fn drop(&mut self) {
        unsafe {
            let _ = SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}

impl Devices {
    fn ours() -> Result<Self> {
        unsafe { Ok(Self(SetupDiGetClassDevsW(None, w!("ROOT"), None, DIGCF_ALLCLASSES)?)) }
    }

    fn iter(&self) -> impl Iterator<Item = (SP_DEVINFO_DATA, String)> + '_ {
        (0..).map_while(|i| unsafe {
            let mut d = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            SetupDiEnumDeviceInfo(self.0, i, &mut d).ok().map(|_| d)
        })
        .filter(|d| unsafe {
            let mut buf = [0u8; 2048];
            SetupDiGetDeviceRegistryPropertyW(self.0, d, SPDRP_HARDWAREID, None, Some(&mut buf), None).is_ok()
                && wide(&buf).split('\0').any(|id| id.eq_ignore_ascii_case(HARDWARE_ID))
        })
        .filter_map(|d| instance_id(self.0, &d).ok().map(|id| (d, id)))
    }
}

fn wide(bytes: &[u8]) -> String {
    let w: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    String::from_utf16_lossy(&w)
}

fn bytes(text: &str, zeros: usize) -> Vec<u8> {
    text.encode_utf16().chain(std::iter::repeat_n(0, zeros)).flat_map(u16::to_le_bytes).collect()
}

fn instance_id(set: HDEVINFO, d: &SP_DEVINFO_DATA) -> Result<String> {
    let mut buf = [0u16; 256];
    let mut len = 0;
    unsafe { SetupDiGetDeviceInstanceIdW(set, d, Some(&mut buf), Some(&mut len))? };
    Ok(String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)]))
}

fn install() -> Result<i32> {
    let dir = std::env::temp_dir().join(format!("openAMP-micro-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let r = FILES.iter().try_for_each(|(name, data)| std::fs::write(dir.join(name), data)).map_err(Error::from);
    let r = r.and_then(|_| install_from(&dir));
    for (name, _) in FILES {
        let _ = std::fs::remove_file(dir.join(name));
    }
    let _ = std::fs::remove_dir(&dir);
    r
}

fn install_from(dir: &Path) -> Result<i32> {
    let inf = HSTRING::from(dir.join(FILES[0].0).as_os_str());
    let defaults = Defaults::read();
    // Un autre logiciel peut déjà utiliser ce pilote : on ne touche pas à son périphérique.
    let id = match owned_device().filter(|_| is_installed()) {
        Some(id) => id,
        None => create_device(&inf)?,
    };
    let mut reboot = windows::core::BOOL(0);
    let hw = HSTRING::from(HARDWARE_ID);
    let installed = unsafe {
        UpdateDriverForPlugAndPlayDevicesW(None, &hw, &inf, INSTALLFLAG_FORCE, Some(&mut reboot))
            .and_then(|_| name_device(&id))
            .and_then(|_| name_endpoints(&id))
    };
    if let Ok(d) = &defaults {
        d.keep();
    }
    if let Err(e) = installed {
        // Ne laisse pas un périphérique à moitié installé.
        let _ = remove();
        return Err(e);
    }
    Ok(if reboot.as_bool() { REBOOT } else { 0 })
}

fn create_device(inf: &HSTRING) -> Result<String> {
    unsafe {
        let mut class = GUID::zeroed();
        let mut name = [0u16; 32];
        SetupDiGetINFClassW(inf, &mut class, &mut name, None)?;
        let set = Devices(SetupDiCreateDeviceInfoList(Some(&class), None)?);
        let mut d = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        SetupDiCreateDeviceInfoW(set.0, PCWSTR(name.as_ptr()), &class, None, None, DICD_GENERATE_ID, Some(&mut d))?;
        SetupDiSetDeviceRegistryPropertyW(set.0, &mut d, SPDRP_HARDWAREID, Some(&bytes(HARDWARE_ID, 2)))?;
        SetupDiSetDeviceRegistryPropertyW(set.0, &mut d, SPDRP_FRIENDLYNAME, Some(&bytes(DEVICE_NAME, 1)))?;
        SetupDiCallClassInstaller(DIF_REGISTERDEVICE, set.0, Some(&d))?;
        let id = instance_id(set.0, &d)?;
        if let Err(e) = save_state(&id) {
            let _ = SetupDiCallClassInstaller(DIF_REMOVE, set.0, Some(&d));
            return Err(e);
        }
        Ok(id)
    }
}

fn name_device(id: &str) -> Result<()> {
    let set = Devices::ours()?;
    let (mut d, _) = set.iter().find(|(_, i)| i.eq_ignore_ascii_case(id)).ok_or_else(|| Error::from(ERROR_NOT_FOUND.to_hresult()))?;
    unsafe { SetupDiSetDeviceRegistryPropertyW(set.0, &mut d, SPDRP_FRIENDLYNAME, Some(&bytes(DEVICE_NAME, 1))) }
}

const fn key(fmtid: u128, pid: u32) -> PROPERTYKEY {
    PROPERTYKEY { fmtid: GUID::from_u128(fmtid), pid }
}
/// Première partie du nom affiché : celle que l'utilisateur peut changer dans Windows.
const DEVICE_DESC: PROPERTYKEY = key(0xa45c254e_df1c_4efd_8020_67d146a850e0, 2);
/// Partie entre parenthèses.
const INTERFACE_NAME: PROPERTYKEY = key(0x026e516e_b814_414b_83cd_856d6fef4822, 2);
/// Périphérique Windows qui porte ce bout, sous la forme « {1}.ROOT\MEDIA\0000 ».
const OWNER: PROPERTYKEY = key(0xb3f8fa53_0004_438e_9003_51a46e139bfc, 2);

fn read(dev: &IMMDevice, k: &PROPERTYKEY) -> Result<String> {
    unsafe {
        let v = dev.OpenPropertyStore(STGM_READ)?.GetValue(k)?;
        let p = PropVariantToStringAlloc(&v)?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        Ok(s)
    }
}

fn write(dev: &IMMDevice, k: &PROPERTYKEY, text: &str) -> Result<()> {
    unsafe {
        let w = bytes(text, 1);
        let p = CoTaskMemAlloc(w.len()) as *mut u8;
        if p.is_null() {
            return Err(windows::Win32::Foundation::E_OUTOFMEMORY.into());
        }
        std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
        let mut v = PROPVARIANT::default();
        (*v.Anonymous.Anonymous).vt = VT_LPWSTR;
        (*v.Anonymous.Anonymous).Anonymous.pwszVal = PWSTR(p as _);
        let store = dev.OpenPropertyStore(STGM_READWRITE)?;
        store.SetValue(k, &v)?;
        store.Commit()
    }
}

/// Windows crée les deux bouts un instant après le pilote : on les attend pour les nommer.
fn name_endpoints(id: &str) -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let end = Instant::now() + Duration::from_secs(20);
        let suffix = format!(".{id}").to_lowercase();
        loop {
            let all = devices.EnumAudioEndpoints(eAll, DEVICE_STATE_ACTIVE)?;
            let ends: Vec<IMMDevice> = (0..all.GetCount()?)
                .filter_map(|i| all.Item(i).ok())
                .filter(|d| read(d, &OWNER).is_ok_and(|o| o.to_lowercase().ends_with(&suffix)))
                .collect();
            if ends.len() >= 2 {
                for d in &ends {
                    // Les identifiants commencent par {0.0.1 pour les entrées.
                    let p = d.GetId()?;
                    let capture = p.to_string().unwrap_or_default().starts_with("{0.0.1");
                    CoTaskMemFree(Some(p.0 as _));
                    write(d, &DEVICE_DESC, if capture { MIC } else { FEED })?;
                    if read(d, &INTERFACE_NAME).is_ok_and(|n| n != DEVICE_NAME) {
                        write(d, &INTERFACE_NAME, DEVICE_NAME)?;
                    }
                }
                return Ok(());
            }
            if Instant::now() > end {
                return Err(ERROR_NOT_FOUND.to_hresult().into());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

/// Sorties et entrées par défaut de Windows. Un périphérique neuf prend leur place :
/// sans cela, le son du PC partirait dans le micro au lieu des enceintes.
struct Defaults {
    devices: IMMDeviceEnumerator,
    before: Vec<(EDataFlow, ERole, String)>,
}

impl Defaults {
    fn read() -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let mut before = vec![];
            for flow in [eRender, eCapture] {
                for role in [eConsole, eMultimedia, eCommunications] {
                    before.extend(Self::current(&devices, flow, role).map(|id| (flow, role, id)));
                }
            }
            Ok(Self { devices, before })
        }
    }

    fn current(devices: &IMMDeviceEnumerator, flow: EDataFlow, role: ERole) -> Option<String> {
        unsafe {
            let p = devices.GetDefaultAudioEndpoint(flow, role).ok()?.GetId().ok()?;
            let id = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as _));
            id
        }
    }

    /// Windows peut changer d'avis un peu après l'arrivée du périphérique : on surveille.
    fn keep(&self) {
        for _ in 0..12 {
            std::thread::sleep(Duration::from_millis(250));
            for (flow, role, id) in &self.before {
                if Self::current(&self.devices, *flow, *role).is_some_and(|now| now != *id) {
                    let _ = set_default(id, *role);
                }
            }
        }
    }
}

/// Windows n'a pas de fonction documentée pour cela. Celle-ci, `IPolicyConfig`, est
/// celle de son propre panneau de son ; en cas d'échec, l'utilisateur garde ce panneau.
fn set_default(id: &str, role: ERole) -> Result<()> {
    const CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const POLICY: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
    /// Après les 3 méthodes d'IUnknown et 10 autres.
    const SET_DEFAULT_ENDPOINT: usize = 13;
    type SetDefault = unsafe extern "system" fn(*mut std::ffi::c_void, PCWSTR, ERole) -> HRESULT;
    unsafe {
        let client: IUnknown = CoCreateInstance(&CLIENT, None, CLSCTX_ALL)?;
        let mut policy = std::ptr::null_mut();
        client.query(&POLICY, &mut policy).ok()?;
        let policy = IUnknown::from_raw(policy);
        let table = *(policy.as_raw() as *const *const *const std::ffi::c_void);
        let call: SetDefault = std::mem::transmute(*table.add(SET_DEFAULT_ENDPOINT));
        let id = HSTRING::from(id);
        call(policy.as_raw(), PCWSTR(id.as_ptr()), role).ok()
    }
}

fn save_state(id: &str) -> Result<()> {
    unsafe {
        let mut k = HKEY::default();
        RegCreateKeyExW(HKEY_LOCAL_MACHINE, STATE_KEY, None, None, REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut k, None).ok()?;
        let r = RegSetValueExW(k, w!("Device"), None, REG_SZ, Some(&bytes(id, 1)));
        let _ = RegCloseKey(k);
        r.ok()
    }
}

fn owned_device() -> Option<String> {
    let mut buf = [0u8; 512];
    let mut len = buf.len() as u32;
    let r = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, STATE_KEY, w!("Device"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut len))
    };
    (r == ERROR_SUCCESS).then(|| wide(&buf[..len as usize]).trim_end_matches('\0').to_string())
}

fn remove() -> Result<i32> {
    let Some(id) = owned_device() else { return Ok(0) };
    let mut reboot = false;
    let set = Devices::ours()?;
    let mut others = false;
    let mut inf = None;
    for (d, i) in set.iter() {
        if !i.eq_ignore_ascii_case(&id) {
            others = true;
            continue;
        }
        unsafe {
            inf = driver_package(set.0, &d);
            let mut needs = windows::core::BOOL(0);
            DiUninstallDevice(windows::Win32::Foundation::HWND::default(), set.0, &d, 0, Some(&mut needs))?;
            reboot |= needs.as_bool();
        }
    }
    unsafe {
        // Le paquet reste si un autre logiciel s'en sert.
        if let Some(inf) = inf.filter(|_| !others) {
            let _ = SetupUninstallOEMInfW(&HSTRING::from(inf), 0, None);
        }
        let _ = RegDeleteKeyW(HKEY_LOCAL_MACHINE, STATE_KEY);
    }
    Ok(if reboot { REBOOT } else { 0 })
}

/// Nom que Windows a donné au paquet du pilote (« oem12.inf »).
fn driver_package(set: HDEVINFO, d: &SP_DEVINFO_DATA) -> Option<String> {
    unsafe {
        let k = SetupDiOpenDevRegKey(set, d, DICS_FLAG_GLOBAL.0, 0, DIREG_DRV, KEY_READ.0).ok()?;
        let mut buf = [0u8; 512];
        let mut len = buf.len() as u32;
        let r = RegQueryValueExW(k, w!("InfPath"), None, None, Some(buf.as_mut_ptr()), Some(&mut len));
        let _ = RegCloseKey(k);
        (r == ERROR_SUCCESS).then(|| wide(&buf[..len as usize]).trim_end_matches('\0').to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_what_the_audio_side_looks_for() {
        assert_eq!(format!("{MIC} ({DEVICE_NAME})"), openamp_audio::MIC_NAME);
        assert_eq!(format!("{FEED} ({DEVICE_NAME})"), openamp_audio::FEED_NAME);
    }

    #[test]
    fn registry_text_round_trips() {
        assert_eq!(wide(&bytes("Entrée", 2)), "Entrée\0\0");
    }
}

//! Volume du bandeau Songsterr.
//!
//! WebView2 n'a pas de réglage de volume, seulement une coupure. Son son passe par une
//! session audio Windows, celle d'un sous-processus du navigateur de la vue web.
//! On règle donc le volume de ces sessions, comme le mélangeur de volume de Windows.
//! Une session n'existe qu'une fois le son lancé : un fil la cherche à intervalles
//! réguliers et lui applique le volume voulu.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use windows::core::Interface;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::{
    eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

/// Volume voulu, de 0 à 1, partagé avec le fil qui l'applique.
#[derive(Clone)]
pub struct WebVolume(Arc<AtomicU32>);

impl WebVolume {
    /// Lance le fil qui applique le volume aux sessions audio de la vue web.
    /// `browser` : numéro du processus navigateur de la vue web.
    pub fn start(volume: f32, browser: u32) -> Self {
        let me = Self(Arc::new(AtomicU32::new(volume.to_bits())));
        let shared = me.clone();
        std::thread::Builder::new()
            .name("songsterr-volume".into())
            .spawn(move || {
                // SAFETY: initialisation COM du fil, une seule fois.
                if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
                    return;
                }
                loop {
                    let _ = apply(shared.get(), browser);
                    std::thread::sleep(Duration::from_millis(400));
                }
            })
            .ok();
        me
    }

    pub fn set(&self, volume: f32) {
        self.0.store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

/// Le processus `root` et ceux qu'il a lancés, directement ou non.
fn descendants(root: u32) -> HashSet<u32> {
    let mut parent = HashMap::new();
    // SAFETY: instantané des processus, refermé avant de sortir.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return HashSet::new();
        };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            parent.insert(e.th32ProcessID, e.th32ParentProcessID);
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    let mut ours = HashSet::from([root]);
    for &pid in parent.keys() {
        let mut p = pid;
        // Remonte la parenté ; la limite évite une boucle si un numéro a été réutilisé.
        for _ in 0..8 {
            match parent.get(&p) {
                Some(&up) if up == root => {
                    ours.insert(pid);
                    break;
                }
                Some(&up) if up != 0 && up != p => p = up,
                _ => break,
            }
        }
    }
    ours
}

fn apply(volume: f32, browser: u32) -> windows::core::Result<()> {
    let ours = descendants(browser);
    // SAFETY: appels COM sur un fil initialisé ; les interfaces se libèrent seules.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let list = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for d in 0..list.GetCount()? {
            let Ok(device) = list.Item(d) else { continue };
            let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(sessions) = manager.GetSessionEnumerator() else { continue };
            for s in 0..sessions.GetCount().unwrap_or(0) {
                let Ok(session) = sessions.GetSession(s) else { continue };
                let Ok(control) = session.cast::<IAudioSessionControl2>() else { continue };
                if !control.GetProcessId().is_ok_and(|pid| ours.contains(&pid)) {
                    continue;
                }
                if let Ok(simple) = session.cast::<ISimpleAudioVolume>() {
                    if simple.GetMasterVolume().is_ok_and(|v| (v - volume).abs() > 0.001) {
                        let _ = simple.SetMasterVolume(volume, std::ptr::null());
                    }
                }
            }
        }
    }
    Ok(())
}

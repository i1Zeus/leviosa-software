//! Windows Core Audio. Every COM object is released automatically when dropped.
use std::ffi::c_void;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::core::{GUID, HRESULT, PCWSTR, Result, interface};
use windows_core::{IUnknown, IUnknown_Vtbl};

/// Undocumented interface used by the Windows Sound panel to change the default device.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn get_mix_format(&self) -> HRESULT;
    fn get_device_format(&self) -> HRESULT;
    fn reset_device_format(&self) -> HRESULT;
    fn set_device_format(&self) -> HRESULT;
    fn get_processing_period(&self) -> HRESULT;
    fn set_processing_period(&self) -> HRESULT;
    fn get_share_mode(&self) -> HRESULT;
    fn set_share_mode(&self) -> HRESULT;
    fn get_property_value(&self) -> HRESULT;
    fn set_property_value(&self) -> HRESULT;
    fn set_default_endpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}
const POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[derive(Clone)]
pub struct Device {
    pub id: String,
    pub name: String,
}

pub struct Endpoint {
    pub id: String,
    pub name: String,
    volume: IAudioEndpointVolume,
}

impl Endpoint {
    /// None once the device has gone away.
    pub fn muted(&self) -> Option<bool> {
        unsafe { self.volume.GetMute().ok().map(|m| m.as_bool()) }
    }
    pub fn set_muted(&self, muted: bool) {
        let _ = unsafe { self.volume.SetMute(muted, std::ptr::null()) };
    }
    /// 0 to 100
    pub fn level(&self) -> f32 {
        unsafe { self.volume.GetMasterVolumeLevelScalar().unwrap_or(0.0) * 100.0 }
    }
    pub fn set_level(&self, percent: f32) {
        let _ = unsafe { self.volume.SetMasterVolumeLevelScalar(percent.clamp(0.0, 100.0) / 100.0, std::ptr::null()) };
    }
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn describe(device: &IMMDevice) -> Result<Device> {
    unsafe {
        let raw = device.GetId()?;
        let id = raw.to_string().unwrap_or_default();
        CoTaskMemFree(Some(raw.0 as *const c_void));
        let store = device.OpenPropertyStore(STGM_READ)?;
        let name = store.GetValue(&PKEY_Device_FriendlyName)?.to_string();
        Ok(Device { id, name })
    }
}

fn active(flow: EDataFlow) -> Result<Vec<(Device, IMMDevice)>> {
    unsafe {
        let all = enumerator()?.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        (0..all.GetCount()?)
            .map(|i| {
                let device = all.Item(i)?;
                Ok((describe(&device)?, device))
            })
            .collect()
    }
}

pub fn list(flow: EDataFlow) -> Result<Vec<Device>> {
    Ok(active(flow)?.into_iter().map(|(d, _)| d).collect())
}

fn open(info: Device, device: &IMMDevice) -> Result<Endpoint> {
    Ok(Endpoint { id: info.id, name: info.name, volume: unsafe { device.Activate(CLSCTX_ALL, None)? } })
}

/// The first active device whose name contains `part`.
pub fn find(flow: EDataFlow, part: &str) -> Option<Endpoint> {
    let (info, device) = active(flow).ok()?.into_iter().find(|(d, _)| d.name.contains(part))?;
    open(info, &device).ok()
}

pub fn default_id(flow: EDataFlow) -> Option<String> {
    unsafe {
        let device = enumerator().ok()?.GetDefaultAudioEndpoint(flow, eConsole).ok()?;
        describe(&device).ok().map(|d| d.id)
    }
}

pub fn set_default(id: &str) -> Result<()> {
    let wide: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)?;
        for role in [eConsole, eMultimedia, eCommunications] {
            policy.set_default_endpoint(PCWSTR(wide.as_ptr()), role).ok()?;
        }
    }
    Ok(())
}

/// The Leviosa if it is connected, otherwise the default microphone.
pub fn mic() -> Option<Endpoint> {
    find(eCapture, "Leviosa").or_else(|| {
        let device = unsafe { enumerator().ok()?.GetDefaultAudioEndpoint(eCapture, eConsole).ok()? };
        open(describe(&device).ok()?, &device).ok()
    })
}

/// Mutes or unmutes every connected microphone.
pub fn set_all_muted(muted: bool) {
    for (info, device) in active(eCapture).unwrap_or_default() {
        if let Ok(endpoint) = open(info, &device) {
            endpoint.set_muted(muted);
        }
    }
}

/// The device object for a microphone id, or the default output when `flow` is render.
pub fn device(flow: EDataFlow, id: Option<&str>) -> Result<IMMDevice> {
    unsafe {
        match id {
            Some(id) => {
                let wide: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
                enumerator()?.GetDevice(PCWSTR(wide.as_ptr()))
            }
            None => enumerator()?.GetDefaultAudioEndpoint(flow, eConsole),
        }
    }
}

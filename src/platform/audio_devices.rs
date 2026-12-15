//! WASAPI audio output device enumeration and default endpoint switching.
//!
//! Uses `IMMDeviceEnumerator` for active render devices, raw COM vtable calls for
//! `IMMDevice::OpenPropertyStore` / `IPropertyStore::GetValue` (so no extra `windows`
//! Cargo feature is required), and `CPolicyConfigClient` / `IPolicyConfig` to switch
//! the system default output.

#[derive(Debug, Clone, PartialEq)]
pub struct AudioOutputDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Filter out invalid/duplicate entries and order devices with the default output first,
/// followed by remaining devices sorted case-insensitively by friendly name.
pub fn normalize_devices(devices: Vec<AudioOutputDevice>) -> Vec<AudioOutputDevice> {
    let mut out: Vec<AudioOutputDevice> = Vec::with_capacity(devices.len());
    for dev in devices {
        let id = dev.id.trim().to_string();
        let name = dev.name.trim().to_string();
        if id.is_empty() || name.is_empty() {
            continue;
        }
        if let Some(existing) = out.iter_mut().find(|d| d.id == id) {
            if dev.is_default {
                existing.is_default = true;
            }
            continue;
        }
        out.push(AudioOutputDevice {
            id,
            name,
            is_default: dev.is_default,
        });
    }
    out.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

#[cfg(windows)]
struct ComPtrGuard(*mut std::ffi::c_void);

#[cfg(windows)]
impl Drop for ComPtrGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                type ReleaseFn = unsafe extern "system" fn(*mut std::ffi::c_void) -> u32;
                let vtbl = *(self.0 as *const *const *const std::ffi::c_void);
                let release: ReleaseFn = std::mem::transmute(*vtbl.add(2));
                let _ = release(self.0);
            }
        }
    }
}

/// Read `PKEY_Device_FriendlyName` from an `IMMDevice` via raw COM vtable calls
/// (`IMMDevice::OpenPropertyStore` slot 4, `IPropertyStore::GetValue` slot 5).
#[cfg(windows)]
unsafe fn read_device_friendly_name(dev: &windows::Win32::Media::Audio::IMMDevice) -> Option<String> {
    use std::ffi::c_void;
    use windows::core::{GUID, HRESULT, Interface, PCWSTR};
    use windows::Win32::System::Com::STGM_READ;

    const VT_LPWSTR: u16 = 31;

    #[repr(C)]
    struct RawPropertyKey {
        fmtid: GUID,
        pid: u32,
    }

    #[repr(C)]
    struct RawPropVariant {
        vt: u16,
        reserved1: u16,
        reserved2: u16,
        reserved3: u16,
        ptr: *mut u16,
        _pad: usize,
    }

    #[link(name = "ole32")]
    extern "system" {
        fn PropVariantClear(pvar: *mut RawPropVariant) -> HRESULT;
    }

    // PKEY_Device_FriendlyName = {a45c254e-df1c-4efd-8020-67d146a850e0}, 14
    const PKEY_DEVICE_FRIENDLY_NAME: RawPropertyKey = RawPropertyKey {
        fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
        pid: 14,
    };

    let dev_ptr = Interface::as_raw(dev);
    if dev_ptr.is_null() {
        return None;
    }

    type OpenPropertyStoreFn =
        unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT;
    let dev_vtbl = *(dev_ptr as *const *const *const c_void);
    let open_prop_store: OpenPropertyStoreFn = std::mem::transmute(*dev_vtbl.add(4));

    let mut store_ptr: *mut c_void = std::ptr::null_mut();
    let hr = open_prop_store(dev_ptr, STGM_READ.0, &mut store_ptr);
    if hr.is_err() || store_ptr.is_null() {
        return None;
    }
    let _store_guard = ComPtrGuard(store_ptr);

    type GetValueFn = unsafe extern "system" fn(
        *mut c_void,
        *const RawPropertyKey,
        *mut RawPropVariant,
    ) -> HRESULT;
    let store_vtbl = *(store_ptr as *const *const *const c_void);
    let get_value: GetValueFn = std::mem::transmute(*store_vtbl.add(5));

    let mut pv = RawPropVariant {
        vt: 0,
        reserved1: 0,
        reserved2: 0,
        reserved3: 0,
        ptr: std::ptr::null_mut(),
        _pad: 0,
    };
    let hr = get_value(store_ptr, &PKEY_DEVICE_FRIENDLY_NAME, &mut pv);
    if hr.is_err() {
        return None;
    }

    let name = if pv.vt == VT_LPWSTR && !pv.ptr.is_null() {
        PCWSTR(pv.ptr).to_string().ok()
    } else {
        None
    };

    let _ = PropVariantClear(&mut pv);
    name
}

/// Enumerate active WASAPI audio render (output) endpoints, marking the current default.
#[cfg(windows)]
pub fn list_output_devices() -> Vec<AudioOutputDevice> {
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED,
    };

    unsafe {
        let co_res = CoInitializeEx(None, COINIT_MULTITHREADED);
        if co_res.is_err() && co_res != RPC_E_CHANGED_MODE {
            return Vec::new();
        }
        let should_uninit = co_res.is_ok();

        let devices = (|| -> windows::core::Result<Vec<AudioOutputDevice>> {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;

            let default_id = enumerator
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .ok()
                .and_then(|dev| {
                    let pwstr = dev.GetId().ok()?;
                    let id = pwstr.to_string().ok();
                    CoTaskMemFree(Some(pwstr.0 as *const _));
                    id
                })
                .unwrap_or_default();

            let collection = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            let count = collection.GetCount()?;
            let mut out = Vec::with_capacity(count as usize);

            for i in 0..count {
                let Ok(dev) = collection.Item(i) else {
                    continue;
                };
                let Ok(pwstr) = dev.GetId() else {
                    continue;
                };
                let id = pwstr.to_string().unwrap_or_default();
                CoTaskMemFree(Some(pwstr.0 as *const _));
                if id.is_empty() {
                    continue;
                }

                let name = read_device_friendly_name(&dev).unwrap_or_default();
                let friendly = if name.trim().is_empty() {
                    id.clone()
                } else {
                    name
                };

                out.push(AudioOutputDevice {
                    is_default: !default_id.is_empty() && id == default_id,
                    id,
                    name: friendly,
                });
            }

            Ok(normalize_devices(out))
        })();

        if should_uninit {
            CoUninitialize();
        }

        devices.unwrap_or_default()
    }
}

#[cfg(not(windows))]
pub fn list_output_devices() -> Vec<AudioOutputDevice> {
    Vec::new()
}

/// Set the default Windows audio render device across Console, Multimedia, and Communications roles
/// via `CPolicyConfigClient` (`IPolicyConfig::SetDefaultEndpoint`, vtable slot 13).
#[cfg(windows)]
pub fn set_default_output_device(device_id: &str) -> Result<(), String> {
    use std::ffi::c_void;
    use windows::core::{GUID, HRESULT, Interface, IUnknown, PCWSTR};
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::Media::Audio::{eCommunications, eConsole, eMultimedia, ERole};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    if device_id.trim().is_empty() {
        return Err("device_id is empty".to_string());
    }

    // CPolicyConfigClient CLSID: {870af99c-171d-4f9e-af0d-e63df40c2bc9}
    const CLSID_POLICY_CONFIG_CLIENT: GUID =
        GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    // IPolicyConfig IID: {f8679f50-850a-41cf-9c72-430f290290c8}
    const IID_IPOLICY_CONFIG: GUID =
        GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

    unsafe {
        let co_res = CoInitializeEx(None, COINIT_MULTITHREADED);
        if co_res.is_err() && co_res != RPC_E_CHANGED_MODE {
            return Err(format!("CoInitializeEx failed: {co_res}"));
        }
        let should_uninit = co_res.is_ok();

        let res = (|| -> Result<(), String> {
            let unknown: IUnknown =
                CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)
                    .map_err(|e| format!("CoCreateInstance(CPolicyConfigClient) failed: {e}"))?;

            let mut policy_ptr: *mut c_void = std::ptr::null_mut();
            let qi_hr = (Interface::vtable(&unknown).QueryInterface)(
                Interface::as_raw(&unknown),
                &IID_IPOLICY_CONFIG,
                &mut policy_ptr,
            );
            if qi_hr.is_err() || policy_ptr.is_null() {
                return Err(format!("QueryInterface(IPolicyConfig) failed: {qi_hr}"));
            }
            let _guard = ComPtrGuard(policy_ptr);

            type SetDefaultEndpointFn =
                unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT;
            let vtbl = *(policy_ptr as *const *const *const c_void);
            let set_default_endpoint: SetDefaultEndpointFn = std::mem::transmute(*vtbl.add(13));

            let wide: Vec<u16> = device_id
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let pcwstr = PCWSTR(wide.as_ptr());

            for role in [eConsole, eMultimedia, eCommunications] {
                let hr = set_default_endpoint(policy_ptr, pcwstr, role);
                if hr.is_err() {
                    return Err(format!(
                        "SetDefaultEndpoint(role={}) failed: {hr}",
                        role.0
                    ));
                }
            }
            Ok(())
        })();

        if should_uninit {
            CoUninitialize();
        }

        res
    }
}

#[cfg(not(windows))]
pub fn set_default_output_device(_device_id: &str) -> Result<(), String> {
    Err("Audio device switching is only supported on Windows".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(id: &str, name: &str, is_default: bool) -> AudioOutputDevice {
        AudioOutputDevice {
            id: id.to_string(),
            name: name.to_string(),
            is_default,
        }
    }

    #[test]
    fn normalize_devices_puts_default_first_and_sorts_case_insensitively() {
        let input = vec![
            dev("id-3", "Speakers (Realtek)", false),
            dev("id-1", "airpods pro", false),
            dev("id-2", "Headphones (USB)", true),
            dev("", "Invalid Empty Id", false),
            dev("id-4", "   ", false),
            dev("id-3", "Speakers (Realtek)", false), // duplicate
        ];
        let got = normalize_devices(input);
        let names: Vec<(&str, bool)> = got
            .iter()
            .map(|d| (d.name.as_str(), d.is_default))
            .collect();
        assert_eq!(
            names,
            vec![
                ("Headphones (USB)", true),
                ("airpods pro", false),
                ("Speakers (Realtek)", false),
            ]
        );
    }

    #[test]
    fn set_default_rejects_empty_device_id() {
        assert!(set_default_output_device("").is_err());
        assert!(set_default_output_device("   ").is_err());
    }
}

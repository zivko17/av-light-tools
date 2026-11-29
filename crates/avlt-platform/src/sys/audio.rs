//! `sys audio` (Audio.ps1): active playback and recording devices, the defaults, and the
//! default output's volume and mute state, through Core Audio (no AudioDeviceCmdlets).

use avlt_core::sys::model::AudioReport;

use crate::Result;

/// Active endpoints of both directions (sorted by name) and the default output volume.
pub fn audio_devices() -> Result<AudioReport> {
    let mut report = imp::audio_devices()?;
    report.playback.sort_by_key(|d| d.name.to_lowercase());
    report.recording.sort_by_key(|d| d.name.to_lowercase());
    Ok(report)
}

#[cfg(windows)]
mod imp {
    use avlt_core::sys::audio_format::parse_wave_format;
    use avlt_core::sys::model::{AudioDevice, AudioFlow, AudioFormat, AudioReport};
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        DEVICE_STATE_ACTIVE, EDataFlow, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
        PKEY_AudioEngine_DeviceFormat, eCapture, eConsole, eRender,
    };
    use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToBSTR};
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize, STGM_READ,
    };

    use windows::Win32::System::Variant::VT_BLOB;
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;

    use crate::{Error, Result};

    fn fail(what: &str) -> impl Fn(windows::core::Error) -> Error + '_ {
        move |e| Error::Other(format!("Core Audio {what}: {}", e.message().trim()))
    }

    /// Endpoint id string (freed with CoTaskMemFree).
    fn device_id(dev: &IMMDevice) -> Option<String> {
        // SAFETY: GetId returns a CoTaskMemAlloc'd string, copied then freed once.
        unsafe {
            let p = dev.GetId().ok()?;
            let id = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            id
        }
    }

    fn friendly_name(store: &IPropertyStore) -> Option<String> {
        // SAFETY: the PROPVARIANT returned by GetValue is owned here and cleared once.
        unsafe {
            let mut pv = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
            let name = PropVariantToBSTR(&pv).ok().map(|b| b.to_string());
            let _ = PropVariantClear(&mut pv);
            name
        }
    }

    /// Shared-mode engine format from the endpoint's `PKEY_AudioEngine_DeviceFormat`
    /// (a VT_BLOB holding a WAVEFORMATEX).
    fn device_format(store: &IPropertyStore) -> Option<AudioFormat> {
        // SAFETY: the PROPVARIANT from GetValue is owned here and cleared exactly once.
        // For VT_BLOB, `pBlobData` is valid for `cbSize` bytes until PropVariantClear, and
        // the bytes are copied into an owned Vec before that call.
        unsafe {
            let mut pv = store.GetValue(&PKEY_AudioEngine_DeviceFormat).ok()?;
            let inner = &pv.Anonymous.Anonymous;
            let bytes = if inner.vt == VT_BLOB {
                let blob = inner.Anonymous.blob;
                (!blob.pBlobData.is_null() && blob.cbSize > 0).then(|| {
                    std::slice::from_raw_parts(blob.pBlobData, blob.cbSize as usize).to_vec()
                })
            } else {
                None
            };
            let _ = PropVariantClear(&mut pv);
            parse_wave_format(&bytes?)
        }
    }

    fn endpoint_volume(dev: &IMMDevice) -> (Option<f64>, Option<bool>) {
        // SAFETY: COM calls on a live endpoint; the interface is released on drop.
        unsafe {
            let Ok(v) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
                return (None, None);
            };
            (
                v.GetMasterVolumeLevelScalar()
                    .ok()
                    .map(|s| (f64::from(s) * 100.0).round()),
                v.GetMute().ok().map(|b| b.as_bool()),
            )
        }
    }

    fn endpoints(
        enumerator: &IMMDeviceEnumerator,
        flow: AudioFlow,
        data_flow: EDataFlow,
    ) -> Result<Vec<AudioDevice>> {
        // SAFETY: COM calls on a live enumerator; results are owned COM pointers.
        unsafe {
            let default_id = enumerator
                .GetDefaultAudioEndpoint(data_flow, eConsole)
                .ok()
                .and_then(|d| device_id(&d));
            let collection = enumerator
                .EnumAudioEndpoints(data_flow, DEVICE_STATE_ACTIVE)
                .map_err(fail("endpoint list"))?;
            let count = collection.GetCount().map_err(fail("endpoint count"))?;
            let mut out = Vec::new();
            for i in 0..count {
                let Ok(dev) = collection.Item(i) else {
                    continue;
                };
                let id = device_id(&dev).unwrap_or_default();
                let store = dev.OpenPropertyStore(STGM_READ).ok();
                let (volume_pct, muted) = endpoint_volume(&dev);
                out.push(AudioDevice {
                    name: store
                        .as_ref()
                        .and_then(friendly_name)
                        .unwrap_or_else(|| "(unnamed device)".into()),
                    flow,
                    default: default_id.as_deref() == Some(id.as_str()),
                    id,
                    format: store.as_ref().and_then(device_format),
                    volume_pct,
                    muted,
                });
            }
            Ok(out)
        }
    }

    /// Balances a successful `CoInitializeEx` (S_OK or S_FALSE) with `CoUninitialize`.
    /// Declared before any interface so it drops after all of them.
    struct ComGuard(bool);

    impl ComGuard {
        fn init() -> ComGuard {
            // Without the pin, this thread's CoUninitialize could tear down an MTA that
            // other threads' live COM objects (WMI connections) depend on.
            crate::com::pin_mta();
            // SAFETY: plain call; RPC_E_CHANGED_MODE (another apartment model already
            // set on this thread) is fine for Core Audio and must not be uninitialised.
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            ComGuard(hr.is_ok())
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: pairs the successful CoInitializeEx of `init`.
                unsafe { CoUninitialize() };
            }
        }
    }

    pub fn audio_devices() -> Result<AudioReport> {
        let _com = ComGuard::init();
        // SAFETY: COM is initialised for this thread by `_com`; every interface below is
        // released when it goes out of scope, before `_com`.
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .map_err(fail("device enumerator"))?;
            let playback = endpoints(&enumerator, AudioFlow::Playback, eRender)?;
            let recording = endpoints(&enumerator, AudioFlow::Recording, eCapture)?;
            let volume: Option<IAudioEndpointVolume> = enumerator
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .ok()
                .and_then(|d| d.Activate(CLSCTX_ALL, None).ok());
            Ok(AudioReport {
                playback,
                recording,
                default_volume_pct: volume
                    .as_ref()
                    .and_then(|v| v.GetMasterVolumeLevelScalar().ok())
                    .map(|s| (f64::from(s) * 100.0).round()),
                default_muted: volume
                    .as_ref()
                    .and_then(|v| v.GetMute().ok())
                    .map(|b| b.as_bool()),
            })
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use avlt_core::sys::model::AudioReport;

    use crate::{Error, Result};

    pub fn audio_devices() -> Result<AudioReport> {
        Err(Error::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn lists_endpoints_consistently() {
        // CI runners have no audio hardware (and maybe no audio service): only check
        // consistency when Core Audio answers.
        let Ok(r) = audio_devices() else { return };
        assert!(r.playback.iter().filter(|d| d.default).count() <= 1);
        assert!(r.recording.iter().filter(|d| d.default).count() <= 1);
        assert!(
            r.default_volume_pct
                .is_none_or(|v| (0.0..=100.0).contains(&v))
        );
        if r.playback.is_empty() {
            assert_eq!(r.default_volume_pct, None);
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn unsupported_elsewhere() {
        assert!(matches!(audio_devices(), Err(crate::Error::Unsupported)));
    }
}

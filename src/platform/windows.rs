use std::sync::Arc;

#[cfg(any(not(target_os = "windows"), test))]
use std::future::ready;

#[cfg(target_os = "windows")]
use std::thread;

#[cfg(target_os = "windows")]
use tokio::sync::oneshot;
#[cfg(target_os = "windows")]
use windows::{
    Security::Authorization::AppCapabilityAccess::{AppCapability, AppCapabilityAccessStatus},
    Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS},
        Storage::Packaging::Appx::GetCurrentPackageFullName,
        System::{
            Registry::{
                HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
                RegGetValueW,
            },
            WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        },
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::{HSTRING, PCWSTR, w},
};

use crate::{
    backend::{BackendFuture, PermissionBackend},
    error::{ErrorKind, PermissionsError},
    permission::{Permission, Platform, supports},
    status::Status,
};

#[cfg_attr(not(any(target_os = "windows", test)), expect(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum RawStatus {
    Granted,
    Denied,
}

trait WindowsRaw: Send + Sync {
    fn privacy_enabled(
        &self,
        kind: Permission,
    ) -> BackendFuture<'_, Result<bool, PermissionsError>>;

    fn policy_locked(&self, kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>>;

    fn raw_status(
        &self,
        kind: Permission,
    ) -> BackendFuture<'_, Result<RawStatus, PermissionsError>>;

    fn raw_request(
        &self,
        kind: Permission,
    ) -> BackendFuture<'_, Result<RawStatus, PermissionsError>>;

    fn open_settings(&self, kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>>;
}

struct WindowsBridge<R: WindowsRaw> {
    raw: R,
}

impl<R: WindowsRaw> WindowsBridge<R> {
    fn new(raw: R) -> Self {
        Self { raw }
    }

    async fn resolve(&self, kind: Permission, prompt: bool) -> Result<Status, PermissionsError> {
        if !supports(Platform::Windows, kind) {
            return Err(PermissionsError::new(ErrorKind::UnsupportedPlatform));
        }
        if !self.raw.privacy_enabled(kind).await? {
            return Err(PermissionsError::new(ErrorKind::ServiceDisabled));
        }
        if self.raw.policy_locked(kind).await? {
            return Ok(Status::Restricted);
        }
        let raw = if prompt {
            self.raw.raw_request(kind).await?
        } else {
            self.raw.raw_status(kind).await?
        };
        match raw {
            RawStatus::Granted => Ok(Status::Granted),
            RawStatus::Denied => Ok(Status::Denied),
        }
    }
}

impl<R: WindowsRaw> PermissionBackend for WindowsBridge<R> {
    fn check(&self, kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>> {
        Box::pin(async move { self.resolve(kind, false).await })
    }

    fn request(&self, kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>> {
        Box::pin(async move { self.resolve(kind, true).await })
    }

    fn open_settings(&self, kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
        Box::pin(async move {
            if !supports(Platform::Windows, kind) {
                return Err(PermissionsError::new(ErrorKind::UnsupportedPlatform));
            }
            self.raw.open_settings(kind).await
        })
    }
}

#[cfg(target_os = "windows")]
struct ComGuard {
    should_uninit: bool,
}

#[cfg(target_os = "windows")]
impl ComGuard {
    fn new_multithreaded() -> Self {
        // SAFETY: Ok covers S_OK/S_FALSE, meaning this thread must call RoUninitialize.
        Self {
            should_uninit: unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok(),
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            // SAFETY: paired with the RoInitialize that set `should_uninit`.
            unsafe { RoUninitialize() };
        }
    }
}

#[cfg(target_os = "windows")]
fn capability_name(kind: Permission) -> &'static str {
    match kind {
        Permission::Camera => "webcam",
        Permission::Microphone => "microphone",
        Permission::Location => "location",
        _ => "",
    }
}

#[cfg(target_os = "windows")]
fn policy_value_name(kind: Permission) -> PCWSTR {
    match kind {
        Permission::Camera => w!("LetAppsAccessCamera"),
        Permission::Microphone => w!("LetAppsAccessMicrophone"),
        Permission::Location => w!("LetAppsAccessLocation"),
        _ => w!(""),
    }
}

#[cfg(target_os = "windows")]
fn settings_uri(kind: Permission) -> PCWSTR {
    match kind {
        Permission::Camera => w!("ms-settings:privacy-webcam"),
        Permission::Microphone => w!("ms-settings:privacy-microphone"),
        Permission::Location => w!("ms-settings:privacy-location"),
        _ => w!("ms-settings:privacy"),
    }
}

#[cfg(target_os = "windows")]
fn consent_subkey(kind: Permission) -> PCWSTR {
    match kind {
        Permission::Camera => {
            w!(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam"
            )
        }
        Permission::Microphone => {
            w!(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone"
            )
        }
        Permission::Location => {
            w!(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location"
            )
        }
        _ => w!(""),
    }
}

#[cfg(target_os = "windows")]
fn read_reg_string(root: HKEY, subkey: PCWSTR, value: PCWSTR) -> Option<String> {
    let mut buf = [0u16; 64];
    let mut bytes = (buf.len() * std::mem::size_of::<u16>()) as u32;
    // SAFETY: `buf` is valid writable memory of `bytes` bytes for RegGetValueW.
    let status = unsafe {
        RegGetValueW(
            root,
            subkey,
            value,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

#[cfg(target_os = "windows")]
fn read_reg_dword(root: HKEY, subkey: PCWSTR, value: PCWSTR) -> Option<u32> {
    let mut data = 0u32;
    let mut bytes = std::mem::size_of::<u32>() as u32;
    // SAFETY: `data` is a valid u32 pointer for `bytes` bytes.
    let status = unsafe {
        RegGetValueW(
            root,
            subkey,
            value,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut data).cast()),
            Some(&mut bytes),
        )
    };
    if status == ERROR_SUCCESS {
        Some(data)
    } else {
        None
    }
}

#[cfg(target_os = "windows")]
fn is_consent_denied(subkey: PCWSTR) -> bool {
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        if let Some(val) = read_reg_string(root, subkey, w!("Value"))
            && val.eq_ignore_ascii_case("Deny")
        {
            return true;
        }
    }
    false
}

#[cfg(target_os = "windows")]
fn check_privacy_enabled(kind: Permission) -> Result<bool, PermissionsError> {
    Ok(!is_consent_denied(consent_subkey(kind)))
}

#[cfg(target_os = "windows")]
fn check_policy_locked(kind: Permission) -> Result<bool, PermissionsError> {
    let policy_key = w!(r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy");
    let locked = read_reg_dword(HKEY_LOCAL_MACHINE, policy_key, policy_value_name(kind)) == Some(2);
    Ok(locked)
}

#[cfg(target_os = "windows")]
fn nonpackaged_consent_subkey(kind: Permission) -> PCWSTR {
    match kind {
        Permission::Camera => {
            w!(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam\NonPackaged"
            )
        }
        Permission::Microphone => {
            w!(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone\NonPackaged"
            )
        }
        Permission::Location => {
            w!(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location\NonPackaged"
            )
        }
        _ => w!(""),
    }
}

#[cfg(target_os = "windows")]
fn is_packaged() -> bool {
    let mut len = 0u32;
    // SAFETY: `len` is valid for write and `None` queries the required buffer size.
    let err = unsafe { GetCurrentPackageFullName(&raw mut len, None) };
    err == ERROR_INSUFFICIENT_BUFFER || err == ERROR_SUCCESS
}

#[cfg(target_os = "windows")]
fn consent_store_raw_status(kind: Permission) -> RawStatus {
    if is_consent_denied(nonpackaged_consent_subkey(kind)) {
        RawStatus::Denied
    } else {
        RawStatus::Granted
    }
}

#[cfg(target_os = "windows")]
fn check_raw_status(kind: Permission, prompt: bool) -> Result<RawStatus, PermissionsError> {
    if !is_packaged() {
        // Calling AppCapability::Create without MSIX package identity can access-violate in AppModel.
        return Ok(consent_store_raw_status(kind));
    }
    let _com = ComGuard::new_multithreaded();
    let cap_name = HSTRING::from(capability_name(kind));
    let Ok(capability) = AppCapability::Create(&cap_name) else {
        return Ok(RawStatus::Granted);
    };
    let Ok(access) = capability.CheckAccess() else {
        return Ok(RawStatus::Granted);
    };
    match access {
        AppCapabilityAccessStatus::Allowed => Ok(RawStatus::Granted),
        AppCapabilityAccessStatus::UserPromptRequired => {
            if !prompt {
                return Ok(RawStatus::Denied);
            }
            let Ok(operation) = capability.RequestAccessAsync() else {
                return Ok(RawStatus::Denied);
            };
            match operation.join() {
                Ok(AppCapabilityAccessStatus::Allowed) => Ok(RawStatus::Granted),
                Ok(_) => Ok(RawStatus::Denied),
                Err(err) => {
                    Err(PermissionsError::new(ErrorKind::Backend)
                        .with_status(i64::from(err.code().0)))
                }
            }
        }
        AppCapabilityAccessStatus::DeniedByUser | AppCapabilityAccessStatus::DeniedBySystem => {
            Ok(RawStatus::Denied)
        }
        AppCapabilityAccessStatus::NotDeclaredByApp => Ok(consent_store_raw_status(kind)),
        _ => Ok(RawStatus::Denied),
    }
}

#[cfg(target_os = "windows")]
fn run_blocking<R: Send + 'static>(
    work: impl FnOnce() -> Result<R, PermissionsError> + Send + 'static,
) -> BackendFuture<'static, Result<R, PermissionsError>> {
    let (sender, receiver) = oneshot::channel();
    let spawned = thread::Builder::new()
        .name("nsh-permissions-windows".to_owned())
        .spawn(move || {
            let _ = sender.send(work());
        });
    Box::pin(async move {
        if spawned.is_err() {
            return Err(PermissionsError::new(ErrorKind::Backend));
        }
        receiver
            .await
            .unwrap_or_else(|_| Err(PermissionsError::new(ErrorKind::Backend)))
    })
}

#[cfg(target_os = "windows")]
struct NativeWindowsRaw;

#[cfg(target_os = "windows")]
impl WindowsRaw for NativeWindowsRaw {
    fn privacy_enabled(
        &self,
        kind: Permission,
    ) -> BackendFuture<'_, Result<bool, PermissionsError>> {
        run_blocking(move || check_privacy_enabled(kind))
    }

    fn policy_locked(&self, kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>> {
        run_blocking(move || check_policy_locked(kind))
    }

    fn raw_status(
        &self,
        kind: Permission,
    ) -> BackendFuture<'_, Result<RawStatus, PermissionsError>> {
        run_blocking(move || check_raw_status(kind, false))
    }

    fn raw_request(
        &self,
        kind: Permission,
    ) -> BackendFuture<'_, Result<RawStatus, PermissionsError>> {
        run_blocking(move || check_raw_status(kind, true))
    }

    fn open_settings(&self, kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
        run_blocking(move || {
            let uri = settings_uri(kind);
            // SAFETY: null-terminated static PCWSTR strings are valid for ShellExecuteW.
            let result = unsafe { ShellExecuteW(None, w!("open"), uri, None, None, SW_SHOWNORMAL) };
            if (result.0 as isize) > 32 {
                Ok(())
            } else {
                Err(PermissionsError::new(ErrorKind::Backend))
            }
        })
    }
}

#[cfg(not(target_os = "windows"))]
struct HostRaw;

#[cfg(not(target_os = "windows"))]
impl WindowsRaw for HostRaw {
    fn privacy_enabled(
        &self,
        _kind: Permission,
    ) -> BackendFuture<'_, Result<bool, PermissionsError>> {
        unavailable()
    }

    fn policy_locked(
        &self,
        _kind: Permission,
    ) -> BackendFuture<'_, Result<bool, PermissionsError>> {
        unavailable()
    }

    fn raw_status(
        &self,
        _kind: Permission,
    ) -> BackendFuture<'_, Result<RawStatus, PermissionsError>> {
        unavailable()
    }

    fn raw_request(
        &self,
        _kind: Permission,
    ) -> BackendFuture<'_, Result<RawStatus, PermissionsError>> {
        unavailable()
    }

    fn open_settings(&self, _kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
        unavailable()
    }
}

#[cfg(not(target_os = "windows"))]
fn unavailable<T: 'static>() -> BackendFuture<'static, Result<T, PermissionsError>> {
    Box::pin(ready(Err(PermissionsError::new(
        ErrorKind::BridgeUnavailable,
    ))))
}

pub fn default_backend() -> Arc<dyn PermissionBackend> {
    #[cfg(target_os = "windows")]
    {
        Arc::new(WindowsBridge::new(NativeWindowsRaw))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Arc::new(WindowsBridge::new(HostRaw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Permission::*;
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    const WINDOWS_KINDS: [Permission; 3] = [Camera, Microphone, Location];

    #[derive(Clone)]
    struct Scripted {
        state: Arc<Mutex<ScriptedState>>,
    }

    struct ScriptedState {
        privacy_enabled: Result<bool, PermissionsError>,
        policy_locked: Result<bool, PermissionsError>,
        status: Result<RawStatus, PermissionsError>,
        settings: Result<(), PermissionsError>,
        privacy_calls: usize,
        policy_calls: usize,
        status_calls: usize,
    }

    impl Scripted {
        fn new(
            privacy_enabled: Result<bool, PermissionsError>,
            policy_locked: Result<bool, PermissionsError>,
            status: Result<RawStatus, PermissionsError>,
        ) -> Self {
            Self {
                state: Arc::new(Mutex::new(ScriptedState {
                    privacy_enabled,
                    policy_locked,
                    status,
                    settings: Ok(()),
                    privacy_calls: 0,
                    policy_calls: 0,
                    status_calls: 0,
                })),
            }
        }

        fn lock(&self) -> MutexGuard<'_, ScriptedState> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn set_settings(&self, result: Result<(), PermissionsError>) {
            self.lock().settings = result;
        }

        fn privacy_calls(&self) -> usize {
            self.lock().privacy_calls
        }

        fn policy_calls(&self) -> usize {
            self.lock().policy_calls
        }

        fn status_calls(&self) -> usize {
            self.lock().status_calls
        }
    }

    impl WindowsRaw for Scripted {
        fn privacy_enabled(
            &self,
            _kind: Permission,
        ) -> BackendFuture<'_, Result<bool, PermissionsError>> {
            let mut state = self.lock();
            state.privacy_calls += 1;
            let answer = state.privacy_enabled.clone();
            Box::pin(ready(answer))
        }

        fn policy_locked(
            &self,
            _kind: Permission,
        ) -> BackendFuture<'_, Result<bool, PermissionsError>> {
            let mut state = self.lock();
            state.policy_calls += 1;
            let answer = state.policy_locked.clone();
            Box::pin(ready(answer))
        }

        fn raw_status(
            &self,
            _kind: Permission,
        ) -> BackendFuture<'_, Result<RawStatus, PermissionsError>> {
            let mut state = self.lock();
            state.status_calls += 1;
            let answer = state.status.clone();
            Box::pin(ready(answer))
        }

        fn raw_request(
            &self,
            kind: Permission,
        ) -> BackendFuture<'_, Result<RawStatus, PermissionsError>> {
            self.raw_status(kind)
        }

        fn open_settings(
            &self,
            _kind: Permission,
        ) -> BackendFuture<'_, Result<(), PermissionsError>> {
            let answer = self.lock().settings.clone();
            Box::pin(ready(answer))
        }
    }

    #[tokio::test]
    async fn windows_privacy_disabled_reports_service_disabled() {
        let raw = Scripted::new(Ok(false), Ok(true), Ok(RawStatus::Granted));
        let bridge = WindowsBridge::new(raw.clone());
        for kind in WINDOWS_KINDS {
            assert_eq!(
                bridge.check(kind).await.unwrap_err().kind(),
                ErrorKind::ServiceDisabled,
                "{kind:?}"
            );
            assert_eq!(
                bridge.request(kind).await.unwrap_err().kind(),
                ErrorKind::ServiceDisabled,
                "{kind:?}"
            );
        }
        assert_eq!(raw.policy_calls(), 0);
        assert_eq!(raw.status_calls(), 0);
    }

    #[tokio::test]
    async fn windows_unsupported_kinds_are_coded() {
        let raw = Scripted::new(Ok(true), Ok(false), Ok(RawStatus::Granted));
        let bridge = WindowsBridge::new(raw.clone());
        for kind in [
            Photos,
            PhotosAddOnly,
            LocationAlways,
            LocationWhenInUse,
            Notifications,
            Bluetooth,
            Speech,
            Calendar,
            Contacts,
            Reminders,
            Motion,
            MediaLibrary,
            AppTrackingTransparency,
        ] {
            let error = bridge.check(kind).await.unwrap_err();
            assert_eq!(error.kind(), ErrorKind::UnsupportedPlatform, "{kind:?}");
            assert_eq!(error.code(), "ERR_PERMISSIONS_UNSUPPORTED_PLATFORM");
            let error = bridge.request(kind).await.unwrap_err();
            assert_eq!(error.kind(), ErrorKind::UnsupportedPlatform, "{kind:?}");
        }
        assert_eq!(raw.privacy_calls(), 0);
        assert_eq!(raw.policy_calls(), 0);
        assert_eq!(raw.status_calls(), 0);
    }

    #[tokio::test]
    async fn policy_locked_reports_restricted() {
        let raw = Scripted::new(Ok(true), Ok(true), Ok(RawStatus::Denied));
        let bridge = WindowsBridge::new(raw.clone());
        for kind in WINDOWS_KINDS {
            assert_eq!(bridge.check(kind).await, Ok(Status::Restricted), "{kind:?}");
        }
        assert_eq!(raw.status_calls(), 0);
    }

    #[tokio::test]
    async fn the_raw_answer_passes_through() {
        for kind in WINDOWS_KINDS {
            for (raw, status) in [
                (RawStatus::Granted, Status::Granted),
                (RawStatus::Denied, Status::Denied),
            ] {
                let bridge = WindowsBridge::new(Scripted::new(Ok(true), Ok(false), Ok(raw)));
                assert_eq!(bridge.check(kind).await, Ok(status), "{kind:?}/{raw:?}");
            }
        }
    }

    #[tokio::test]
    async fn request_answers_what_check_answers() {
        for (privacy, locked, status) in [
            (Ok(true), Ok(false), Ok(RawStatus::Granted)),
            (Ok(true), Ok(false), Ok(RawStatus::Denied)),
            (Ok(true), Ok(true), Ok(RawStatus::Denied)),
            (Ok(false), Ok(false), Ok(RawStatus::Granted)),
        ] {
            let bridge = WindowsBridge::new(Scripted::new(privacy, locked, status));
            assert_eq!(bridge.check(Location).await, bridge.request(Location).await);
        }
    }

    #[tokio::test]
    async fn open_settings_goes_through_the_seam() {
        let raw = Scripted::new(Ok(true), Ok(false), Ok(RawStatus::Granted));
        let bridge = WindowsBridge::new(raw.clone());
        for kind in WINDOWS_KINDS {
            bridge.open_settings(kind).await.unwrap();
        }
        raw.set_settings(Err(PermissionsError::new(ErrorKind::BridgeUnavailable)));
        for kind in WINDOWS_KINDS {
            assert_eq!(
                bridge.open_settings(kind).await.unwrap_err().kind(),
                ErrorKind::BridgeUnavailable,
                "{kind:?}"
            );
        }
        assert_eq!(
            bridge.open_settings(Photos).await.unwrap_err().kind(),
            ErrorKind::UnsupportedPlatform
        );
    }

    #[cfg(target_os = "windows")]
    #[tokio::test]
    async fn windows_checks_never_report_bridge_unavailable() {
        let backend = default_backend();
        for kind in WINDOWS_KINDS {
            if let Err(err) = backend.check(kind).await {
                assert_ne!(
                    err.kind(),
                    ErrorKind::BridgeUnavailable,
                    "{kind:?} reported BridgeUnavailable"
                );
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    #[tokio::test]
    async fn the_host_bridge_reports_itself_missing() {
        let backend = default_backend();
        assert_eq!(
            backend.check(Permission::Camera).await.unwrap_err().kind(),
            ErrorKind::BridgeUnavailable
        );
        assert_eq!(
            backend
                .request(Permission::Microphone)
                .await
                .unwrap_err()
                .kind(),
            ErrorKind::BridgeUnavailable
        );
        assert_eq!(
            backend
                .open_settings(Permission::Location)
                .await
                .unwrap_err()
                .kind(),
            ErrorKind::BridgeUnavailable
        );
    }

    #[tokio::test]
    async fn seam_errors_propagate_with_their_status() {
        let error = PermissionsError::new(ErrorKind::Backend).with_status(-2147024894);
        let bridge = WindowsBridge::new(Scripted::new(
            Err(error.clone()),
            Ok(false),
            Ok(RawStatus::Granted),
        ));
        let answered = bridge.check(Permission::Camera).await.unwrap_err();
        assert_eq!(answered.kind(), ErrorKind::Backend);
        assert_eq!(answered.status(), Some(-2147024894));
    }
}

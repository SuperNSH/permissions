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
    System::UserProfile::AdvertisingManager,
    UI::Notifications::{NotificationSetting, ToastNotificationManager},
    Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_NOT_FOUND, ERROR_SUCCESS},
        Storage::Packaging::Appx::GetCurrentPackageFullName,
        System::{
            Com::CoTaskMemFree,
            Registry::{
                HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
                RegGetValueW,
            },
            WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        },
        UI::{
            Shell::{GetCurrentProcessExplicitAppUserModelID, ShellExecuteW},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

use crate::{
    backend::{BackendFuture, PermissionBackend},
    error::{ErrorKind, PermissionsError},
    permission::Permission,
    status::Status,
};

#[cfg_attr(not(any(target_os = "windows", test)), expect(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum RawStatus {
    Granted,
    Denied,
    Undeclared,
}

#[cfg_attr(not(any(target_os = "windows", test)), expect(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToastSetting {
    Enabled,
    OffForApp,
    OffForUser,
    OffByPolicy,
    OffByManifest,
}

#[cfg_attr(not(any(target_os = "windows", test)), expect(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Consent {
    Given,
    Withheld,
    ForbiddenByPolicy,
}

#[cfg_attr(not(any(target_os = "windows", test)), expect(dead_code))]
#[derive(Debug)]
struct Capability {
    name: &'static str,
    policy: Option<&'static str>,
    page: &'static str,
    guards_desktop_apps: bool,
    needs_declaration: bool,
}

const WEBCAM: Capability = Capability {
    name: "webcam",
    policy: Some("LetAppsAccessCamera"),
    page: "ms-settings:privacy-webcam",
    guards_desktop_apps: true,
    needs_declaration: false,
};
const MICROPHONE: Capability = Capability {
    name: "microphone",
    policy: Some("LetAppsAccessMicrophone"),
    page: "ms-settings:privacy-microphone",
    guards_desktop_apps: true,
    needs_declaration: false,
};
const LOCATION: Capability = Capability {
    name: "location",
    policy: Some("LetAppsAccessLocation"),
    page: "ms-settings:privacy-location",
    guards_desktop_apps: true,
    needs_declaration: false,
};
const PICTURES: Capability = Capability {
    name: "picturesLibrary",
    policy: None,
    page: "ms-settings:privacy-pictures",
    guards_desktop_apps: false,
    needs_declaration: false,
};
const MUSIC: Capability = Capability {
    name: "musicLibrary",
    policy: None,
    page: "ms-settings:privacy-musiclibrary",
    guards_desktop_apps: false,
    needs_declaration: false,
};
const VIDEOS: Capability = Capability {
    name: "videosLibrary",
    policy: None,
    page: "ms-settings:privacy-videos",
    guards_desktop_apps: false,
    needs_declaration: false,
};
const CONTACTS: Capability = Capability {
    name: "contacts",
    policy: Some("LetAppsAccessContacts"),
    page: "ms-settings:privacy-contacts",
    guards_desktop_apps: false,
    needs_declaration: true,
};
const APPOINTMENTS: Capability = Capability {
    name: "appointments",
    policy: Some("LetAppsAccessCalendar"),
    page: "ms-settings:privacy-calendar",
    guards_desktop_apps: false,
    needs_declaration: true,
};
const TASKS: Capability = Capability {
    name: "userDataTasks",
    policy: Some("LetAppsAccessTasks"),
    page: "ms-settings:privacy-tasks",
    guards_desktop_apps: false,
    needs_declaration: true,
};
const ACTIVITY: Capability = Capability {
    name: "activity",
    policy: Some("LetAppsAccessMotion"),
    page: "ms-settings:privacy-motion",
    guards_desktop_apps: false,
    needs_declaration: false,
};
const RADIOS: Capability = Capability {
    name: "radios",
    policy: Some("LetAppsAccessRadios"),
    page: "ms-settings:privacy-radios",
    guards_desktop_apps: false,
    needs_declaration: false,
};

const NOTIFICATIONS_PAGE: &str = "ms-settings:notifications";
const SPEECH_PAGE: &str = "ms-settings:privacy-speech";
const ADVERTISING_PAGE: &str = "ms-settings:privacy-general";

fn capabilities(kind: Permission) -> &'static [Capability] {
    match kind {
        Permission::Camera => &[WEBCAM],
        Permission::Microphone | Permission::Speech => &[MICROPHONE],
        Permission::Location | Permission::LocationAlways | Permission::LocationWhenInUse => {
            &[LOCATION]
        }
        Permission::Photos | Permission::PhotosAddOnly => &[PICTURES],
        Permission::MediaLibrary => &[MUSIC, VIDEOS],
        Permission::Contacts => &[CONTACTS],
        Permission::Calendar => &[APPOINTMENTS],
        Permission::Reminders => &[TASKS],
        Permission::Motion => &[ACTIVITY],
        Permission::Bluetooth => &[RADIOS],
        Permission::Notifications | Permission::AppTrackingTransparency => &[],
    }
}

type Answer<'a, T> = BackendFuture<'a, Result<T, PermissionsError>>;

trait WindowsRaw: Send + Sync {
    fn packaged(&self) -> Answer<'_, bool>;

    fn privacy_enabled(&self, capability: &'static Capability) -> Answer<'_, bool>;

    fn policy_locked(&self, capability: &'static Capability) -> Answer<'_, bool>;

    fn raw_status(&self, capability: &'static Capability) -> Answer<'_, RawStatus>;

    fn raw_request(&self, capability: &'static Capability) -> Answer<'_, RawStatus>;

    fn toast_setting(&self) -> Answer<'_, ToastSetting>;

    fn speech_consent(&self) -> Answer<'_, Consent>;

    fn advertising_consent(&self) -> Answer<'_, Consent>;

    fn open_settings(&self, page: &'static str) -> Answer<'_, ()>;
}

struct WindowsBridge<R: WindowsRaw> {
    raw: R,
}

fn consented(consent: Consent) -> Status {
    match consent {
        Consent::Given => Status::Granted,
        Consent::Withheld => Status::Denied,
        Consent::ForbiddenByPolicy => Status::Restricted,
    }
}

impl<R: WindowsRaw> WindowsBridge<R> {
    fn new(raw: R) -> Self {
        Self { raw }
    }

    async fn resolve(&self, kind: Permission, prompt: bool) -> Result<Status, PermissionsError> {
        match kind {
            Permission::Notifications => self.notifications().await,
            Permission::AppTrackingTransparency => {
                Ok(consented(self.raw.advertising_consent().await?))
            }
            Permission::Speech => match self.switches(kind, prompt).await? {
                Status::Granted => Ok(consented(self.raw.speech_consent().await?)),
                refused => Ok(refused),
            },
            _ => self.switches(kind, prompt).await,
        }
    }

    async fn switches(&self, kind: Permission, prompt: bool) -> Result<Status, PermissionsError> {
        let packaged = self.raw.packaged().await?;
        for capability in capabilities(kind) {
            if !packaged && !capability.guards_desktop_apps {
                continue;
            }
            if !self.raw.privacy_enabled(capability).await? {
                return Err(PermissionsError::new(ErrorKind::ServiceDisabled));
            }
            if self.raw.policy_locked(capability).await? {
                return Ok(Status::Restricted);
            }
            let raw = if prompt {
                self.raw.raw_request(capability).await?
            } else {
                self.raw.raw_status(capability).await?
            };
            match raw {
                RawStatus::Granted => {}
                RawStatus::Denied => return Ok(Status::Denied),
                RawStatus::Undeclared => return Ok(Status::PermanentlyDenied),
            }
        }
        Ok(Status::Granted)
    }

    async fn notifications(&self) -> Result<Status, PermissionsError> {
        match self.raw.toast_setting().await? {
            ToastSetting::Enabled => Ok(Status::Granted),
            ToastSetting::OffForApp => Ok(Status::Denied),
            ToastSetting::OffForUser => Err(PermissionsError::new(ErrorKind::ServiceDisabled)),
            ToastSetting::OffByPolicy => Ok(Status::Restricted),
            ToastSetting::OffByManifest => Ok(Status::PermanentlyDenied),
        }
    }

    async fn settings_page(&self, kind: Permission) -> Result<&'static str, PermissionsError> {
        let usual = match kind {
            Permission::Notifications => return Ok(NOTIFICATIONS_PAGE),
            Permission::AppTrackingTransparency => return Ok(ADVERTISING_PAGE),
            Permission::Speech => SPEECH_PAGE,
            _ => capabilities(kind)
                .first()
                .map_or(NOTIFICATIONS_PAGE, |capability| capability.page),
        };
        for capability in capabilities(kind) {
            if !self.raw.privacy_enabled(capability).await? {
                return Ok(capability.page);
            }
        }
        Ok(usual)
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
            let page = self.settings_page(kind).await?;
            self.raw.open_settings(page).await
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
const CONSENT_STORE: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
#[cfg(target_os = "windows")]
const APP_PRIVACY_POLICY: &str = r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy";
#[cfg(target_os = "windows")]
const TOAST_POLICY: &str = r"SOFTWARE\Policies\Microsoft\Windows\CurrentVersion\PushNotifications";
#[cfg(target_os = "windows")]
const TOAST_SWITCH: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\PushNotifications";
#[cfg(target_os = "windows")]
const SPEECH_POLICY: &str = r"SOFTWARE\Policies\Microsoft\InputPersonalization";
#[cfg(target_os = "windows")]
const SPEECH_SWITCH: &str = r"Software\Microsoft\Speech_OneCore\Settings\OnlineSpeechPrivacy";
#[cfg(target_os = "windows")]
const ADVERTISING_POLICY: &str = r"SOFTWARE\Policies\Microsoft\Windows\AdvertisingInfo";

#[cfg(target_os = "windows")]
fn read_reg_string(root: HKEY, subkey: &str, value: PCWSTR) -> Option<String> {
    let subkey = HSTRING::from(subkey);
    let mut buf = [0u16; 64];
    let mut bytes = (buf.len() * std::mem::size_of::<u16>()) as u32;
    // SAFETY: `buf` is valid writable memory of `bytes` bytes for RegGetValueW.
    let status = unsafe {
        RegGetValueW(
            root,
            &subkey,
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
fn read_reg_dword(root: HKEY, subkey: &str, value: &str) -> Option<u32> {
    let subkey = HSTRING::from(subkey);
    let value = HSTRING::from(value);
    let mut data = 0u32;
    let mut bytes = std::mem::size_of::<u32>() as u32;
    // SAFETY: `data` is a valid u32 pointer for `bytes` bytes.
    let status = unsafe {
        RegGetValueW(
            root,
            &subkey,
            &value,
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
fn is_consent_denied(subkey: &str) -> bool {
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
fn check_policy_locked(capability: &Capability) -> bool {
    capability.policy.is_some_and(|policy| {
        read_reg_dword(HKEY_LOCAL_MACHINE, APP_PRIVACY_POLICY, policy) == Some(2)
    })
}

#[cfg(target_os = "windows")]
fn is_packaged() -> bool {
    let mut len = 0u32;
    // SAFETY: `len` is valid for write and `None` queries the required buffer size.
    let err = unsafe { GetCurrentPackageFullName(&raw mut len, None) };
    err == ERROR_INSUFFICIENT_BUFFER || err == ERROR_SUCCESS
}

#[cfg(target_os = "windows")]
fn consent_store_raw_status(capability: &Capability) -> RawStatus {
    if capability.guards_desktop_apps
        && is_consent_denied(&format!(r"{CONSENT_STORE}\{}\NonPackaged", capability.name))
    {
        RawStatus::Denied
    } else {
        RawStatus::Granted
    }
}

#[cfg(target_os = "windows")]
fn check_raw_status(capability: &Capability, prompt: bool) -> Result<RawStatus, PermissionsError> {
    if !is_packaged() {
        // Calling AppCapability::Create without MSIX package identity can access-violate in AppModel.
        return Ok(consent_store_raw_status(capability));
    }
    let _com = ComGuard::new_multithreaded();
    let cap_name = HSTRING::from(capability.name);
    let Ok(app_capability) = AppCapability::Create(&cap_name) else {
        return Ok(RawStatus::Granted);
    };
    let Ok(access) = app_capability.CheckAccess() else {
        return Ok(RawStatus::Granted);
    };
    match access {
        AppCapabilityAccessStatus::Allowed => Ok(RawStatus::Granted),
        AppCapabilityAccessStatus::UserPromptRequired => {
            if !prompt {
                return Ok(RawStatus::Denied);
            }
            let Ok(operation) = app_capability.RequestAccessAsync() else {
                return Ok(RawStatus::Denied);
            };
            match operation.join() {
                Ok(AppCapabilityAccessStatus::Allowed) => Ok(RawStatus::Granted),
                Ok(_) => Ok(RawStatus::Denied),
                Err(err) => Err(backend(&err)),
            }
        }
        AppCapabilityAccessStatus::DeniedByUser | AppCapabilityAccessStatus::DeniedBySystem => {
            Ok(RawStatus::Denied)
        }
        AppCapabilityAccessStatus::NotDeclaredByApp if capability.needs_declaration => {
            Ok(RawStatus::Undeclared)
        }
        AppCapabilityAccessStatus::NotDeclaredByApp => Ok(consent_store_raw_status(capability)),
        _ => Ok(RawStatus::Denied),
    }
}

#[cfg(target_os = "windows")]
fn backend(error: &windows::core::Error) -> PermissionsError {
    PermissionsError::new(ErrorKind::Backend).with_status(i64::from(error.code().0))
}

#[cfg(target_os = "windows")]
fn app_user_model_id() -> Option<HSTRING> {
    // SAFETY: on success the returned string is a valid, owned, null-terminated allocation.
    let id = unsafe { GetCurrentProcessExplicitAppUserModelID() }.ok()?;
    // SAFETY: `id` stays allocated until it is freed below.
    let copy = HSTRING::from_wide(unsafe { id.as_wide() });
    // SAFETY: the caller frees this string with CoTaskMemFree, once.
    unsafe { CoTaskMemFree(Some(id.0.cast_const().cast())) };
    Some(copy)
}

#[cfg(target_os = "windows")]
fn read_toast_setting() -> Result<ToastSetting, PermissionsError> {
    let forbidden = [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER]
        .into_iter()
        .any(|root| {
            read_reg_dword(root, TOAST_POLICY, "NoToastApplicationNotification") == Some(1)
        });
    if forbidden {
        return Ok(ToastSetting::OffByPolicy);
    }
    if read_reg_dword(HKEY_CURRENT_USER, TOAST_SWITCH, "ToastEnabled") == Some(0) {
        return Ok(ToastSetting::OffForUser);
    }
    let _com = ComGuard::new_multithreaded();
    let notifier = if is_packaged() {
        ToastNotificationManager::CreateToastNotifier()
    } else {
        let Some(id) = app_user_model_id() else {
            return Ok(ToastSetting::Enabled);
        };
        ToastNotificationManager::CreateToastNotifierWithId(&id)
    };
    match notifier.and_then(|notifier| notifier.Setting()) {
        Ok(NotificationSetting::Enabled) => Ok(ToastSetting::Enabled),
        Ok(NotificationSetting::DisabledForApplication) => Ok(ToastSetting::OffForApp),
        Ok(NotificationSetting::DisabledForUser) => Ok(ToastSetting::OffForUser),
        Ok(NotificationSetting::DisabledByGroupPolicy) => Ok(ToastSetting::OffByPolicy),
        Ok(NotificationSetting::DisabledByManifest) => Ok(ToastSetting::OffByManifest),
        Ok(_) => Err(PermissionsError::new(ErrorKind::Backend)),
        // why: Setting fails with ERROR_NOT_FOUND until the app's first toast, when nothing is off.
        Err(err) if err.code() == ERROR_NOT_FOUND.to_hresult() => Ok(ToastSetting::Enabled),
        Err(err) => Err(backend(&err)),
    }
}

#[cfg(target_os = "windows")]
fn read_speech_consent() -> Consent {
    if read_reg_dword(
        HKEY_LOCAL_MACHINE,
        SPEECH_POLICY,
        "AllowInputPersonalization",
    ) == Some(0)
    {
        Consent::ForbiddenByPolicy
    } else if read_reg_dword(HKEY_CURRENT_USER, SPEECH_SWITCH, "HasAccepted") == Some(1) {
        Consent::Given
    } else {
        Consent::Withheld
    }
}

#[cfg(target_os = "windows")]
fn read_advertising_consent() -> Result<Consent, PermissionsError> {
    if read_reg_dword(
        HKEY_LOCAL_MACHINE,
        ADVERTISING_POLICY,
        "DisabledByGroupPolicy",
    ) == Some(1)
    {
        return Ok(Consent::ForbiddenByPolicy);
    }
    let _com = ComGuard::new_multithreaded();
    let id = AdvertisingManager::AdvertisingId().map_err(|err| backend(&err))?;
    Ok(if id.is_empty() {
        Consent::Withheld
    } else {
        Consent::Given
    })
}

#[cfg(target_os = "windows")]
fn launch(page: &str) -> Result<(), PermissionsError> {
    let uri = HSTRING::from(page);
    // SAFETY: both strings are null-terminated and outlive the call.
    let result = unsafe { ShellExecuteW(None, w!("open"), &uri, None, None, SW_SHOWNORMAL) };
    if (result.0 as isize) > 32 {
        Ok(())
    } else {
        Err(PermissionsError::new(ErrorKind::Backend))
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
    fn packaged(&self) -> Answer<'_, bool> {
        run_blocking(|| Ok(is_packaged()))
    }

    fn privacy_enabled(&self, capability: &'static Capability) -> Answer<'_, bool> {
        run_blocking(move || {
            Ok(!is_consent_denied(&format!(
                r"{CONSENT_STORE}\{}",
                capability.name
            )))
        })
    }

    fn policy_locked(&self, capability: &'static Capability) -> Answer<'_, bool> {
        run_blocking(move || Ok(check_policy_locked(capability)))
    }

    fn raw_status(&self, capability: &'static Capability) -> Answer<'_, RawStatus> {
        run_blocking(move || check_raw_status(capability, false))
    }

    fn raw_request(&self, capability: &'static Capability) -> Answer<'_, RawStatus> {
        run_blocking(move || check_raw_status(capability, true))
    }

    fn toast_setting(&self) -> Answer<'_, ToastSetting> {
        run_blocking(read_toast_setting)
    }

    fn speech_consent(&self) -> Answer<'_, Consent> {
        run_blocking(|| Ok(read_speech_consent()))
    }

    fn advertising_consent(&self) -> Answer<'_, Consent> {
        run_blocking(read_advertising_consent)
    }

    fn open_settings(&self, page: &'static str) -> Answer<'_, ()> {
        run_blocking(move || launch(page))
    }
}

#[cfg(not(target_os = "windows"))]
struct HostRaw;

#[cfg(not(target_os = "windows"))]
impl WindowsRaw for HostRaw {
    fn packaged(&self) -> Answer<'_, bool> {
        unavailable()
    }

    fn privacy_enabled(&self, _capability: &'static Capability) -> Answer<'_, bool> {
        unavailable()
    }

    fn policy_locked(&self, _capability: &'static Capability) -> Answer<'_, bool> {
        unavailable()
    }

    fn raw_status(&self, _capability: &'static Capability) -> Answer<'_, RawStatus> {
        unavailable()
    }

    fn raw_request(&self, _capability: &'static Capability) -> Answer<'_, RawStatus> {
        unavailable()
    }

    fn toast_setting(&self) -> Answer<'_, ToastSetting> {
        unavailable()
    }

    fn speech_consent(&self) -> Answer<'_, Consent> {
        unavailable()
    }

    fn advertising_consent(&self) -> Answer<'_, Consent> {
        unavailable()
    }

    fn open_settings(&self, _page: &'static str) -> Answer<'_, ()> {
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
    use std::sync::{Mutex, PoisonError};

    const EVERY_KIND: [Permission; 16] = [
        Camera,
        Microphone,
        Photos,
        PhotosAddOnly,
        Location,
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
    ];
    const SWITCHED_KINDS: [Permission; 14] = [
        Camera,
        Microphone,
        Photos,
        PhotosAddOnly,
        Location,
        LocationAlways,
        LocationWhenInUse,
        Bluetooth,
        Speech,
        Calendar,
        Contacts,
        Reminders,
        Motion,
        MediaLibrary,
    ];
    const GUARDED_IN_DESKTOP_APPS: [Permission; 6] = [
        Camera,
        Microphone,
        Location,
        LocationAlways,
        LocationWhenInUse,
        Speech,
    ];

    #[derive(Clone)]
    struct Script {
        packaged: bool,
        off: &'static [&'static str],
        locked: &'static [&'static str],
        denied: &'static [&'static str],
        undeclared: &'static [&'static str],
        toast: ToastSetting,
        speech: Consent,
        advertising: Consent,
        failure: Option<PermissionsError>,
    }

    impl Default for Script {
        fn default() -> Self {
            Self {
                packaged: true,
                off: &[],
                locked: &[],
                denied: &[],
                undeclared: &[],
                toast: ToastSetting::Enabled,
                speech: Consent::Given,
                advertising: Consent::Given,
                failure: None,
            }
        }
    }

    #[derive(Clone)]
    struct Scripted {
        script: Script,
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl Scripted {
        fn answer<T: Send + 'static>(&self, call: String, value: T) -> Answer<'static, T> {
            self.calls
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(call);
            Box::pin(ready(match &self.script.failure {
                Some(failure) => Err(failure.clone()),
                None => Ok(value),
            }))
        }

        fn calls(&self) -> Vec<String> {
            std::mem::take(&mut *self.calls.lock().unwrap_or_else(PoisonError::into_inner))
        }
    }

    impl WindowsRaw for Scripted {
        fn packaged(&self) -> Answer<'_, bool> {
            Box::pin(ready(Ok(self.script.packaged)))
        }

        fn privacy_enabled(&self, capability: &'static Capability) -> Answer<'_, bool> {
            let on = !self.script.off.contains(&capability.name);
            self.answer(format!("switch {}", capability.name), on)
        }

        fn policy_locked(&self, capability: &'static Capability) -> Answer<'_, bool> {
            let locked = self.script.locked.contains(&capability.name);
            let policy = capability.policy.unwrap_or("none");
            self.answer(format!("policy {policy}"), locked)
        }

        fn raw_status(&self, capability: &'static Capability) -> Answer<'_, RawStatus> {
            let raw = if self.script.undeclared.contains(&capability.name) {
                RawStatus::Undeclared
            } else if self.script.denied.contains(&capability.name) {
                RawStatus::Denied
            } else {
                RawStatus::Granted
            };
            self.answer(format!("status {}", capability.name), raw)
        }

        fn raw_request(&self, capability: &'static Capability) -> Answer<'_, RawStatus> {
            let raw = if self.script.undeclared.contains(&capability.name) {
                RawStatus::Undeclared
            } else if self.script.denied.contains(&capability.name) {
                RawStatus::Denied
            } else {
                RawStatus::Granted
            };
            self.answer(format!("request {}", capability.name), raw)
        }

        fn toast_setting(&self) -> Answer<'_, ToastSetting> {
            self.answer("toast".to_owned(), self.script.toast)
        }

        fn speech_consent(&self) -> Answer<'_, Consent> {
            self.answer("speech".to_owned(), self.script.speech)
        }

        fn advertising_consent(&self) -> Answer<'_, Consent> {
            self.answer("advertising".to_owned(), self.script.advertising)
        }

        fn open_settings(&self, page: &'static str) -> Answer<'_, ()> {
            self.answer(format!("open {page}"), ())
        }
    }

    fn scripted(script: Script) -> (WindowsBridge<Scripted>, Scripted) {
        let raw = Scripted {
            script,
            calls: Arc::default(),
        };
        (WindowsBridge::new(raw.clone()), raw)
    }

    #[tokio::test]
    async fn windows_every_kind_reads_its_own_switch() {
        let expected: [(Permission, &[&str]); 16] = [
            (
                Camera,
                &[
                    "switch webcam",
                    "policy LetAppsAccessCamera",
                    "status webcam",
                ],
            ),
            (
                Microphone,
                &[
                    "switch microphone",
                    "policy LetAppsAccessMicrophone",
                    "status microphone",
                ],
            ),
            (
                Photos,
                &[
                    "switch picturesLibrary",
                    "policy none",
                    "status picturesLibrary",
                ],
            ),
            (
                PhotosAddOnly,
                &[
                    "switch picturesLibrary",
                    "policy none",
                    "status picturesLibrary",
                ],
            ),
            (
                Location,
                &[
                    "switch location",
                    "policy LetAppsAccessLocation",
                    "status location",
                ],
            ),
            (
                LocationAlways,
                &[
                    "switch location",
                    "policy LetAppsAccessLocation",
                    "status location",
                ],
            ),
            (
                LocationWhenInUse,
                &[
                    "switch location",
                    "policy LetAppsAccessLocation",
                    "status location",
                ],
            ),
            (Notifications, &["toast"]),
            (
                Bluetooth,
                &[
                    "switch radios",
                    "policy LetAppsAccessRadios",
                    "status radios",
                ],
            ),
            (
                Speech,
                &[
                    "switch microphone",
                    "policy LetAppsAccessMicrophone",
                    "status microphone",
                    "speech",
                ],
            ),
            (
                Calendar,
                &[
                    "switch appointments",
                    "policy LetAppsAccessCalendar",
                    "status appointments",
                ],
            ),
            (
                Contacts,
                &[
                    "switch contacts",
                    "policy LetAppsAccessContacts",
                    "status contacts",
                ],
            ),
            (
                Reminders,
                &[
                    "switch userDataTasks",
                    "policy LetAppsAccessTasks",
                    "status userDataTasks",
                ],
            ),
            (
                Motion,
                &[
                    "switch activity",
                    "policy LetAppsAccessMotion",
                    "status activity",
                ],
            ),
            (
                MediaLibrary,
                &[
                    "switch musicLibrary",
                    "policy none",
                    "status musicLibrary",
                    "switch videosLibrary",
                    "policy none",
                    "status videosLibrary",
                ],
            ),
            (AppTrackingTransparency, &["advertising"]),
        ];
        let (bridge, raw) = scripted(Script::default());
        for (kind, calls) in expected {
            assert_eq!(bridge.check(kind).await, Ok(Status::Granted), "{kind:?}");
            assert_eq!(raw.calls(), calls, "{kind:?}");
        }
    }

    #[tokio::test]
    async fn windows_only_a_request_can_prompt() {
        let (bridge, raw) = scripted(Script::default());
        for kind in SWITCHED_KINDS {
            bridge.check(kind).await.unwrap();
            assert!(
                !raw.calls().iter().any(|call| call.starts_with("request")),
                "{kind:?}"
            );
            bridge.request(kind).await.unwrap();
            assert!(
                raw.calls().iter().any(|call| call.starts_with("request")),
                "{kind:?}"
            );
        }
    }

    #[tokio::test]
    async fn windows_privacy_disabled_reports_service_disabled() {
        let (bridge, raw) = scripted(Script {
            off: &[
                "webcam",
                "microphone",
                "location",
                "picturesLibrary",
                "musicLibrary",
                "contacts",
                "appointments",
                "userDataTasks",
                "activity",
                "radios",
            ],
            ..Script::default()
        });
        for kind in SWITCHED_KINDS {
            for answer in [bridge.check(kind).await, bridge.request(kind).await] {
                assert_eq!(
                    answer.unwrap_err().kind(),
                    ErrorKind::ServiceDisabled,
                    "{kind:?}"
                );
            }
        }
        assert!(raw.calls().iter().all(|call| call.starts_with("switch")));
    }

    #[tokio::test]
    async fn windows_desktop_apps_are_granted_what_windows_does_not_guard() {
        let (bridge, raw) = scripted(Script {
            packaged: false,
            off: &[
                "webcam",
                "microphone",
                "location",
                "picturesLibrary",
                "musicLibrary",
                "videosLibrary",
                "contacts",
                "appointments",
                "userDataTasks",
                "activity",
                "radios",
            ],
            ..Script::default()
        });
        for kind in SWITCHED_KINDS {
            if GUARDED_IN_DESKTOP_APPS.contains(&kind) {
                assert_eq!(
                    bridge.check(kind).await.unwrap_err().kind(),
                    ErrorKind::ServiceDisabled,
                    "{kind:?}"
                );
            } else {
                raw.calls();
                assert_eq!(bridge.check(kind).await, Ok(Status::Granted), "{kind:?}");
                assert_eq!(bridge.request(kind).await, Ok(Status::Granted), "{kind:?}");
                assert_eq!(raw.calls(), Vec::<String>::new(), "{kind:?}");
            }
        }
    }

    #[tokio::test]
    async fn windows_an_undeclared_data_store_is_permanently_denied() {
        let (bridge, _raw) = scripted(Script {
            undeclared: &["contacts", "appointments", "userDataTasks"],
            ..Script::default()
        });
        for kind in [Contacts, Calendar, Reminders] {
            assert_eq!(
                bridge.check(kind).await,
                Ok(Status::PermanentlyDenied),
                "{kind:?}"
            );
            assert_eq!(
                bridge.request(kind).await,
                Ok(Status::PermanentlyDenied),
                "{kind:?}"
            );
        }
        let needed: Vec<&str> = EVERY_KIND
            .into_iter()
            .flat_map(capabilities)
            .filter(|capability| capability.needs_declaration)
            .map(|capability| capability.name)
            .collect();
        assert_eq!(needed, ["appointments", "contacts", "userDataTasks"]);
    }

    #[tokio::test]
    async fn policy_locked_reports_restricted() {
        let (bridge, raw) = scripted(Script {
            locked: &[
                "webcam",
                "microphone",
                "location",
                "contacts",
                "appointments",
                "userDataTasks",
                "activity",
                "radios",
            ],
            ..Script::default()
        });
        for kind in SWITCHED_KINDS {
            if matches!(kind, Photos | PhotosAddOnly | MediaLibrary) {
                continue;
            }
            assert_eq!(bridge.check(kind).await, Ok(Status::Restricted), "{kind:?}");
        }
        assert!(
            !raw.calls()
                .iter()
                .any(|call| call.starts_with("status") || call == "speech")
        );
    }

    #[tokio::test]
    async fn the_raw_answer_passes_through() {
        let (bridge, _raw) = scripted(Script {
            denied: &[
                "webcam",
                "microphone",
                "location",
                "picturesLibrary",
                "videosLibrary",
                "contacts",
                "appointments",
                "userDataTasks",
                "activity",
                "radios",
            ],
            ..Script::default()
        });
        for kind in SWITCHED_KINDS {
            assert_eq!(bridge.check(kind).await, Ok(Status::Denied), "{kind:?}");
            assert_eq!(bridge.request(kind).await, Ok(Status::Denied), "{kind:?}");
        }
    }

    #[tokio::test]
    async fn windows_toast_setting_maps_to_statuses() {
        for (toast, expected) in [
            (ToastSetting::Enabled, Ok(Status::Granted)),
            (ToastSetting::OffForApp, Ok(Status::Denied)),
            (ToastSetting::OffForUser, Err(ErrorKind::ServiceDisabled)),
            (ToastSetting::OffByPolicy, Ok(Status::Restricted)),
            (ToastSetting::OffByManifest, Ok(Status::PermanentlyDenied)),
        ] {
            let (bridge, _raw) = scripted(Script {
                toast,
                ..Script::default()
            });
            for answer in [
                bridge.check(Notifications).await,
                bridge.request(Notifications).await,
            ] {
                assert_eq!(answer.map_err(|error| error.kind()), expected, "{toast:?}");
            }
        }
    }

    #[tokio::test]
    async fn windows_speech_and_tracking_follow_their_consent() {
        for (consent, status) in [
            (Consent::Given, Status::Granted),
            (Consent::Withheld, Status::Denied),
            (Consent::ForbiddenByPolicy, Status::Restricted),
        ] {
            let (bridge, _raw) = scripted(Script {
                speech: consent,
                advertising: consent,
                ..Script::default()
            });
            for kind in [Speech, AppTrackingTransparency] {
                assert_eq!(bridge.check(kind).await, Ok(status), "{kind:?}");
                assert_eq!(bridge.request(kind).await, Ok(status), "{kind:?}");
            }
        }
    }

    #[tokio::test]
    async fn open_settings_goes_through_the_seam() {
        let pages = [
            (Camera, "ms-settings:privacy-webcam"),
            (Microphone, "ms-settings:privacy-microphone"),
            (Photos, "ms-settings:privacy-pictures"),
            (PhotosAddOnly, "ms-settings:privacy-pictures"),
            (Location, "ms-settings:privacy-location"),
            (LocationAlways, "ms-settings:privacy-location"),
            (LocationWhenInUse, "ms-settings:privacy-location"),
            (Notifications, "ms-settings:notifications"),
            (Bluetooth, "ms-settings:privacy-radios"),
            (Speech, "ms-settings:privacy-speech"),
            (Calendar, "ms-settings:privacy-calendar"),
            (Contacts, "ms-settings:privacy-contacts"),
            (Reminders, "ms-settings:privacy-tasks"),
            (Motion, "ms-settings:privacy-motion"),
            (MediaLibrary, "ms-settings:privacy-musiclibrary"),
            (AppTrackingTransparency, "ms-settings:privacy-general"),
        ];
        assert_eq!(pages.map(|(kind, _)| kind), EVERY_KIND);
        let (bridge, raw) = scripted(Script::default());
        for (kind, page) in pages {
            bridge.open_settings(kind).await.unwrap();
            assert_eq!(raw.calls().pop(), Some(format!("open {page}")), "{kind:?}");
        }
    }

    #[tokio::test]
    async fn windows_settings_open_on_the_switch_that_is_off() {
        for (kind, off, page) in [
            (
                MediaLibrary,
                &["videosLibrary"],
                "ms-settings:privacy-videos",
            ),
            (Speech, &["microphone"], "ms-settings:privacy-microphone"),
        ] {
            let (bridge, raw) = scripted(Script {
                off,
                ..Script::default()
            });
            bridge.open_settings(kind).await.unwrap();
            assert_eq!(raw.calls().pop(), Some(format!("open {page}")), "{kind:?}");
        }
    }

    #[tokio::test]
    async fn request_answers_what_check_answers() {
        for script in [
            Script::default(),
            Script {
                denied: &["location"],
                ..Script::default()
            },
            Script {
                locked: &["location"],
                ..Script::default()
            },
            Script {
                off: &["location"],
                ..Script::default()
            },
        ] {
            let (bridge, _raw) = scripted(script);
            assert_eq!(bridge.check(Location).await, bridge.request(Location).await);
        }
    }

    #[cfg(target_os = "windows")]
    #[tokio::test]
    async fn windows_reads_every_kind_from_the_real_system() {
        use std::io::Write;
        use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;

        // SAFETY: a static null-terminated string.
        unsafe { SetCurrentProcessExplicitAppUserModelID(w!("dev.supernsh.permissions.tests")) }
            .unwrap();
        let backend = default_backend();
        for kind in EVERY_KIND {
            let answer = backend.check(kind).await;
            writeln!(std::io::stderr(), "windows {kind:?}: {answer:?}").unwrap();
            match answer {
                Ok(status) => {
                    if SWITCHED_KINDS.contains(&kind) && !GUARDED_IN_DESKTOP_APPS.contains(&kind) {
                        assert_eq!(status, Status::Granted, "{kind:?}");
                    }
                }
                Err(error) => {
                    assert_eq!(
                        error.kind(),
                        ErrorKind::ServiceDisabled,
                        "{kind:?}: {error:?}"
                    );
                }
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    #[tokio::test]
    async fn the_host_bridge_reports_itself_missing() {
        let backend = default_backend();
        for kind in EVERY_KIND {
            for error in [
                backend.check(kind).await.unwrap_err(),
                backend.request(kind).await.unwrap_err(),
                backend.open_settings(kind).await.unwrap_err(),
            ] {
                assert_eq!(error.kind(), ErrorKind::BridgeUnavailable, "{kind:?}");
            }
        }
    }

    #[tokio::test]
    async fn seam_errors_propagate_with_their_status() {
        let (bridge, _raw) = scripted(Script {
            failure: Some(PermissionsError::new(ErrorKind::Backend).with_status(-2147024894)),
            ..Script::default()
        });
        for kind in EVERY_KIND {
            let answered = bridge.check(kind).await.unwrap_err();
            assert_eq!(answered.kind(), ErrorKind::Backend, "{kind:?}");
            assert_eq!(answered.status(), Some(-2147024894), "{kind:?}");
        }
    }
}

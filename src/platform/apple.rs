use std::{future::ready, sync::Arc};

#[cfg(target_vendor = "apple")]
use std::{
    cell::RefCell,
    ffi::CStr,
    sync::{Mutex, OnceLock, PoisonError},
    thread,
    time::Duration,
};

#[cfg(target_vendor = "apple")]
use block2::RcBlock;
#[cfg(target_vendor = "apple")]
use dispatch2::DispatchQueue;
#[cfg(target_os = "ios")]
use objc2::MainThreadMarker;
#[cfg(target_vendor = "apple")]
use objc2::{
    AnyThread, define_class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Bool, NSObject, NSObjectProtocol},
    sel,
};
#[cfg(target_os = "macos")]
use objc2_app_kit::NSWorkspace;
#[cfg(target_vendor = "apple")]
use objc2_core_bluetooth::{CBCentralManager, CBManager};
#[cfg(target_os = "ios")]
use objc2_foundation::NSDate;
#[cfg(target_vendor = "apple")]
use objc2_foundation::{NSBundle, NSError, NSOperationQueue, NSString, NSURL, NSUserDefaults};
#[cfg(target_os = "ios")]
use objc2_ui_kit::{UIApplication, UIApplicationOpenSettingsURLString};
#[cfg(target_vendor = "apple")]
use tokio::sync::oneshot;

use crate::{
    backend::{BackendFuture, PermissionBackend},
    error::{ErrorKind, PermissionsError},
    permission::Permission,
    status::Status,
};

#[cfg_attr(not(any(target_vendor = "apple", test)), expect(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum RawStatus {
    NotDetermined,
    Granted,
    Denied,
    Limited,
    Restricted,
}

#[cfg_attr(not(any(target_vendor = "apple", test)), expect(dead_code))]
fn raw_from_authorization(value: isize) -> RawStatus {
    match value {
        0 => RawStatus::NotDetermined,
        1 => RawStatus::Restricted,
        2 => RawStatus::Denied,
        3 => RawStatus::Granted,
        _ => RawStatus::NotDetermined,
    }
}

#[cfg_attr(not(any(target_vendor = "apple", test)), expect(dead_code))]
fn raw_from_photos(value: isize) -> RawStatus {
    match value {
        0 => RawStatus::NotDetermined,
        1 => RawStatus::Restricted,
        2 => RawStatus::Denied,
        3 => RawStatus::Granted,
        4 => RawStatus::Limited,
        _ => RawStatus::NotDetermined,
    }
}

#[cfg_attr(not(any(target_vendor = "apple", test)), expect(dead_code))]
fn raw_from_location(kind: Permission, value: i32, always_requested: bool) -> RawStatus {
    match value {
        0 => RawStatus::NotDetermined,
        1 => RawStatus::Restricted,
        2 => RawStatus::Denied,
        3 => RawStatus::Granted,
        4 => {
            if kind == Permission::LocationAlways {
                if always_requested {
                    RawStatus::Denied
                } else {
                    RawStatus::NotDetermined
                }
            } else {
                RawStatus::Granted
            }
        }
        _ => RawStatus::NotDetermined,
    }
}

#[cfg_attr(not(any(target_vendor = "apple", test)), expect(dead_code))]
fn raw_from_notifications(value: isize) -> RawStatus {
    match value {
        0 => RawStatus::NotDetermined,
        1 => RawStatus::Denied,
        2..=4 => RawStatus::Granted,
        _ => RawStatus::NotDetermined,
    }
}

#[cfg_attr(not(any(target_vendor = "apple", test)), expect(dead_code))]
fn raw_from_speech(value: isize) -> RawStatus {
    match value {
        0 => RawStatus::NotDetermined,
        1 => RawStatus::Denied,
        2 => RawStatus::Restricted,
        3 => RawStatus::Granted,
        _ => RawStatus::NotDetermined,
    }
}

#[cfg_attr(not(any(target_vendor = "apple", test)), expect(dead_code))]
fn raw_from_event_kit(value: isize) -> RawStatus {
    match value {
        0 => RawStatus::NotDetermined,
        1 => RawStatus::Restricted,
        2 => RawStatus::Denied,
        3 => RawStatus::Granted,
        4 => RawStatus::Denied,
        _ => RawStatus::NotDetermined,
    }
}

#[cfg_attr(not(any(target_vendor = "apple", test)), expect(dead_code))]
fn raw_from_contacts(value: isize) -> RawStatus {
    match value {
        0 => RawStatus::NotDetermined,
        1 => RawStatus::Restricted,
        2 => RawStatus::Denied,
        3 | 4 => RawStatus::Granted,
        _ => RawStatus::NotDetermined,
    }
}

#[cfg_attr(not(any(target_vendor = "apple", test)), expect(dead_code))]
fn raw_from_motion(value: isize) -> RawStatus {
    match value {
        0 => RawStatus::NotDetermined,
        1 => RawStatus::Restricted,
        2 => RawStatus::Denied,
        3 => RawStatus::Granted,
        _ => RawStatus::NotDetermined,
    }
}

#[cfg_attr(not(any(target_vendor = "apple", test)), expect(dead_code))]
fn raw_from_media_library(value: isize) -> RawStatus {
    match value {
        0 => RawStatus::NotDetermined,
        1 => RawStatus::Denied,
        2 => RawStatus::Restricted,
        3 => RawStatus::Granted,
        _ => RawStatus::NotDetermined,
    }
}

#[cfg_attr(not(any(target_vendor = "apple", test)), expect(dead_code))]
fn raw_from_att(value: usize) -> RawStatus {
    match value {
        0 => RawStatus::NotDetermined,
        1 => RawStatus::Restricted,
        2 => RawStatus::Denied,
        3 => RawStatus::Granted,
        _ => RawStatus::NotDetermined,
    }
}

trait AppleRaw: Send + Sync {
    fn raw_status(
        &self,
        kind: Permission,
    ) -> BackendFuture<'_, Result<RawStatus, PermissionsError>>;

    fn prompt(&self, kind: Permission) -> BackendFuture<'_, Result<RawStatus, PermissionsError>>;

    fn open_settings(&self, kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>>;
}

#[cfg_attr(not(any(target_vendor = "apple", test)), expect(dead_code))]
const BLUETOOTH_USAGE_KEYS: [&str; 2] = [
    "NSBluetoothAlwaysUsageDescription",
    "NSBluetoothPeripheralUsageDescription",
];

#[cfg_attr(not(any(target_vendor = "apple", test)), expect(dead_code))]
fn usage_keys_allow(
    bundled: bool,
    keys: &[&str],
    present: impl Fn(&str) -> bool,
) -> Result<(), PermissionsError> {
    if !bundled || keys.iter().any(|key| present(key)) {
        return Ok(());
    }
    Err(PermissionsError::new(ErrorKind::Backend))
}

#[cfg_attr(not(any(target_vendor = "apple", test)), expect(dead_code))]
fn unanswered_location(kind: Permission, initial: i32) -> Result<RawStatus, PermissionsError> {
    const WHEN_IN_USE: i32 = 4;
    if kind == Permission::LocationAlways && initial == WHEN_IN_USE {
        return Ok(RawStatus::Denied);
    }
    Err(PermissionsError::new(ErrorKind::Timeout))
}

fn limited_kind(kind: Permission) -> bool {
    matches!(
        kind,
        Permission::Photos | Permission::PhotosAddOnly | Permission::MediaLibrary
    )
}

fn map_status(kind: Permission, raw: RawStatus) -> Result<Status, PermissionsError> {
    match raw {
        RawStatus::NotDetermined => Ok(Status::Denied),
        RawStatus::Granted => Ok(Status::Granted),
        RawStatus::Denied => Ok(Status::PermanentlyDenied),
        RawStatus::Limited if limited_kind(kind) => Ok(Status::Limited),
        RawStatus::Limited => Err(PermissionsError::new(ErrorKind::Backend)),
        RawStatus::Restricted => Ok(Status::Restricted),
    }
}

struct AppleBridge<R: AppleRaw> {
    raw: R,
}

impl<R: AppleRaw> AppleBridge<R> {
    fn new(raw: R) -> Self {
        Self { raw }
    }
}

impl<R: AppleRaw> PermissionBackend for AppleBridge<R> {
    fn check(&self, kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>> {
        Box::pin(async move {
            let raw = self.raw.raw_status(kind).await?;
            map_status(kind, raw)
        })
    }

    fn request(&self, kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>> {
        Box::pin(async move {
            let raw = self.raw.raw_status(kind).await?;
            match raw {
                RawStatus::NotDetermined => {
                    let answer = self.raw.prompt(kind).await?;
                    map_status(kind, answer)
                }
                _ => map_status(kind, raw),
            }
        })
    }

    fn open_settings(&self, kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
        Box::pin(async move { self.raw.open_settings(kind).await })
    }
}

#[cfg(not(target_vendor = "apple"))]
struct NshHostRaw;

#[cfg(not(target_vendor = "apple"))]
impl AppleRaw for NshHostRaw {
    fn raw_status(
        &self,
        _kind: Permission,
    ) -> BackendFuture<'_, Result<RawStatus, PermissionsError>> {
        unavailable()
    }

    fn prompt(&self, _kind: Permission) -> BackendFuture<'_, Result<RawStatus, PermissionsError>> {
        unavailable()
    }

    fn open_settings(&self, _kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
        unavailable()
    }
}

#[cfg(not(target_vendor = "apple"))]
fn unavailable<T: 'static>() -> BackendFuture<'static, Result<T, PermissionsError>> {
    Box::pin(ready(Err(PermissionsError::new(
        ErrorKind::BridgeUnavailable,
    ))))
}

#[cfg(target_vendor = "apple")]
const PROMPT_POLL: Duration = Duration::from_millis(100);
#[cfg(target_vendor = "apple")]
const PROMPT_TIMEOUT: Duration = Duration::from_secs(25);
#[cfg(target_vendor = "apple")]
const LOCATION_ALWAYS_REQUESTED_KEY: &str = "nsh.permissions.locationAlwaysRequested";

#[cfg(target_vendor = "apple")]
struct CbPtr<T>(Retained<T>);

// SAFETY: CoreBluetooth objects are only messaged, never mutated, and the manager is local to one poll.
#[cfg(target_vendor = "apple")]
unsafe impl<T> Send for CbPtr<T> {}
// SAFETY: see the Send impl; every access stays inside the owning async request.
#[cfg(target_vendor = "apple")]
unsafe impl<T> Sync for CbPtr<T> {}

#[cfg(target_vendor = "apple")]
impl<T> std::ops::Deref for CbPtr<T> {
    type Target = Retained<T>;

    fn deref(&self) -> &Retained<T> {
        &self.0
    }
}

#[cfg(target_vendor = "apple")]
fn framework_class(path: &CStr, class_name: &CStr) -> Option<&'static AnyClass> {
    if let Some(cls) = AnyClass::get(class_name) {
        return Some(cls);
    }
    // SAFETY: loads an Apple system framework once; the handle stays open for the process lifetime.
    let _ = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY) };
    AnyClass::get(class_name)
}

#[cfg(target_vendor = "apple")]
fn av_capture_class() -> Option<&'static AnyClass> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    *CLASS.get_or_init(|| {
        framework_class(
            c"/System/Library/Frameworks/AVFoundation.framework/AVFoundation",
            c"AVCaptureDevice",
        )
    })
}

#[cfg(target_vendor = "apple")]
fn photos_class() -> Option<&'static AnyClass> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    *CLASS.get_or_init(|| {
        framework_class(
            c"/System/Library/Frameworks/Photos.framework/Photos",
            c"PHPhotoLibrary",
        )
    })
}

#[cfg(target_vendor = "apple")]
fn location_class() -> Option<&'static AnyClass> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    *CLASS.get_or_init(|| {
        framework_class(
            c"/System/Library/Frameworks/CoreLocation.framework/CoreLocation",
            c"CLLocationManager",
        )
    })
}

#[cfg(target_vendor = "apple")]
fn user_notifications_class() -> Option<&'static AnyClass> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    *CLASS.get_or_init(|| {
        framework_class(
            c"/System/Library/Frameworks/UserNotifications.framework/UserNotifications",
            c"UNUserNotificationCenter",
        )
    })
}

#[cfg(target_vendor = "apple")]
fn speech_class() -> Option<&'static AnyClass> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    *CLASS.get_or_init(|| {
        framework_class(
            c"/System/Library/Frameworks/Speech.framework/Speech",
            c"SFSpeechRecognizer",
        )
    })
}

#[cfg(target_vendor = "apple")]
fn event_store_class() -> Option<&'static AnyClass> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    *CLASS.get_or_init(|| {
        framework_class(
            c"/System/Library/Frameworks/EventKit.framework/EventKit",
            c"EKEventStore",
        )
    })
}

#[cfg(target_vendor = "apple")]
fn contacts_class() -> Option<&'static AnyClass> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    *CLASS.get_or_init(|| {
        framework_class(
            c"/System/Library/Frameworks/Contacts.framework/Contacts",
            c"CNContactStore",
        )
    })
}

#[cfg(target_vendor = "apple")]
fn motion_class() -> Option<&'static AnyClass> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    *CLASS.get_or_init(|| {
        framework_class(
            c"/System/Library/Frameworks/CoreMotion.framework/CoreMotion",
            if cfg!(target_os = "ios") {
                c"CMMotionActivityManager"
            } else {
                c"CMHeadphoneMotionManager"
            },
        )
    })
}

#[cfg(target_vendor = "apple")]
fn media_library_class() -> Option<&'static AnyClass> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    *CLASS.get_or_init(|| {
        if cfg!(target_os = "ios") {
            framework_class(
                c"/System/Library/Frameworks/MediaPlayer.framework/MediaPlayer",
                c"MPMediaLibrary",
            )
        } else {
            framework_class(
                c"/System/Library/Frameworks/StoreKit.framework/StoreKit",
                c"SKCloudServiceController",
            )
        }
    })
}

#[cfg(target_vendor = "apple")]
fn att_class() -> Option<&'static AnyClass> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    *CLASS.get_or_init(|| {
        framework_class(
            c"/System/Library/Frameworks/AppTrackingTransparency.framework/AppTrackingTransparency",
            c"ATTrackingManager",
        )
    })
}

#[cfg(target_vendor = "apple")]
fn is_bundled() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

#[cfg(target_vendor = "apple")]
fn has_info_plist_key(key: &str) -> bool {
    let bundle = NSBundle::mainBundle();
    let ns_key = NSString::from_str(key);
    // SAFETY: `objectForInfoDictionaryKey:` accepts any `&NSString` and returns nil or an object.
    let value: Option<Retained<AnyObject>> =
        unsafe { msg_send![&*bundle, objectForInfoDictionaryKey: &*ns_key] };
    value.is_some()
}

#[cfg(target_vendor = "apple")]
fn ensure_usage_keys(keys: &[&str]) -> Result<(), PermissionsError> {
    usage_keys_allow(is_bundled(), keys, has_info_plist_key)
}

#[cfg(target_vendor = "apple")]
fn unsupported_err<T>() -> Result<T, PermissionsError> {
    Err(PermissionsError::new(ErrorKind::UnsupportedPlatform))
}

#[cfg(target_vendor = "apple")]
fn run_blocking<R: Send + 'static>(
    work: impl FnOnce() -> Result<R, PermissionsError> + Send + 'static,
) -> BackendFuture<'static, Result<R, PermissionsError>> {
    let (sender, receiver) = oneshot::channel();
    let spawned = thread::Builder::new()
        .name("nsh-permissions-apple".to_owned())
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

#[cfg(target_vendor = "apple")]
fn finish_once<T: Send + 'static>(
    slot: &Mutex<Option<oneshot::Sender<Result<T, PermissionsError>>>>,
    value: Result<T, PermissionsError>,
) {
    if let Some(sender) = slot.lock().unwrap_or_else(PoisonError::into_inner).take() {
        let _ = sender.send(value);
    }
}

#[cfg(target_vendor = "apple")]
fn av_media_type(kind: Permission) -> &'static str {
    match kind {
        Permission::Camera => "vide",
        _ => "soun",
    }
}

#[cfg(target_vendor = "apple")]
fn av_status(kind: Permission) -> Result<RawStatus, PermissionsError> {
    let Some(cls) = av_capture_class() else {
        return unsupported_err();
    };
    let media = NSString::from_str(av_media_type(kind));
    // SAFETY: documented class method on AVCaptureDevice taking AVMediaTypeVideo/Audio.
    let status: isize = unsafe { msg_send![cls, authorizationStatusForMediaType: &*media] };
    Ok(raw_from_authorization(status))
}

#[cfg(target_vendor = "apple")]
fn av_prompt(kind: Permission) -> BackendFuture<'static, Result<RawStatus, PermissionsError>> {
    let required_key = match kind {
        Permission::Camera => "NSCameraUsageDescription",
        _ => "NSMicrophoneUsageDescription",
    };
    if let Err(err) = ensure_usage_keys(&[required_key]) {
        return Box::pin(ready(Err(err)));
    }
    let Some(cls) = av_capture_class() else {
        return Box::pin(ready(unsupported_err()));
    };
    let (sender, receiver) = oneshot::channel();
    let slot = Arc::new(Mutex::new(Some(sender)));
    let media = NSString::from_str(av_media_type(kind));
    let handler = RcBlock::new(move |granted: Bool| {
        let answer = if granted.as_bool() {
            RawStatus::Granted
        } else {
            RawStatus::Denied
        };
        finish_once(&slot, Ok(answer));
    });
    // SAFETY: documented class method on AVCaptureDevice taking a BOOL completion block.
    unsafe {
        let _: () = msg_send![
            cls,
            requestAccessForMediaType: &*media,
            completionHandler: &*handler
        ];
    }
    Box::pin(async move {
        receiver
            .await
            .unwrap_or_else(|_| Err(PermissionsError::new(ErrorKind::Backend)))
    })
}

#[cfg(target_vendor = "apple")]
fn photos_level(kind: Permission) -> isize {
    if kind == Permission::PhotosAddOnly {
        1
    } else {
        2
    }
}

#[cfg(target_vendor = "apple")]
fn photos_status(kind: Permission) -> Result<RawStatus, PermissionsError> {
    let Some(cls) = photos_class() else {
        return unsupported_err();
    };
    // SAFETY: documented class methods on PHPhotoLibrary.
    let status: isize = unsafe {
        let has_level: bool =
            msg_send![cls, respondsToSelector: sel!(authorizationStatusForAccessLevel:)];
        if has_level {
            msg_send![cls, authorizationStatusForAccessLevel: photos_level(kind)]
        } else {
            msg_send![cls, authorizationStatus]
        }
    };
    Ok(raw_from_photos(status))
}

#[cfg(target_vendor = "apple")]
fn photos_prompt(kind: Permission) -> BackendFuture<'static, Result<RawStatus, PermissionsError>> {
    let keys: &[&str] = if kind == Permission::PhotosAddOnly {
        &[
            "NSPhotoLibraryAddUsageDescription",
            "NSPhotoLibraryUsageDescription",
        ]
    } else {
        &["NSPhotoLibraryUsageDescription"]
    };
    if let Err(err) = ensure_usage_keys(keys) {
        return Box::pin(ready(Err(err)));
    }
    let Some(cls) = photos_class() else {
        return Box::pin(ready(unsupported_err()));
    };
    let (sender, receiver) = oneshot::channel();
    let slot = Arc::new(Mutex::new(Some(sender)));
    let handler = RcBlock::new(move |status: isize| {
        finish_once(&slot, Ok(raw_from_photos(status)));
    });
    // SAFETY: documented class methods on PHPhotoLibrary taking a PHAuthorizationStatus block.
    unsafe {
        let has_level: bool =
            msg_send![cls, respondsToSelector: sel!(requestAuthorizationForAccessLevel:handler:)];
        if has_level {
            let _: () = msg_send![
                cls,
                requestAuthorizationForAccessLevel: photos_level(kind),
                handler: &*handler
            ];
        } else {
            let _: () = msg_send![cls, requestAuthorization: &*handler];
        }
    }
    Box::pin(async move {
        receiver
            .await
            .unwrap_or_else(|_| Err(PermissionsError::new(ErrorKind::Backend)))
    })
}

#[cfg(target_vendor = "apple")]
fn location_always_requested() -> bool {
    let defaults = NSUserDefaults::standardUserDefaults();
    let key = NSString::from_str(LOCATION_ALWAYS_REQUESTED_KEY);
    // SAFETY: documented method on NSUserDefaults.
    unsafe { msg_send![&*defaults, boolForKey: &*key] }
}

#[cfg(target_vendor = "apple")]
fn mark_location_always_requested() {
    let defaults = NSUserDefaults::standardUserDefaults();
    let key = NSString::from_str(LOCATION_ALWAYS_REQUESTED_KEY);
    // SAFETY: documented method on NSUserDefaults.
    unsafe {
        let _: () = msg_send![&*defaults, setBool: true, forKey: &*key];
    }
}

#[cfg(target_vendor = "apple")]
fn read_location_status(kind: Permission) -> Result<RawStatus, PermissionsError> {
    let Some(cls) = location_class() else {
        return unsupported_err();
    };
    // SAFETY: documented class methods on CLLocationManager.
    let enabled: bool = unsafe { msg_send![cls, locationServicesEnabled] };
    if !enabled {
        return Err(PermissionsError::new(ErrorKind::ServiceDisabled));
    }
    let status: i32 = unsafe { msg_send![cls, authorizationStatus] };
    Ok(raw_from_location(kind, status, location_always_requested()))
}

#[cfg(target_vendor = "apple")]
struct PendingLocation {
    kind: Permission,
    initial: i32,
    sender: Option<oneshot::Sender<RawStatus>>,
}

#[cfg(target_vendor = "apple")]
static PENDING_LOCATION: Mutex<Option<PendingLocation>> = Mutex::new(None);

#[cfg(target_vendor = "apple")]
struct LocationSession {
    _manager: Retained<AnyObject>,
    _delegate: Retained<LocationDelegate>,
}

#[cfg(target_vendor = "apple")]
thread_local! {
    static LOCATION_SESSION: RefCell<Option<LocationSession>> = const { RefCell::new(None) };
}

#[cfg(target_vendor = "apple")]
fn on_location_auth(status: i32) {
    let mut guard = PENDING_LOCATION
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let Some(pending) = guard.as_mut() else {
        return;
    };
    if status == pending.initial {
        return;
    }
    let always_requested = pending.kind == Permission::LocationAlways;
    let mapped = raw_from_location(pending.kind, status, always_requested);
    if let Some(sender) = pending.sender.take() {
        let _ = sender.send(mapped);
    }
    *guard = None;
}

#[cfg(target_vendor = "apple")]
define_class!(
    #[unsafe(super(NSObject))]
    #[name = "NshPermissionsLocationDelegate"]
    struct LocationDelegate;

    unsafe impl NSObjectProtocol for LocationDelegate {}

    impl LocationDelegate {
        #[unsafe(method(locationManagerDidChangeAuthorization:))]
        fn did_change(&self, manager: &AnyObject) {
            // SAFETY: `authorizationStatus` is a documented property on CLLocationManager.
            let status: i32 = unsafe { msg_send![manager, authorizationStatus] };
            on_location_auth(status);
        }

        #[unsafe(method(locationManager:didChangeAuthorizationStatus:))]
        fn legacy_did_change(&self, _manager: &AnyObject, status: i32) {
            on_location_auth(status);
        }
    }
);

#[cfg(target_vendor = "apple")]
fn location_prompt(
    kind: Permission,
) -> BackendFuture<'static, Result<RawStatus, PermissionsError>> {
    let keys: &[&str] = match kind {
        Permission::LocationAlways => &[
            "NSLocationAlwaysAndWhenInUseUsageDescription",
            "NSLocationAlwaysUsageDescription",
            "NSLocationUsageDescription",
        ],
        _ => &[
            "NSLocationWhenInUseUsageDescription",
            "NSLocationUsageDescription",
        ],
    };
    if let Err(err) = ensure_usage_keys(keys) {
        return Box::pin(ready(Err(err)));
    }
    Box::pin(async move {
        let current = run_blocking(move || read_location_status(kind)).await?;
        if current != RawStatus::NotDetermined {
            return Ok(current);
        }
        let Some(cls) = location_class() else {
            return unsupported_err();
        };
        let initial: i32 = run_blocking(move || {
            // SAFETY: documented class method on CLLocationManager.
            Ok(unsafe { msg_send![cls, authorizationStatus] })
        })
        .await?;
        let (sender, receiver) = oneshot::channel();
        {
            let mut guard = PENDING_LOCATION
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *guard = Some(PendingLocation {
                kind,
                initial,
                sender: Some(sender),
            });
        }
        DispatchQueue::main().exec_async(move || {
            // SAFETY: CLLocationManager and its delegate run on the main thread.
            unsafe {
                let manager: Retained<AnyObject> = msg_send![cls, new];
                let delegate: Retained<LocationDelegate> =
                    msg_send![LocationDelegate::alloc(), init];
                let _: () = msg_send![&*manager, setDelegate: &*delegate];
                if kind == Permission::LocationAlways {
                    mark_location_always_requested();
                    let _: () = msg_send![&*manager, requestAlwaysAuthorization];
                } else {
                    let _: () = msg_send![&*manager, requestWhenInUseAuthorization];
                }
                LOCATION_SESSION.with(|session| {
                    *session.borrow_mut() = Some(LocationSession {
                        _manager: manager,
                        _delegate: delegate,
                    });
                });
            }
        });
        let outcome = tokio::time::timeout(PROMPT_TIMEOUT, receiver).await;
        DispatchQueue::main().exec_async(|| {
            LOCATION_SESSION.with(|session| {
                *session.borrow_mut() = None;
            });
        });
        *PENDING_LOCATION
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        match outcome {
            Ok(Ok(status)) => Ok(status),
            Ok(Err(_)) => Err(PermissionsError::new(ErrorKind::Backend)),
            Err(_) => unanswered_location(kind, initial),
        }
    })
}

#[cfg(target_vendor = "apple")]
fn notifications_center() -> Result<Retained<AnyObject>, PermissionsError> {
    if !is_bundled() {
        return unsupported_err();
    }
    let Some(cls) = user_notifications_class() else {
        return unsupported_err();
    };
    // SAFETY: documented singleton accessor when the executable has a bundle identifier.
    Ok(unsafe { msg_send![cls, currentNotificationCenter] })
}

#[cfg(target_vendor = "apple")]
fn notifications_status() -> BackendFuture<'static, Result<RawStatus, PermissionsError>> {
    let center = match notifications_center() {
        Ok(center) => center,
        Err(err) => return Box::pin(ready(Err(err))),
    };
    let (sender, receiver) = oneshot::channel();
    let slot = Arc::new(Mutex::new(Some(sender)));
    let done = RcBlock::new(move |settings: *mut AnyObject| {
        // SAFETY: `settings` is a non-null UNNotificationSettings passed by UserNotifications.
        let status: isize = match unsafe { settings.as_ref() } {
            Some(settings) => unsafe { msg_send![settings, authorizationStatus] },
            None => 0,
        };
        finish_once(&slot, Ok(raw_from_notifications(status)));
    });
    // SAFETY: documented async method on UNUserNotificationCenter.
    unsafe {
        let _: () = msg_send![&*center, getNotificationSettingsWithCompletionHandler: &*done];
    }
    Box::pin(async move {
        receiver
            .await
            .unwrap_or_else(|_| Err(PermissionsError::new(ErrorKind::Backend)))
    })
}

#[cfg(target_vendor = "apple")]
fn notifications_prompt() -> BackendFuture<'static, Result<RawStatus, PermissionsError>> {
    let center = match notifications_center() {
        Ok(center) => center,
        Err(err) => return Box::pin(ready(Err(err))),
    };
    let (sender, receiver) = oneshot::channel();
    let slot = Arc::new(Mutex::new(Some(sender)));
    // UNAuthorizationOptionBadge (1) | Sound (2) | Alert (4).
    let options: usize = 1 | 2 | 4;
    let done = RcBlock::new(move |granted: Bool, error: *mut NSError| {
        // SAFETY: `error` is nil on success or a valid NSError from UserNotifications.
        if unsafe { error.as_ref() }.is_some() {
            finish_once(&slot, Err(PermissionsError::new(ErrorKind::Backend)));
            return;
        }
        let status = if granted.as_bool() {
            RawStatus::Granted
        } else {
            RawStatus::Denied
        };
        finish_once(&slot, Ok(status));
    });
    // SAFETY: documented async method on UNUserNotificationCenter.
    unsafe {
        let _: () = msg_send![
            &*center,
            requestAuthorizationWithOptions: options,
            completionHandler: &*done
        ];
    }
    Box::pin(async move {
        receiver
            .await
            .unwrap_or_else(|_| Err(PermissionsError::new(ErrorKind::Backend)))
    })
}

#[cfg(target_vendor = "apple")]
fn bluetooth_status() -> RawStatus {
    // SAFETY: documented class method on CBManager.
    raw_from_authorization(unsafe { CBManager::authorization_class() }.0)
}

#[cfg(target_vendor = "apple")]
fn central_manager() -> CbPtr<CBCentralManager> {
    // SAFETY: a nil delegate and queue are allowed; the manager only exists to make CoreBluetooth ask.
    let manager =
        unsafe { CBCentralManager::initWithDelegate_queue(CBCentralManager::alloc(), None, None) };
    CbPtr(manager)
}

#[cfg(target_vendor = "apple")]
fn bluetooth_prompt() -> BackendFuture<'static, Result<RawStatus, PermissionsError>> {
    Box::pin(async move {
        let current = bluetooth_status();
        if current != RawStatus::NotDetermined {
            return Ok(current);
        }
        ensure_usage_keys(&BLUETOOTH_USAGE_KEYS)?;
        let _manager = central_manager();
        decided(|| Ok(bluetooth_status())).await
    })
}

#[cfg(target_vendor = "apple")]
async fn decided(
    status: impl Fn() -> Result<RawStatus, PermissionsError>,
) -> Result<RawStatus, PermissionsError> {
    let started = std::time::Instant::now();
    loop {
        tokio::time::sleep(PROMPT_POLL).await;
        let current = status()?;
        if current != RawStatus::NotDetermined {
            return Ok(current);
        }
        if started.elapsed() >= PROMPT_TIMEOUT {
            return Err(PermissionsError::new(ErrorKind::Timeout));
        }
    }
}

#[cfg(target_vendor = "apple")]
fn speech_status() -> Result<RawStatus, PermissionsError> {
    let Some(cls) = speech_class() else {
        return unsupported_err();
    };
    // SAFETY: documented class method on SFSpeechRecognizer.
    let status: isize = unsafe { msg_send![cls, authorizationStatus] };
    Ok(raw_from_speech(status))
}

#[cfg(target_vendor = "apple")]
fn speech_prompt() -> BackendFuture<'static, Result<RawStatus, PermissionsError>> {
    if let Err(err) = ensure_usage_keys(&["NSSpeechRecognitionUsageDescription"]) {
        return Box::pin(ready(Err(err)));
    }
    let Some(cls) = speech_class() else {
        return Box::pin(ready(unsupported_err()));
    };
    let (sender, receiver) = oneshot::channel();
    let slot = Arc::new(Mutex::new(Some(sender)));
    let handler = RcBlock::new(move |status: isize| {
        finish_once(&slot, Ok(raw_from_speech(status)));
    });
    // SAFETY: documented class method on SFSpeechRecognizer.
    unsafe {
        let _: () = msg_send![cls, requestAuthorization: &*handler];
    }
    Box::pin(async move {
        receiver
            .await
            .unwrap_or_else(|_| Err(PermissionsError::new(ErrorKind::Backend)))
    })
}

#[cfg(target_vendor = "apple")]
fn event_entity_type(kind: Permission) -> usize {
    if kind == Permission::Reminders { 1 } else { 0 }
}

#[cfg(target_vendor = "apple")]
fn event_kit_status(kind: Permission) -> Result<RawStatus, PermissionsError> {
    let Some(cls) = event_store_class() else {
        return unsupported_err();
    };
    // SAFETY: documented class method on EKEventStore taking EKEntityType (0=Event, 1=Reminder).
    let status: isize = unsafe {
        msg_send![
            cls,
            authorizationStatusForEntityType: event_entity_type(kind)
        ]
    };
    Ok(raw_from_event_kit(status))
}

#[cfg(target_vendor = "apple")]
fn event_kit_prompt(
    kind: Permission,
) -> BackendFuture<'static, Result<RawStatus, PermissionsError>> {
    let keys: &[&str] = if kind == Permission::Reminders {
        &[
            "NSRemindersFullAccessUsageDescription",
            "NSRemindersUsageDescription",
        ]
    } else {
        &[
            "NSCalendarsFullAccessUsageDescription",
            "NSCalendarsUsageDescription",
        ]
    };
    if let Err(err) = ensure_usage_keys(keys) {
        return Box::pin(ready(Err(err)));
    }
    let Some(cls) = event_store_class() else {
        return Box::pin(ready(unsupported_err()));
    };
    let (sender, receiver) = oneshot::channel();
    let slot = Arc::new(Mutex::new(Some(sender)));
    let handler = RcBlock::new(move |granted: Bool, error: *mut NSError| {
        // SAFETY: `error` is nil on success or a valid NSError from EventKit.
        if unsafe { error.as_ref() }.is_some() && !granted.as_bool() {
            finish_once(&slot, Ok(RawStatus::Denied));
            return;
        }
        finish_once(
            &slot,
            Ok(if granted.as_bool() {
                RawStatus::Granted
            } else {
                RawStatus::Denied
            }),
        );
    });
    // SAFETY: documented instance methods on EKEventStore (iOS 17+/macOS 14+ and legacy fallback).
    unsafe {
        let store: Retained<AnyObject> = msg_send![cls, new];
        if kind == Permission::Reminders {
            let modern: bool = msg_send![&*store, respondsToSelector: sel!(requestFullAccessToRemindersWithCompletion:)];
            if modern {
                let _: () =
                    msg_send![&*store, requestFullAccessToRemindersWithCompletion: &*handler];
            } else {
                let _: () = msg_send![
                    &*store,
                    requestAccessToEntityType: 1usize,
                    completion: &*handler
                ];
            }
        } else {
            let modern: bool = msg_send![&*store, respondsToSelector: sel!(requestFullAccessToEventsWithCompletion:)];
            if modern {
                let _: () = msg_send![&*store, requestFullAccessToEventsWithCompletion: &*handler];
            } else {
                let _: () = msg_send![
                    &*store,
                    requestAccessToEntityType: 0usize,
                    completion: &*handler
                ];
            }
        }
    }
    Box::pin(async move {
        receiver
            .await
            .unwrap_or_else(|_| Err(PermissionsError::new(ErrorKind::Backend)))
    })
}

#[cfg(target_vendor = "apple")]
fn contacts_status() -> Result<RawStatus, PermissionsError> {
    let Some(cls) = contacts_class() else {
        return unsupported_err();
    };
    // SAFETY: documented class method on CNContactStore taking CNEntityTypeContacts (0).
    let status: isize = unsafe { msg_send![cls, authorizationStatusForEntityType: 0isize] };
    Ok(raw_from_contacts(status))
}

#[cfg(target_vendor = "apple")]
fn contacts_prompt() -> BackendFuture<'static, Result<RawStatus, PermissionsError>> {
    if let Err(err) = ensure_usage_keys(&["NSContactsUsageDescription"]) {
        return Box::pin(ready(Err(err)));
    }
    let Some(cls) = contacts_class() else {
        return Box::pin(ready(unsupported_err()));
    };
    let (sender, receiver) = oneshot::channel();
    let slot = Arc::new(Mutex::new(Some(sender)));
    let handler = RcBlock::new(move |granted: Bool, _error: *mut NSError| {
        let answer = if granted.as_bool() {
            contacts_status().unwrap_or(RawStatus::Granted)
        } else {
            RawStatus::Denied
        };
        finish_once(&slot, Ok(answer));
    });
    // SAFETY: documented method on CNContactStore taking CNEntityTypeContacts (0).
    unsafe {
        let store: Retained<AnyObject> = msg_send![cls, new];
        let _: () = msg_send![
            &*store,
            requestAccessForEntityType: 0isize,
            completionHandler: &*handler
        ];
    }
    Box::pin(async move {
        receiver
            .await
            .unwrap_or_else(|_| Err(PermissionsError::new(ErrorKind::Backend)))
    })
}

#[cfg(target_vendor = "apple")]
fn motion_status() -> Result<RawStatus, PermissionsError> {
    let Some(cls) = motion_class() else {
        return unsupported_err();
    };
    // SAFETY: documented class method on both CoreMotion managers.
    let status: isize = unsafe { msg_send![cls, authorizationStatus] };
    Ok(raw_from_motion(status))
}

#[cfg(target_os = "macos")]
fn motion_prompt() -> BackendFuture<'static, Result<RawStatus, PermissionsError>> {
    if let Err(err) = ensure_usage_keys(&["NSMotionUsageDescription"]) {
        return Box::pin(ready(Err(err)));
    }
    let Some(cls) = motion_class() else {
        return Box::pin(ready(unsupported_err()));
    };
    Box::pin(async move {
        let current = motion_status()?;
        if current != RawStatus::NotDetermined {
            return Ok(current);
        }
        let handler = RcBlock::new(|_motion: *mut AnyObject, _error: *mut NSError| {});
        // SAFETY: documented methods on CMHeadphoneMotionManager; starting updates makes macOS ask.
        let manager: Retained<AnyObject> = unsafe { msg_send![cls, new] };
        let queue = NSOperationQueue::mainQueue();
        // SAFETY: as above.
        unsafe {
            let _: () = msg_send![
                &*manager,
                startDeviceMotionUpdatesToQueue: &*queue,
                withHandler: &*handler
            ];
        }
        let answer = decided(motion_status).await;
        // SAFETY: as above.
        let _: () = unsafe { msg_send![&*manager, stopDeviceMotionUpdates] };
        answer
    })
}

#[cfg(target_os = "ios")]
fn motion_prompt() -> BackendFuture<'static, Result<RawStatus, PermissionsError>> {
    if let Err(err) = ensure_usage_keys(&["NSMotionUsageDescription"]) {
        return Box::pin(ready(Err(err)));
    }
    let Some(cls) = motion_class() else {
        return Box::pin(ready(unsupported_err()));
    };
    let (sender, receiver) = oneshot::channel();
    let slot = Arc::new(Mutex::new(Some(sender)));
    let handler = RcBlock::new(move |_activities: *mut AnyObject, _error: *mut NSError| {
        let answer = motion_status().unwrap_or(RawStatus::Denied);
        finish_once(&slot, Ok(answer));
    });
    // SAFETY: documented method on CMMotionActivityManager that triggers the authorization prompt.
    unsafe {
        let manager: Retained<AnyObject> = msg_send![cls, new];
        let today = NSDate::new();
        let queue = NSOperationQueue::mainQueue();
        let _: () = msg_send![
            &*manager,
            queryActivityStartingFromDate: &*today,
            toDate: &*today,
            toQueue: &*queue,
            withHandler: &*handler
        ];
    }
    Box::pin(async move {
        receiver
            .await
            .unwrap_or_else(|_| Err(PermissionsError::new(ErrorKind::Backend)))
    })
}

#[cfg(target_vendor = "apple")]
fn media_library_status() -> Result<RawStatus, PermissionsError> {
    let Some(cls) = media_library_class() else {
        return unsupported_err();
    };
    // SAFETY: documented class method on MPMediaLibrary and SKCloudServiceController.
    let status: isize = unsafe { msg_send![cls, authorizationStatus] };
    Ok(raw_from_media_library(status))
}

#[cfg(target_vendor = "apple")]
fn media_library_prompt() -> BackendFuture<'static, Result<RawStatus, PermissionsError>> {
    if let Err(err) = ensure_usage_keys(&["NSAppleMusicUsageDescription"]) {
        return Box::pin(ready(Err(err)));
    }
    let Some(cls) = media_library_class() else {
        return Box::pin(ready(unsupported_err()));
    };
    let (sender, receiver) = oneshot::channel();
    let slot = Arc::new(Mutex::new(Some(sender)));
    let handler = RcBlock::new(move |status: isize| {
        finish_once(&slot, Ok(raw_from_media_library(status)));
    });
    // SAFETY: documented class method on MPMediaLibrary and SKCloudServiceController.
    unsafe {
        let _: () = msg_send![cls, requestAuthorization: &*handler];
    }
    Box::pin(async move {
        receiver
            .await
            .unwrap_or_else(|_| Err(PermissionsError::new(ErrorKind::Backend)))
    })
}

#[cfg(target_vendor = "apple")]
fn att_status() -> Result<RawStatus, PermissionsError> {
    let Some(cls) = att_class() else {
        return Ok(RawStatus::Granted);
    };
    // SAFETY: documented class method on ATTrackingManager.
    let status: usize = unsafe { msg_send![cls, trackingAuthorizationStatus] };
    Ok(raw_from_att(status))
}

#[cfg(target_vendor = "apple")]
fn att_prompt() -> BackendFuture<'static, Result<RawStatus, PermissionsError>> {
    if let Err(err) = ensure_usage_keys(&["NSUserTrackingUsageDescription"]) {
        return Box::pin(ready(Err(err)));
    }
    let Some(cls) = att_class() else {
        return Box::pin(ready(Ok(RawStatus::Granted)));
    };
    let (sender, receiver) = oneshot::channel();
    let slot = Arc::new(Mutex::new(Some(sender)));
    let handler = RcBlock::new(move |status: usize| {
        finish_once(&slot, Ok(raw_from_att(status)));
    });
    // SAFETY: documented class method on ATTrackingManager.
    unsafe {
        let _: () = msg_send![
            cls,
            requestTrackingAuthorizationWithCompletionHandler: &*handler
        ];
    }
    Box::pin(async move {
        receiver
            .await
            .unwrap_or_else(|_| Err(PermissionsError::new(ErrorKind::Backend)))
    })
}

#[cfg(target_os = "ios")]
fn open_platform_settings(
    _kind: Permission,
) -> BackendFuture<'static, Result<(), PermissionsError>> {
    let (sender, receiver) = oneshot::channel();
    let slot = Arc::new(Mutex::new(Some(sender)));
    DispatchQueue::main().exec_async(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            finish_once(&slot, Err(PermissionsError::new(ErrorKind::Backend)));
            return;
        };
        let Some(url) = (unsafe { NSURL::URLWithString(UIApplicationOpenSettingsURLString) })
        else {
            finish_once(&slot, Err(PermissionsError::new(ErrorKind::Backend)));
            return;
        };
        let app = UIApplication::sharedApplication(mtm);
        let options = objc2_foundation::NSDictionary::new();
        let slot_done = Arc::clone(&slot);
        let completion = RcBlock::new(move |opened: Bool| {
            let result = if opened.as_bool() {
                Ok(())
            } else {
                Err(PermissionsError::new(ErrorKind::Backend))
            };
            finish_once(&slot_done, result);
        });
        // SAFETY: UIApplication::openURL_options_completionHandler is called on the main thread.
        unsafe {
            app.openURL_options_completionHandler(&url, &options, Some(&completion));
        }
    });
    Box::pin(async move {
        receiver
            .await
            .unwrap_or_else(|_| Err(PermissionsError::new(ErrorKind::Backend)))
    })
}

#[cfg(target_os = "macos")]
fn macos_settings_url(kind: Permission) -> &'static str {
    match kind {
        Permission::Camera => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Camera"
        }
        Permission::Microphone => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
        }
        Permission::Photos | Permission::PhotosAddOnly => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Photos"
        }
        Permission::Location | Permission::LocationAlways | Permission::LocationWhenInUse => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_LocationServices"
        }
        Permission::Notifications => {
            "x-apple.systempreferences:com.apple.Notifications-Settings.extension"
        }
        Permission::Bluetooth => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Bluetooth"
        }
        Permission::Speech => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_SpeechRecognition"
        }
        Permission::Calendar => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars"
        }
        Permission::Contacts => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Contacts"
        }
        Permission::Reminders => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Reminders"
        }
        Permission::Motion | Permission::MediaLibrary | Permission::AppTrackingTransparency => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy"
        }
    }
}

#[cfg(target_os = "macos")]
fn open_platform_settings(
    kind: Permission,
) -> BackendFuture<'static, Result<(), PermissionsError>> {
    let url_str = NSString::from_str(macos_settings_url(kind));
    let Some(url) = NSURL::URLWithString(&url_str) else {
        return Box::pin(ready(Err(PermissionsError::new(ErrorKind::Backend))));
    };
    let opened = NSWorkspace::sharedWorkspace().openURL(&url);
    Box::pin(ready(if opened {
        Ok(())
    } else {
        Err(PermissionsError::new(ErrorKind::Backend))
    }))
}

#[cfg(target_vendor = "apple")]
struct AppleRouter;

#[cfg(target_vendor = "apple")]
impl AppleRaw for AppleRouter {
    fn raw_status(
        &self,
        kind: Permission,
    ) -> BackendFuture<'_, Result<RawStatus, PermissionsError>> {
        match kind {
            Permission::Camera | Permission::Microphone => Box::pin(ready(av_status(kind))),
            Permission::Photos | Permission::PhotosAddOnly => Box::pin(ready(photos_status(kind))),
            Permission::Location | Permission::LocationAlways | Permission::LocationWhenInUse => {
                run_blocking(move || read_location_status(kind))
            }
            Permission::Notifications => notifications_status(),
            Permission::Bluetooth => Box::pin(ready(Ok(bluetooth_status()))),
            Permission::Speech => Box::pin(ready(speech_status())),
            Permission::Calendar | Permission::Reminders => Box::pin(ready(event_kit_status(kind))),
            Permission::Contacts => Box::pin(ready(contacts_status())),
            Permission::Motion => Box::pin(ready(motion_status())),
            Permission::MediaLibrary => Box::pin(ready(media_library_status())),
            Permission::AppTrackingTransparency => Box::pin(ready(att_status())),
        }
    }

    fn prompt(&self, kind: Permission) -> BackendFuture<'_, Result<RawStatus, PermissionsError>> {
        match kind {
            Permission::Camera | Permission::Microphone => av_prompt(kind),
            Permission::Photos | Permission::PhotosAddOnly => photos_prompt(kind),
            Permission::Location | Permission::LocationAlways | Permission::LocationWhenInUse => {
                location_prompt(kind)
            }
            Permission::Notifications => notifications_prompt(),
            Permission::Bluetooth => bluetooth_prompt(),
            Permission::Speech => speech_prompt(),
            Permission::Calendar | Permission::Reminders => event_kit_prompt(kind),
            Permission::Contacts => contacts_prompt(),
            Permission::Motion => motion_prompt(),
            Permission::MediaLibrary => media_library_prompt(),
            Permission::AppTrackingTransparency => att_prompt(),
        }
    }

    fn open_settings(&self, kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
        open_platform_settings(kind)
    }
}

pub fn default_backend() -> Arc<dyn PermissionBackend> {
    #[cfg(target_vendor = "apple")]
    {
        Arc::new(AppleBridge::new(AppleRouter))
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        Arc::new(AppleBridge::new(NshHostRaw))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use super::*;

    const EVERY_KIND: [Permission; 16] = [
        Permission::Camera,
        Permission::Microphone,
        Permission::Photos,
        Permission::PhotosAddOnly,
        Permission::Location,
        Permission::LocationAlways,
        Permission::LocationWhenInUse,
        Permission::Notifications,
        Permission::Bluetooth,
        Permission::Speech,
        Permission::Calendar,
        Permission::Contacts,
        Permission::Reminders,
        Permission::Motion,
        Permission::MediaLibrary,
        Permission::AppTrackingTransparency,
    ];

    #[derive(Clone)]
    struct Script {
        state: Arc<Mutex<ScriptState>>,
    }

    struct ScriptState {
        status: RawStatus,
        answer: Option<RawStatus>,
        prompts: usize,
        settings_ok: bool,
    }

    impl Script {
        fn new(status: RawStatus) -> Self {
            Self {
                state: Arc::new(Mutex::new(ScriptState {
                    status,
                    answer: Some(RawStatus::Granted),
                    prompts: 0,
                    settings_ok: true,
                })),
            }
        }

        fn lock(&self) -> MutexGuard<'_, ScriptState> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn set_answer(&self, answer: Option<RawStatus>) {
            self.lock().answer = answer;
        }

        fn set_settings_ok(&self, ok: bool) {
            self.lock().settings_ok = ok;
        }

        fn prompts(&self) -> usize {
            self.lock().prompts
        }
    }

    impl AppleRaw for Script {
        fn raw_status(
            &self,
            _kind: Permission,
        ) -> BackendFuture<'_, Result<RawStatus, PermissionsError>> {
            Box::pin(ready(Ok(self.lock().status)))
        }

        fn prompt(
            &self,
            _kind: Permission,
        ) -> BackendFuture<'_, Result<RawStatus, PermissionsError>> {
            let mut state = self.lock();
            state.prompts += 1;
            let answer = state.answer;
            if let Some(chosen) = answer {
                state.status = chosen;
            }
            Box::pin(ready(
                answer.ok_or_else(|| PermissionsError::new(ErrorKind::Cancelled)),
            ))
        }

        fn open_settings(
            &self,
            _kind: Permission,
        ) -> BackendFuture<'_, Result<(), PermissionsError>> {
            let ok = self.lock().settings_ok;
            Box::pin(ready(if ok {
                Ok(())
            } else {
                Err(PermissionsError::new(ErrorKind::BridgeUnavailable))
            }))
        }
    }

    struct MissingBridge;

    impl AppleRaw for MissingBridge {
        fn raw_status(
            &self,
            _kind: Permission,
        ) -> BackendFuture<'_, Result<RawStatus, PermissionsError>> {
            Box::pin(ready(Err(PermissionsError::new(
                ErrorKind::BridgeUnavailable,
            ))))
        }

        fn prompt(
            &self,
            _kind: Permission,
        ) -> BackendFuture<'_, Result<RawStatus, PermissionsError>> {
            Box::pin(ready(Err(PermissionsError::new(
                ErrorKind::BridgeUnavailable,
            ))))
        }

        fn open_settings(
            &self,
            _kind: Permission,
        ) -> BackendFuture<'_, Result<(), PermissionsError>> {
            Box::pin(ready(Err(PermissionsError::new(
                ErrorKind::BridgeUnavailable,
            ))))
        }
    }

    #[tokio::test]
    async fn ios_prompt_once_then_permanent_denial() {
        let script = Script::new(RawStatus::NotDetermined);
        script.set_answer(Some(RawStatus::Denied));
        let backend = AppleBridge::new(script.clone());

        assert_eq!(
            backend.request(Permission::Photos).await.unwrap(),
            Status::PermanentlyDenied
        );
        assert_eq!(script.prompts(), 1, "the prompt ran exactly once");

        assert_eq!(
            backend.check(Permission::Photos).await.unwrap(),
            Status::PermanentlyDenied
        );
        assert_eq!(
            backend.request(Permission::Photos).await.unwrap(),
            Status::PermanentlyDenied
        );
        assert_eq!(
            script.prompts(),
            1,
            "after the denial, no call touches the prompt again"
        );
    }

    #[test]
    fn apple_bluetooth_maps_authorization_statuses() {
        assert_eq!(raw_from_authorization(0), RawStatus::NotDetermined);
        assert_eq!(raw_from_authorization(1), RawStatus::Restricted);
        assert_eq!(raw_from_authorization(2), RawStatus::Denied);
        assert_eq!(raw_from_authorization(3), RawStatus::Granted);
        assert_eq!(raw_from_authorization(-1), RawStatus::NotDetermined);
        assert_eq!(raw_from_authorization(4), RawStatus::NotDetermined);
    }

    #[test]
    fn apple_framework_status_mappings_match_apple_enums() {
        assert_eq!(raw_from_photos(4), RawStatus::Limited);
        assert_eq!(raw_from_speech(1), RawStatus::Denied);
        assert_eq!(raw_from_speech(2), RawStatus::Restricted);
        assert_eq!(raw_from_media_library(1), RawStatus::Denied);
        assert_eq!(raw_from_media_library(2), RawStatus::Restricted);
        assert_eq!(raw_from_notifications(2), RawStatus::Granted);
        assert_eq!(raw_from_notifications(1), RawStatus::Denied);
        assert_eq!(raw_from_event_kit(3), RawStatus::Granted);
        assert_eq!(raw_from_event_kit(4), RawStatus::Denied);
        assert_eq!(raw_from_contacts(4), RawStatus::Granted);
        assert_eq!(raw_from_motion(3), RawStatus::Granted);
        assert_eq!(raw_from_att(3), RawStatus::Granted);
        assert_eq!(
            raw_from_location(Permission::LocationWhenInUse, 4, false),
            RawStatus::Granted
        );
        assert_eq!(
            raw_from_location(Permission::LocationAlways, 4, false),
            RawStatus::NotDetermined
        );
        assert_eq!(
            raw_from_location(Permission::LocationAlways, 4, true),
            RawStatus::Denied
        );
    }

    #[cfg(target_vendor = "apple")]
    #[tokio::test]
    async fn apple_bluetooth_check_does_not_prompt() {
        let backend = default_backend();
        let answer = backend.check(Permission::Bluetooth).await;
        assert!(
            answer.is_ok(),
            "check must answer without an error: {answer:?}"
        );
    }

    #[cfg(target_vendor = "apple")]
    #[tokio::test]
    async fn apple_checks_never_report_bridge_unavailable() {
        let backend = default_backend();
        for kind in EVERY_KIND {
            if let Err(err) = backend.check(kind).await {
                assert_ne!(
                    err.kind(),
                    ErrorKind::BridgeUnavailable,
                    "{kind:?} reported BridgeUnavailable"
                );
            }
        }
    }

    #[tokio::test]
    async fn ios_missing_bridge_is_never_silent_denial() {
        let backend = AppleBridge::new(MissingBridge);
        for kind in EVERY_KIND {
            let check = backend.check(kind).await.unwrap_err();
            assert_eq!(check.kind(), ErrorKind::BridgeUnavailable, "{kind:?}");
            assert_eq!(check.code(), "ERR_PERMISSIONS_BRIDGE_UNAVAILABLE");

            let request = backend.request(kind).await.unwrap_err();
            assert_eq!(request.kind(), ErrorKind::BridgeUnavailable, "{kind:?}");

            let settings = backend.open_settings(kind).await.unwrap_err();
            assert_eq!(settings.kind(), ErrorKind::BridgeUnavailable, "{kind:?}");
        }
    }

    #[test]
    fn apple_bluetooth_prompt_needs_a_usage_string_in_a_bundled_app() {
        let declared = |key: &str| key == "NSBluetoothAlwaysUsageDescription";
        assert_eq!(
            usage_keys_allow(true, &BLUETOOTH_USAGE_KEYS, declared),
            Ok(())
        );
        assert_eq!(
            usage_keys_allow(false, &BLUETOOTH_USAGE_KEYS, |_| false),
            Ok(())
        );
        assert_eq!(
            usage_keys_allow(true, &BLUETOOTH_USAGE_KEYS, |_| false)
                .unwrap_err()
                .kind(),
            ErrorKind::Backend
        );
    }

    #[test]
    fn apple_kept_while_using_is_an_answer_not_a_timeout() {
        assert_eq!(
            unanswered_location(Permission::LocationAlways, 4),
            Ok(RawStatus::Denied)
        );
        for (kind, initial) in [
            (Permission::LocationAlways, 0),
            (Permission::LocationWhenInUse, 0),
            (Permission::Location, 4),
        ] {
            assert_eq!(
                unanswered_location(kind, initial).unwrap_err().kind(),
                ErrorKind::Timeout,
                "{kind:?}"
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn apple_media_library_and_motion_are_read_on_macos() {
        let backend = default_backend();
        for kind in [Permission::MediaLibrary, Permission::Motion] {
            let answer = backend.check(kind).await;
            assert!(answer.is_ok(), "{kind:?} must have a status: {answer:?}");
        }
    }

    #[tokio::test]
    async fn ios_limited_photos_is_distinct() {
        let script = Script::new(RawStatus::Limited);
        let backend = AppleBridge::new(script.clone());
        for kind in [
            Permission::Photos,
            Permission::PhotosAddOnly,
            Permission::MediaLibrary,
        ] {
            assert_eq!(
                backend.check(kind).await.unwrap(),
                Status::Limited,
                "{kind:?}"
            );
        }
        assert_eq!(
            backend.request(Permission::Photos).await.unwrap(),
            Status::Limited
        );
        assert_eq!(script.prompts(), 0, "limited needs no prompt");

        let answered = Script::new(RawStatus::NotDetermined);
        answered.set_answer(Some(RawStatus::Limited));
        let backend = AppleBridge::new(answered.clone());
        assert_eq!(
            backend.request(Permission::PhotosAddOnly).await.unwrap(),
            Status::Limited
        );
        assert_eq!(answered.prompts(), 1);

        let backend = AppleBridge::new(Script::new(RawStatus::Limited));
        assert_eq!(
            backend.check(Permission::Camera).await.unwrap_err().kind(),
            ErrorKind::Backend
        );
    }

    #[tokio::test]
    async fn ios_restricted_surfaces_as_restricted() {
        let script = Script::new(RawStatus::Restricted);
        let backend = AppleBridge::new(script.clone());

        assert_eq!(
            backend.check(Permission::Contacts).await.unwrap(),
            Status::Restricted
        );
        assert_eq!(
            backend.request(Permission::Contacts).await.unwrap(),
            Status::Restricted
        );
        assert_eq!(script.prompts(), 0);
    }

    #[tokio::test]
    async fn ios_not_determined_check_reads_denied_and_never_prompts() {
        let script = Script::new(RawStatus::NotDetermined);
        let backend = AppleBridge::new(script.clone());

        assert_eq!(
            backend.check(Permission::Camera).await.unwrap(),
            Status::Denied
        );
        assert_eq!(script.prompts(), 0, "check never prompts");
    }

    #[tokio::test]
    async fn ios_prompt_grant_maps_granted() {
        let script = Script::new(RawStatus::NotDetermined);
        script.set_answer(Some(RawStatus::Granted));
        let backend = AppleBridge::new(script.clone());

        assert_eq!(
            backend.request(Permission::Camera).await.unwrap(),
            Status::Granted
        );
        assert_eq!(script.prompts(), 1);
        assert_eq!(
            backend.check(Permission::Camera).await.unwrap(),
            Status::Granted
        );
        assert_eq!(script.prompts(), 1);
    }

    #[tokio::test]
    async fn ios_prompt_error_propagates() {
        let script = Script::new(RawStatus::NotDetermined);
        script.set_answer(None);
        let backend = AppleBridge::new(script);

        let error = backend.request(Permission::Speech).await.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Cancelled);
        assert_eq!(error.code(), "ERR_PERMISSIONS_CANCELLED");
    }

    #[tokio::test]
    async fn ios_open_settings_goes_through_the_seam() {
        let script = Script::new(RawStatus::Granted);
        let backend = AppleBridge::new(script.clone());

        backend.open_settings(Permission::Camera).await.unwrap();
        script.set_settings_ok(false);
        assert_eq!(
            backend
                .open_settings(Permission::Camera)
                .await
                .unwrap_err()
                .kind(),
            ErrorKind::BridgeUnavailable
        );
    }
}

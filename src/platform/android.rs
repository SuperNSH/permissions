use std::sync::Arc;

#[cfg(any(not(target_os = "android"), test))]
use std::future::ready;

#[cfg(target_os = "android")]
use std::{panic::catch_unwind, thread};

#[cfg(target_os = "android")]
use jni::{
    Env, JValue, jni_sig, jni_str,
    objects::{JObject, JObjectArray, JString},
    sys::jint,
    vm::JavaVM,
};

use crate::{
    backend::{BackendFuture, PermissionBackend},
    error::{ErrorKind, PermissionsError},
    permission::{Permission, Platform, supports},
    status::Status,
};

const SDK_WITH_RUNTIME_NOTIFICATIONS: u32 = 33;
const LAST_LEGACY_TARGET: u32 = 32;
const SDK_WITH_RUNTIME_BLUETOOTH: u32 = 31;
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const SDK_WITH_RUNTIME_MEDIA_IMAGES: u32 = 33;
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const SDK_WITH_PARTIAL_MEDIA_SELECTION: u32 = 34;
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const SDK_WITH_BACKGROUND_LOCATION: u32 = 29;
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const SDK_WITH_ACTIVITY_RECOGNITION: u32 = 29;
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const SDK_WITH_BODY_SENSORS: u32 = 20;
#[cfg(target_os = "android")]
const SDK_WITH_NOTIFICATION_ENABLED_API: u32 = 24;
#[cfg(target_os = "android")]
const SDK_WITH_APP_NOTIFICATION_SETTINGS: u32 = 26;

const BLUETOOTH: &str = "android.permission.BLUETOOTH";
const BLUETOOTH_ADMIN: &str = "android.permission.BLUETOOTH_ADMIN";
const BLUETOOTH_SCAN: &str = "android.permission.BLUETOOTH_SCAN";
const BLUETOOTH_CONNECT: &str = "android.permission.BLUETOOTH_CONNECT";
const BLUETOOTH_ADVERTISE: &str = "android.permission.BLUETOOTH_ADVERTISE";

const BLUETOOTH_RUNTIME: [&str; 3] = [BLUETOOTH_SCAN, BLUETOOTH_CONNECT, BLUETOOTH_ADVERTISE];
const BLUETOOTH_LEGACY: [&str; 2] = [BLUETOOTH, BLUETOOTH_ADMIN];

#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const CAMERA: &str = "android.permission.CAMERA";
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const RECORD_AUDIO: &str = "android.permission.RECORD_AUDIO";
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const READ_MEDIA_IMAGES: &str = "android.permission.READ_MEDIA_IMAGES";
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const READ_MEDIA_VIDEO: &str = "android.permission.READ_MEDIA_VIDEO";
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const READ_MEDIA_AUDIO: &str = "android.permission.READ_MEDIA_AUDIO";
#[cfg(target_os = "android")]
const READ_MEDIA_VISUAL_USER_SELECTED: &str = "android.permission.READ_MEDIA_VISUAL_USER_SELECTED";
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const READ_EXTERNAL_STORAGE: &str = "android.permission.READ_EXTERNAL_STORAGE";
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const ACCESS_FINE_LOCATION: &str = "android.permission.ACCESS_FINE_LOCATION";
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const ACCESS_COARSE_LOCATION: &str = "android.permission.ACCESS_COARSE_LOCATION";
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const ACCESS_BACKGROUND_LOCATION: &str = "android.permission.ACCESS_BACKGROUND_LOCATION";
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const POST_NOTIFICATIONS: &str = "android.permission.POST_NOTIFICATIONS";
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const READ_CALENDAR: &str = "android.permission.READ_CALENDAR";
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const WRITE_CALENDAR: &str = "android.permission.WRITE_CALENDAR";
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const READ_CONTACTS: &str = "android.permission.READ_CONTACTS";
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const WRITE_CONTACTS: &str = "android.permission.WRITE_CONTACTS";
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const BODY_SENSORS: &str = "android.permission.BODY_SENSORS";
#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
const ACTIVITY_RECOGNITION: &str = "android.permission.ACTIVITY_RECOGNITION";

#[cfg(target_os = "android")]
const GET_PERMISSIONS: jint = 0x0000_1000;
#[cfg(target_os = "android")]
const PERMISSION_GRANTED: jint = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Full,
    Partial,
    Missing,
}

#[cfg(target_os = "android")]
impl From<jni::errors::Error> for PermissionsError {
    fn from(_: jni::errors::Error) -> Self {
        Self::new(ErrorKind::Backend)
    }
}

#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
fn bluetooth_permissions(api: u32, target_sdk: u32) -> &'static [&'static str] {
    if api >= SDK_WITH_RUNTIME_BLUETOOTH && target_sdk >= SDK_WITH_RUNTIME_BLUETOOTH {
        &BLUETOOTH_RUNTIME
    } else {
        &BLUETOOTH_LEGACY
    }
}

#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
fn declared_subset(candidates: &[&'static str], manifest: &[String]) -> Vec<&'static str> {
    candidates
        .iter()
        .copied()
        .filter(|permission| manifest.iter().any(|name| name == permission))
        .collect()
}

#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
fn is_declared_in_manifest(
    kind: Permission,
    api: u32,
    target_sdk: u32,
    manifest: &[String],
) -> bool {
    match kind {
        Permission::Camera => all_declared(&[CAMERA], manifest),
        Permission::Microphone | Permission::Speech => all_declared(&[RECORD_AUDIO], manifest),
        Permission::Photos => {
            if api >= SDK_WITH_RUNTIME_MEDIA_IMAGES && target_sdk >= SDK_WITH_RUNTIME_MEDIA_IMAGES {
                all_declared(&[READ_MEDIA_IMAGES], manifest)
            } else {
                all_declared(&[READ_EXTERNAL_STORAGE], manifest)
            }
        }
        Permission::MediaLibrary => {
            if api >= SDK_WITH_RUNTIME_MEDIA_IMAGES && target_sdk >= SDK_WITH_RUNTIME_MEDIA_IMAGES {
                !declared_subset(
                    &[READ_MEDIA_IMAGES, READ_MEDIA_VIDEO, READ_MEDIA_AUDIO],
                    manifest,
                )
                .is_empty()
            } else {
                all_declared(&[READ_EXTERNAL_STORAGE], manifest)
            }
        }
        Permission::Location | Permission::LocationWhenInUse => {
            !declared_subset(&[ACCESS_FINE_LOCATION, ACCESS_COARSE_LOCATION], manifest).is_empty()
        }
        Permission::LocationAlways => {
            if api >= SDK_WITH_BACKGROUND_LOCATION {
                all_declared(&[ACCESS_BACKGROUND_LOCATION], manifest)
            } else {
                !declared_subset(&[ACCESS_FINE_LOCATION, ACCESS_COARSE_LOCATION], manifest)
                    .is_empty()
            }
        }
        Permission::Notifications => {
            if api < SDK_WITH_RUNTIME_NOTIFICATIONS || target_sdk <= LAST_LEGACY_TARGET {
                true
            } else {
                all_declared(&[POST_NOTIFICATIONS], manifest)
            }
        }
        Permission::Bluetooth => all_declared(bluetooth_permissions(api, target_sdk), manifest),
        Permission::Calendar => {
            !declared_subset(&[READ_CALENDAR, WRITE_CALENDAR], manifest).is_empty()
        }
        Permission::Contacts => {
            !declared_subset(&[READ_CONTACTS, WRITE_CONTACTS], manifest).is_empty()
        }
        Permission::Motion => {
            if api >= SDK_WITH_ACTIVITY_RECOGNITION {
                !declared_subset(&[BODY_SENSORS, ACTIVITY_RECOGNITION], manifest).is_empty()
            } else if api >= SDK_WITH_BODY_SENSORS {
                all_declared(&[BODY_SENSORS], manifest)
            } else {
                true
            }
        }
        Permission::PhotosAddOnly | Permission::Reminders | Permission::AppTrackingTransparency => {
            false
        }
    }
}

#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
fn runtime_permissions(
    kind: Permission,
    api: u32,
    target_sdk: u32,
    manifest: &[String],
) -> Vec<&'static str> {
    match kind {
        Permission::Camera => vec![CAMERA],
        Permission::Microphone | Permission::Speech => vec![RECORD_AUDIO],
        Permission::Photos => {
            if api >= SDK_WITH_RUNTIME_MEDIA_IMAGES && target_sdk >= SDK_WITH_RUNTIME_MEDIA_IMAGES {
                vec![READ_MEDIA_IMAGES]
            } else {
                vec![READ_EXTERNAL_STORAGE]
            }
        }
        Permission::MediaLibrary => {
            if api >= SDK_WITH_RUNTIME_MEDIA_IMAGES && target_sdk >= SDK_WITH_RUNTIME_MEDIA_IMAGES {
                declared_subset(
                    &[READ_MEDIA_IMAGES, READ_MEDIA_VIDEO, READ_MEDIA_AUDIO],
                    manifest,
                )
            } else {
                vec![READ_EXTERNAL_STORAGE]
            }
        }
        Permission::Location | Permission::LocationWhenInUse => {
            declared_subset(&[ACCESS_FINE_LOCATION, ACCESS_COARSE_LOCATION], manifest)
        }
        Permission::LocationAlways => {
            if api >= SDK_WITH_BACKGROUND_LOCATION {
                vec![ACCESS_BACKGROUND_LOCATION]
            } else {
                declared_subset(&[ACCESS_FINE_LOCATION, ACCESS_COARSE_LOCATION], manifest)
            }
        }
        Permission::Notifications => {
            if api < SDK_WITH_RUNTIME_NOTIFICATIONS || target_sdk <= LAST_LEGACY_TARGET {
                Vec::new()
            } else {
                vec![POST_NOTIFICATIONS]
            }
        }
        Permission::Bluetooth => {
            let required = bluetooth_permissions(api, target_sdk);
            if required == &BLUETOOTH_LEGACY[..] {
                Vec::new()
            } else {
                required.to_vec()
            }
        }
        Permission::Calendar => declared_subset(&[READ_CALENDAR, WRITE_CALENDAR], manifest),
        Permission::Contacts => declared_subset(&[READ_CONTACTS, WRITE_CONTACTS], manifest),
        Permission::Motion => {
            if api >= SDK_WITH_ACTIVITY_RECOGNITION {
                declared_subset(&[BODY_SENSORS, ACTIVITY_RECOGNITION], manifest)
            } else if api >= SDK_WITH_BODY_SENSORS {
                vec![BODY_SENSORS]
            } else {
                Vec::new()
            }
        }
        Permission::PhotosAddOnly | Permission::Reminders | Permission::AppTrackingTransparency => {
            Vec::new()
        }
    }
}

#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
fn missing_permissions<'a>(required: &[&'a str], granted: &[bool]) -> Vec<&'a str> {
    required
        .iter()
        .enumerate()
        .filter(|(index, _)| !granted.get(*index).copied().unwrap_or(false))
        .map(|(_, permission)| *permission)
        .collect()
}

#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
fn all_declared(required: &[&str], declared: &[String]) -> bool {
    required
        .iter()
        .all(|permission| declared.iter().any(|name| name == permission))
}

#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
fn any_suffices(kind: Permission, api: u32) -> bool {
    matches!(kind, Permission::Location | Permission::LocationWhenInUse)
        || (kind == Permission::LocationAlways && api < SDK_WITH_BACKGROUND_LOCATION)
}

#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
fn access_from(
    kind: Permission,
    api: u32,
    target_sdk: u32,
    required: &[&str],
    granted: &[bool],
    user_selected: bool,
) -> Access {
    let missing = missing_permissions(required, granted);
    if missing.is_empty() || (any_suffices(kind, api) && missing.len() < required.len()) {
        return Access::Full;
    }
    let selectable = api >= SDK_WITH_PARTIAL_MEDIA_SELECTION
        && target_sdk >= SDK_WITH_RUNTIME_MEDIA_IMAGES
        && missing
            .iter()
            .all(|name| *name == READ_MEDIA_IMAGES || *name == READ_MEDIA_VIDEO);
    if selectable && user_selected {
        Access::Partial
    } else {
        Access::Missing
    }
}

#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
fn refused_for_good(kind: Permission, api: u32, refused: &[bool]) -> bool {
    if any_suffices(kind, api) {
        !refused.is_empty() && refused.iter().all(|&refused| refused)
    } else {
        refused.iter().any(|&refused| refused)
    }
}

pub trait AndroidRaw: Send + Sync {
    fn declared(&self, kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>>;

    fn access(&self, kind: Permission) -> BackendFuture<'_, Result<Access, PermissionsError>>;

    fn refused(&self, kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>>;

    fn restricted(&self) -> BackendFuture<'_, Result<bool, PermissionsError>>;

    fn api_level(&self) -> BackendFuture<'_, Result<u32, PermissionsError>>;

    fn target_sdk(&self) -> BackendFuture<'_, Result<u32, PermissionsError>>;

    fn prompt(&self, kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>>;

    fn open_settings(&self, kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>>;
}

pub struct NshAndroidRaw;

#[cfg(not(target_os = "android"))]
fn unavailable<T: 'static>() -> BackendFuture<'static, Result<T, PermissionsError>> {
    Box::pin(ready(Err(PermissionsError::new(
        ErrorKind::BridgeUnavailable,
    ))))
}

#[cfg(not(target_os = "android"))]
impl AndroidRaw for NshAndroidRaw {
    fn declared(&self, _kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>> {
        unavailable()
    }

    fn access(&self, _kind: Permission) -> BackendFuture<'_, Result<Access, PermissionsError>> {
        unavailable()
    }

    fn refused(&self, _kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>> {
        unavailable()
    }

    fn restricted(&self) -> BackendFuture<'_, Result<bool, PermissionsError>> {
        unavailable()
    }

    fn api_level(&self) -> BackendFuture<'_, Result<u32, PermissionsError>> {
        unavailable()
    }

    fn target_sdk(&self) -> BackendFuture<'_, Result<u32, PermissionsError>> {
        unavailable()
    }

    fn prompt(&self, _kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
        unavailable()
    }

    fn open_settings(&self, _kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
        unavailable()
    }
}

#[cfg(target_os = "android")]
fn bridge_unavailable<T>() -> Result<T, PermissionsError> {
    Err(PermissionsError::new(ErrorKind::BridgeUnavailable))
}

#[cfg(target_os = "android")]
fn attached<R>(
    work: impl FnOnce(&mut Env<'_>) -> Result<R, PermissionsError>,
) -> Result<R, PermissionsError> {
    let Ok(context) = catch_unwind(ndk_context::android_context) else {
        return bridge_unavailable();
    };
    // SAFETY: ndk-context holds the process's own VM for as long as the process runs.
    let vm = unsafe { JavaVM::from_raw(context.vm().cast()) };
    vm.attach_current_thread(|env| {
        let result = work(env);
        if env.exception_check() {
            env.exception_clear();
        }
        result
    })
}

#[cfg(target_os = "android")]
fn off_thread<R: Send + 'static>(
    work: impl FnOnce() -> Result<R, PermissionsError> + Send + 'static,
) -> BackendFuture<'static, Result<R, PermissionsError>> {
    let (answered, listening) = tokio::sync::oneshot::channel();
    let spawned = thread::Builder::new()
        .name("nsh-permissions-android".to_owned())
        .spawn(move || {
            let _ = answered.send(work());
        });
    Box::pin(async move {
        if spawned.is_err() {
            return Err(PermissionsError::new(ErrorKind::Backend));
        }
        listening
            .await
            .unwrap_or_else(|_| Err(PermissionsError::new(ErrorKind::Backend)))
    })
}

#[cfg(target_os = "android")]
fn dispatched<R: Send + 'static>(
    work: impl FnOnce(&mut Env<'_>) -> Result<R, PermissionsError> + Send + 'static,
) -> BackendFuture<'static, Result<R, PermissionsError>> {
    off_thread(move || attached(work))
}

#[cfg(target_os = "android")]
fn prompt_error(error: nsh::permissions::PermissionError) -> PermissionsError {
    use nsh::permissions::PermissionError;
    PermissionsError::new(match error {
        PermissionError::NotStarted | PermissionError::NoActivity(_) => {
            ErrorKind::BridgeUnavailable
        }
        _ => ErrorKind::Backend,
    })
}

#[cfg(target_os = "android")]
fn app_context<'local>(env: &mut Env<'local>) -> Result<JObject<'local>, PermissionsError> {
    let context = ndk_context::android_context().context();
    if context.is_null() {
        return bridge_unavailable();
    }
    // SAFETY: a live global ref held by ndk-context for the process's lifetime.
    Ok(unsafe { JObject::from_raw(env, context.cast()) })
}

#[cfg(target_os = "android")]
fn sdk_int(env: &mut Env<'_>) -> Result<u32, PermissionsError> {
    let value = env
        .get_static_field(
            jni_str!("android/os/Build$VERSION"),
            jni_str!("SDK_INT"),
            jni_sig!("I"),
        )?
        .i()?;
    Ok(value.max(0) as u32)
}

#[cfg(target_os = "android")]
fn permission_granted(
    env: &mut Env<'_>,
    context: &JObject<'_>,
    permission: &JObject<'_>,
) -> Result<bool, PermissionsError> {
    Ok(env
        .call_method(
            context,
            jni_str!("checkSelfPermission"),
            jni_sig!("(Ljava/lang/String;)I"),
            &[JValue::Object(permission)],
        )?
        .i()?
        == PERMISSION_GRANTED)
}

#[cfg(target_os = "android")]
fn granted_flags(
    env: &mut Env<'_>,
    context: &JObject<'_>,
    required: &[&str],
) -> Result<Vec<bool>, PermissionsError> {
    let mut flags = Vec::with_capacity(required.len());
    for name in required {
        let permission: JObject<'_> = JString::from_str(env, *name)?.into();
        flags.push(permission_granted(env, context, &permission)?);
    }
    Ok(flags)
}

#[cfg(target_os = "android")]
fn manifest_permissions(env: &mut Env<'_>) -> Result<Vec<String>, PermissionsError> {
    let context = app_context(env)?;
    let package = env
        .call_method(
            &context,
            jni_str!("getPackageName"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?
        .l()?;
    let manager = env
        .call_method(
            &context,
            jni_str!("getPackageManager"),
            jni_sig!("()Landroid/content/pm/PackageManager;"),
            &[],
        )?
        .l()?;
    let info = env
        .call_method(
            &manager,
            jni_str!("getPackageInfo"),
            jni_sig!("(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;"),
            &[JValue::Object(&package), JValue::Int(GET_PERMISSIONS)],
        )?
        .l()?;
    let requested = env
        .get_field(
            &info,
            jni_str!("requestedPermissions"),
            jni_sig!("[Ljava/lang/String;"),
        )?
        .l()?;
    if requested.is_null() {
        return Ok(Vec::new());
    }
    let requested = env.cast_local::<JObjectArray<JString>>(requested)?;
    let mut names = Vec::with_capacity(requested.len(env)?);
    for index in 0..requested.len(env)? {
        names.push(requested.get_element(env, index)?.try_to_string(env)?);
    }
    Ok(names)
}

#[cfg(target_os = "android")]
fn notifications_enabled(
    env: &mut Env<'_>,
    context: &JObject<'_>,
) -> Result<bool, PermissionsError> {
    if sdk_int(env)? < SDK_WITH_NOTIFICATION_ENABLED_API {
        return Ok(true);
    }
    let service: JObject<'_> = JString::from_str(env, "notification")?.into();
    let manager = env
        .call_method(
            context,
            jni_str!("getSystemService"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
            &[JValue::Object(&service)],
        )?
        .l()?;
    if manager.is_null() {
        return Ok(true);
    }
    Ok(env
        .call_method(
            &manager,
            jni_str!("areNotificationsEnabled"),
            jni_sig!("()Z"),
            &[],
        )?
        .z()?)
}

#[cfg(target_os = "android")]
struct Required {
    api: u32,
    missing: Vec<&'static str>,
    access: Access,
}

#[cfg(target_os = "android")]
fn read_required(env: &mut Env<'_>, kind: Permission) -> Result<Required, PermissionsError> {
    let api = sdk_int(env)?;
    let target = target_sdk_int(env)?;
    let manifest = manifest_permissions(env)?;
    let names = runtime_permissions(kind, api, target, &manifest);
    let context = app_context(env)?;
    let flags = granted_flags(env, &context, &names)?;
    let missing = missing_permissions(&names, &flags);
    let access = if kind == Permission::Notifications
        && (api < SDK_WITH_RUNTIME_NOTIFICATIONS || target <= LAST_LEGACY_TARGET)
    {
        if notifications_enabled(env, &context)? {
            Access::Full
        } else {
            Access::Missing
        }
    } else {
        let selected: JObject<'_> = JString::from_str(env, READ_MEDIA_VISUAL_USER_SELECTED)?.into();
        let user_selected = permission_granted(env, &context, &selected)?;
        access_from(kind, api, target, &names, &flags, user_selected)
    };
    Ok(Required {
        api,
        missing,
        access,
    })
}

#[cfg(target_os = "android")]
fn read_refused(kind: Permission) -> Result<bool, PermissionsError> {
    let required = attached(move |env| read_required(env, kind))?;
    if required.missing.is_empty() {
        return Ok(false);
    }
    let states = nsh::permissions::states(&required.missing).map_err(prompt_error)?;
    let refused: Vec<bool> = states
        .iter()
        .map(|state| *state == nsh::permissions::Permission::Denied)
        .collect();
    Ok(refused_for_good(kind, required.api, &refused))
}

#[cfg(target_os = "android")]
fn read_declared(env: &mut Env<'_>, kind: Permission) -> Result<bool, PermissionsError> {
    let api = sdk_int(env)?;
    let target = target_sdk_int(env)?;
    let names = manifest_permissions(env)?;
    Ok(is_declared_in_manifest(kind, api, target, &names))
}

#[cfg(target_os = "android")]
fn read_api_level(env: &mut Env<'_>) -> Result<u32, PermissionsError> {
    sdk_int(env)
}

#[cfg(target_os = "android")]
fn target_sdk_int(env: &mut Env<'_>) -> Result<u32, PermissionsError> {
    let context = app_context(env)?;
    let info = env
        .call_method(
            &context,
            jni_str!("getApplicationInfo"),
            jni_sig!("()Landroid/content/pm/ApplicationInfo;"),
            &[],
        )?
        .l()?;
    let target = env
        .get_field(&info, jni_str!("targetSdkVersion"), jni_sig!("I"))?
        .i()?;
    Ok(target.max(0) as u32)
}

#[cfg(target_os = "android")]
fn read_target_sdk(env: &mut Env<'_>) -> Result<u32, PermissionsError> {
    target_sdk_int(env)
}

#[cfg(target_os = "android")]
fn launch_settings(env: &mut Env<'_>, kind: Permission) -> Result<(), PermissionsError> {
    let context = app_context(env)?;
    let package = env
        .call_method(
            &context,
            jni_str!("getPackageName"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?
        .l()?;
    let intent_class = env.find_class(jni_str!("android/content/Intent"))?;
    let intent = env.new_object(&intent_class, jni_sig!("()V"), &[])?;
    let api = sdk_int(env)?;
    if kind == Permission::Notifications && api >= SDK_WITH_APP_NOTIFICATION_SETTINGS {
        let action: JObject<'_> =
            JString::from_str(env, "android.settings.APP_NOTIFICATION_SETTINGS")?.into();
        env.call_method(
            &intent,
            jni_str!("setAction"),
            jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
            &[JValue::Object(&action)],
        )?;
        let key: JObject<'_> = JString::from_str(env, "android.provider.extra.APP_PACKAGE")?.into();
        env.call_method(
            &intent,
            jni_str!("putExtra"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;"),
            &[JValue::Object(&key), JValue::Object(&package)],
        )?;
    } else {
        let action: JObject<'_> =
            JString::from_str(env, "android.settings.APPLICATION_DETAILS_SETTINGS")?.into();
        env.call_method(
            &intent,
            jni_str!("setAction"),
            jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
            &[JValue::Object(&action)],
        )?;
        let category: JObject<'_> =
            JString::from_str(env, "android.intent.category.DEFAULT")?.into();
        env.call_method(
            &intent,
            jni_str!("addCategory"),
            jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
            &[JValue::Object(&category)],
        )?;
        let pkg_name = env.cast_local::<JString>(package)?.try_to_string(env)?;
        let uri_str: JObject<'_> = JString::from_str(env, format!("package:{pkg_name}"))?.into();
        let uri = env
            .call_static_method(
                jni_str!("android/net/Uri"),
                jni_str!("parse"),
                jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"),
                &[JValue::Object(&uri_str)],
            )?
            .l()?;
        env.call_method(
            &intent,
            jni_str!("setData"),
            jni_sig!("(Landroid/net/Uri;)Landroid/content/Intent;"),
            &[JValue::Object(&uri)],
        )?;
    }
    // FLAG_ACTIVITY_NEW_TASK | FLAG_ACTIVITY_NO_HISTORY | FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS
    let flags: jint = 0x1000_0000 | 0x4000_0000 | 0x0080_0000;
    env.call_method(
        &intent,
        jni_str!("addFlags"),
        jni_sig!("(I)Landroid/content/Intent;"),
        &[JValue::Int(flags)],
    )?;
    env.call_method(
        &context,
        jni_str!("startActivity"),
        jni_sig!("(Landroid/content/Intent;)V"),
        &[JValue::Object(&intent)],
    )?;
    Ok(())
}

#[cfg(target_os = "android")]
impl AndroidRaw for NshAndroidRaw {
    fn declared(&self, kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>> {
        dispatched(move |env| read_declared(env, kind))
    }

    fn access(&self, kind: Permission) -> BackendFuture<'_, Result<Access, PermissionsError>> {
        dispatched(move |env| Ok(read_required(env, kind)?.access))
    }

    fn refused(&self, kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>> {
        off_thread(move || read_refused(kind))
    }

    fn restricted(&self) -> BackendFuture<'_, Result<bool, PermissionsError>> {
        Box::pin(async { Ok(false) })
    }

    fn api_level(&self) -> BackendFuture<'_, Result<u32, PermissionsError>> {
        dispatched(read_api_level)
    }

    fn target_sdk(&self) -> BackendFuture<'_, Result<u32, PermissionsError>> {
        dispatched(read_target_sdk)
    }

    fn prompt(&self, kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
        Box::pin(async move {
            let required = dispatched(move |env| read_required(env, kind)).await?;
            nsh::permissions::request(&required.missing)
                .await
                .map(drop)
                .map_err(prompt_error)
        })
    }

    fn open_settings(&self, kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
        dispatched(move |env| launch_settings(env, kind))
    }
}

pub struct AndroidBridge<R: AndroidRaw> {
    raw: R,
}

impl<R: AndroidRaw> AndroidBridge<R> {
    pub fn new(raw: R) -> Self {
        Self { raw }
    }

    fn gate(kind: Permission) -> Result<(), PermissionsError> {
        if supports(Platform::Android, kind) {
            Ok(())
        } else {
            Err(PermissionsError::new(ErrorKind::UnsupportedPlatform))
        }
    }

    async fn current_status(&self, kind: Permission) -> Result<Status, PermissionsError> {
        Ok(match self.raw.access(kind).await? {
            Access::Full => Status::Granted,
            Access::Partial => Status::Limited,
            Access::Missing if self.raw.refused(kind).await? => Status::PermanentlyDenied,
            Access::Missing => Status::Denied,
        })
    }

    async fn settled_status(&self, kind: Permission) -> Result<Option<Status>, PermissionsError> {
        Self::gate(kind)?;
        if !self.raw.declared(kind).await? {
            return Ok(Some(Status::PermanentlyDenied));
        }
        if self.raw.restricted().await? {
            return Ok(Some(Status::Restricted));
        }
        if kind == Permission::Notifications && self.legacy_notifications().await? {
            return Ok(Some(if self.raw.access(kind).await? == Access::Full {
                Status::Granted
            } else {
                Status::PermanentlyDenied
            }));
        }
        Ok(None)
    }

    async fn legacy_notifications(&self) -> Result<bool, PermissionsError> {
        Ok(self.raw.api_level().await? < SDK_WITH_RUNTIME_NOTIFICATIONS
            || self.raw.target_sdk().await? <= LAST_LEGACY_TARGET)
    }

    async fn check_status(&self, kind: Permission) -> Result<Status, PermissionsError> {
        match self.settled_status(kind).await? {
            Some(status) => Ok(status),
            None => self.current_status(kind).await,
        }
    }

    async fn request_status(&self, kind: Permission) -> Result<Status, PermissionsError> {
        if let Some(status) = self.settled_status(kind).await? {
            return Ok(status);
        }
        if self.raw.access(kind).await? != Access::Missing {
            return self.current_status(kind).await;
        }
        if kind == Permission::LocationAlways
            && self.raw.api_level().await? >= SDK_WITH_BACKGROUND_LOCATION
        {
            let foreground = Permission::LocationWhenInUse;
            if !self.raw.declared(foreground).await? {
                return Ok(Status::PermanentlyDenied);
            }
            if self.raw.access(foreground).await? == Access::Missing {
                self.raw.prompt(foreground).await?;
                if self.raw.access(foreground).await? == Access::Missing {
                    return self.current_status(foreground).await;
                }
            }
        }
        self.raw.prompt(kind).await?;
        self.current_status(kind).await
    }
}

impl<R: AndroidRaw> PermissionBackend for AndroidBridge<R> {
    fn check(&self, kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>> {
        Box::pin(self.check_status(kind))
    }

    fn request(&self, kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>> {
        Box::pin(self.request_status(kind))
    }

    fn open_settings(&self, kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
        Box::pin(async move {
            Self::gate(kind)?;
            self.raw.open_settings(kind).await
        })
    }
}

pub fn default_backend() -> Arc<dyn PermissionBackend> {
    Arc::new(AndroidBridge::new(NshAndroidRaw))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex, PoisonError};

    struct Script {
        declared: bool,
        refused: bool,
        restricted: bool,
        access: Access,
        held: Vec<Permission>,
        answer: Access,
        api: u32,
        target: u32,
        dialogs: Arc<Mutex<Vec<Permission>>>,
    }

    impl Script {
        fn modern_device() -> Self {
            Self {
                declared: true,
                refused: false,
                restricted: false,
                access: Access::Full,
                held: Vec::new(),
                answer: Access::Full,
                api: SDK_WITH_RUNTIME_NOTIFICATIONS + 1,
                target: SDK_WITH_RUNTIME_NOTIFICATIONS + 1,
                dialogs: Arc::new(Mutex::new(Vec::new())),
            }
        }
    }

    fn done<T: Send + 'static>(value: T) -> BackendFuture<'static, Result<T, PermissionsError>> {
        Box::pin(ready(Ok(value)))
    }

    impl AndroidRaw for Script {
        fn declared(&self, _kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>> {
            done(self.declared)
        }

        fn access(&self, kind: Permission) -> BackendFuture<'_, Result<Access, PermissionsError>> {
            let prompted = self
                .dialogs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .contains(&kind);
            done(if self.held.contains(&kind) {
                Access::Full
            } else if prompted {
                self.answer
            } else {
                self.access
            })
        }

        fn refused(&self, _kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>> {
            done(self.refused)
        }

        fn restricted(&self) -> BackendFuture<'_, Result<bool, PermissionsError>> {
            done(self.restricted)
        }

        fn api_level(&self) -> BackendFuture<'_, Result<u32, PermissionsError>> {
            done(self.api)
        }

        fn target_sdk(&self) -> BackendFuture<'_, Result<u32, PermissionsError>> {
            done(self.target)
        }

        fn prompt(&self, kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
            self.dialogs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(kind);
            done(())
        }

        fn open_settings(
            &self,
            _kind: Permission,
        ) -> BackendFuture<'_, Result<(), PermissionsError>> {
            done(())
        }
    }

    fn bridged(
        change: impl FnOnce(&mut Script),
    ) -> (AndroidBridge<Script>, Arc<Mutex<Vec<Permission>>>) {
        let mut script = Script::modern_device();
        change(&mut script);
        let dialogs = Arc::clone(&script.dialogs);
        (AndroidBridge::new(script), dialogs)
    }

    fn started(dialogs: &Arc<Mutex<Vec<Permission>>>) -> usize {
        dialogs.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    fn asked(dialogs: &Arc<Mutex<Vec<Permission>>>) -> Vec<Permission> {
        dialogs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    #[test]
    fn android_bluetooth_permission_sets_follow_the_api_level() {
        assert_eq!(
            bluetooth_permissions(35, 35),
            [BLUETOOTH_SCAN, BLUETOOTH_CONNECT, BLUETOOTH_ADVERTISE],
            "API 35 and target 35 use the runtime set"
        );
        assert_eq!(
            bluetooth_permissions(35, 30),
            [BLUETOOTH, BLUETOOTH_ADMIN],
            "an Android 12+ device with target 30 keeps the legacy pair"
        );
        assert_eq!(
            bluetooth_permissions(30, 30),
            [BLUETOOTH, BLUETOOTH_ADMIN],
            "API 30 and lower is the legacy install-time pair"
        );
        assert_eq!(
            bluetooth_permissions(30, 35),
            [BLUETOOTH, BLUETOOTH_ADMIN],
            "the device API alone cannot select the runtime set"
        );
    }

    #[test]
    fn android_runtime_permissions_cover_every_supported_kind() {
        let all: Vec<String> = [
            CAMERA,
            RECORD_AUDIO,
            READ_MEDIA_IMAGES,
            READ_MEDIA_VIDEO,
            READ_MEDIA_AUDIO,
            ACCESS_FINE_LOCATION,
            ACCESS_COARSE_LOCATION,
            ACCESS_BACKGROUND_LOCATION,
            POST_NOTIFICATIONS,
            BLUETOOTH_SCAN,
            BLUETOOTH_CONNECT,
            BLUETOOTH_ADVERTISE,
            READ_CALENDAR,
            WRITE_CALENDAR,
            READ_CONTACTS,
            BODY_SENSORS,
            ACTIVITY_RECOGNITION,
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();

        assert_eq!(
            runtime_permissions(Permission::Camera, 35, 35, &all),
            [CAMERA]
        );
        assert_eq!(
            runtime_permissions(Permission::Microphone, 35, 35, &all),
            [RECORD_AUDIO]
        );
        assert_eq!(
            runtime_permissions(Permission::Speech, 35, 35, &all),
            [RECORD_AUDIO]
        );
        assert_eq!(
            runtime_permissions(Permission::Photos, 35, 35, &all),
            [READ_MEDIA_IMAGES]
        );
        assert_eq!(
            runtime_permissions(
                Permission::Photos,
                32,
                32,
                &[READ_EXTERNAL_STORAGE.to_owned()]
            ),
            [READ_EXTERNAL_STORAGE]
        );
        assert_eq!(
            runtime_permissions(Permission::LocationWhenInUse, 35, 35, &all),
            [ACCESS_FINE_LOCATION, ACCESS_COARSE_LOCATION]
        );
        assert_eq!(
            runtime_permissions(Permission::LocationAlways, 35, 35, &all),
            [ACCESS_BACKGROUND_LOCATION]
        );
        assert_eq!(
            runtime_permissions(Permission::LocationAlways, 28, 28, &all),
            [ACCESS_FINE_LOCATION, ACCESS_COARSE_LOCATION]
        );
        assert_eq!(
            runtime_permissions(Permission::Notifications, 35, 35, &all),
            [POST_NOTIFICATIONS]
        );
        assert!(runtime_permissions(Permission::Notifications, 32, 32, &all).is_empty());
        assert_eq!(
            runtime_permissions(Permission::Calendar, 35, 35, &all),
            [READ_CALENDAR, WRITE_CALENDAR]
        );
        assert_eq!(
            runtime_permissions(Permission::Contacts, 35, 35, &all),
            [READ_CONTACTS]
        );
        assert_eq!(
            runtime_permissions(Permission::Motion, 35, 35, &all),
            [BODY_SENSORS, ACTIVITY_RECOGNITION]
        );
        assert!(is_declared_in_manifest(Permission::Camera, 35, 35, &all));
        assert!(!is_declared_in_manifest(Permission::Camera, 35, 35, &[]));
        assert!(is_declared_in_manifest(
            Permission::Notifications,
            32,
            32,
            &[]
        ));
        assert!(!is_declared_in_manifest(
            Permission::Notifications,
            33,
            33,
            &[]
        ));
    }

    #[test]
    fn android_contacts_need_a_contacts_permission() {
        let accounts = vec!["android.permission.GET_ACCOUNTS".to_owned()];
        assert!(
            !is_declared_in_manifest(Permission::Contacts, 35, 35, &accounts),
            "GET_ACCOUNTS is not a contacts permission"
        );
        assert!(runtime_permissions(Permission::Contacts, 35, 35, &accounts).is_empty());

        let contacts = vec![READ_CONTACTS.to_owned(), WRITE_CONTACTS.to_owned()];
        assert!(is_declared_in_manifest(
            Permission::Contacts,
            35,
            35,
            &contacts
        ));
        assert_eq!(
            runtime_permissions(Permission::Contacts, 35, 35, &contacts),
            [READ_CONTACTS, WRITE_CONTACTS]
        );
    }

    #[test]
    fn android_bluetooth_missing_permissions_are_the_ungranted() {
        let required = bluetooth_permissions(35, 35);
        assert_eq!(
            missing_permissions(required, &[true, false, false]),
            [BLUETOOTH_CONNECT, BLUETOOTH_ADVERTISE]
        );
        assert!(
            missing_permissions(required, &[true, true, true]).is_empty(),
            "every permission is granted"
        );
        assert_eq!(
            missing_permissions(required, &[false]),
            [BLUETOOTH_SCAN, BLUETOOTH_CONNECT, BLUETOOTH_ADVERTISE],
            "a short answer counts as missing, never as granted"
        );
        assert_eq!(
            missing_permissions(bluetooth_permissions(30, 30), &[true, false]),
            [BLUETOOTH_ADMIN]
        );
    }

    #[test]
    fn android_bluetooth_declared_requires_every_permission() {
        let required = bluetooth_permissions(35, 35);
        let all = required
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>();
        assert!(all_declared(required, &all));
        let some = all[..2].to_vec();
        assert!(
            !all_declared(required, &some),
            "one missing is not declared"
        );
        assert!(!all_declared(required, &[]));
    }

    #[tokio::test]
    async fn android_bluetooth_check_does_not_start_dialog() {
        let (backend, dialogs) = bridged(|script| {
            script.access = Access::Missing;
        });
        assert_eq!(
            backend.check(Permission::Bluetooth).await,
            Ok(Status::Denied)
        );
        assert_eq!(started(&dialogs), 0, "check never shows a dialog");
    }

    #[tokio::test]
    async fn android_bluetooth_check_granted() {
        let (backend, dialogs) = bridged(|_| {});
        assert_eq!(
            backend.check(Permission::Bluetooth).await,
            Ok(Status::Granted)
        );
        assert_eq!(started(&dialogs), 0, "check never shows a dialog");
    }

    #[tokio::test]
    async fn android_bluetooth_check_undeclared_is_permanent() {
        let (backend, dialogs) = bridged(|script| script.declared = false);
        assert_eq!(
            backend.check(Permission::Bluetooth).await,
            Ok(Status::PermanentlyDenied)
        );
        assert_eq!(started(&dialogs), 0);
    }

    #[tokio::test]
    async fn android_bluetooth_denied_request_is_permanent() {
        let (backend, dialogs) = bridged(|script| {
            script.access = Access::Missing;
            script.answer = Access::Missing;
            script.refused = true;
        });
        assert_eq!(
            backend.request(Permission::Bluetooth).await,
            Ok(Status::PermanentlyDenied)
        );
        assert_eq!(started(&dialogs), 1);
    }

    #[tokio::test]
    async fn android_notification_refusal_is_permanent_once_nsh_remembers_it() {
        let (backend, dialogs) = bridged(|script| {
            script.access = Access::Missing;
            script.answer = Access::Missing;
        });
        assert_eq!(
            backend.check(Permission::Notifications).await,
            Ok(Status::Denied)
        );
        assert_eq!(started(&dialogs), 0, "check never shows a dialog");
        assert_eq!(
            backend.request(Permission::Notifications).await,
            Ok(Status::Denied)
        );
        assert_eq!(started(&dialogs), 1);

        let (backend, dialogs) = bridged(|script| {
            script.access = Access::Missing;
            script.answer = Access::Missing;
            script.refused = true;
        });
        assert_eq!(
            backend.check(Permission::Notifications).await,
            Ok(Status::PermanentlyDenied)
        );
        assert_eq!(
            backend.request(Permission::Notifications).await,
            Ok(Status::PermanentlyDenied)
        );
        assert_eq!(
            started(&dialogs),
            1,
            "a request still asks, in case the settings were reset"
        );
    }

    #[tokio::test]
    async fn android_target_sdk_32_never_shows_the_dialog() {
        let (backend, dialogs) = bridged(|script| script.target = LAST_LEGACY_TARGET);
        assert_eq!(
            backend.request(Permission::Notifications).await,
            Ok(Status::Granted)
        );
        assert_eq!(
            backend.check(Permission::Notifications).await,
            Ok(Status::Granted)
        );
        assert_eq!(started(&dialogs), 0, "the dialog never shows");

        let (backend, dialogs) = bridged(|script| {
            script.target = LAST_LEGACY_TARGET;
            script.declared = false;
        });
        assert_eq!(
            backend.request(Permission::Notifications).await,
            Ok(Status::PermanentlyDenied)
        );
        assert_eq!(started(&dialogs), 0);
    }

    #[tokio::test]
    async fn android_undeclared_kind_never_prompts() {
        let (backend, dialogs) = bridged(|script| script.declared = false);
        assert_eq!(
            backend.check(Permission::Camera).await,
            Ok(Status::PermanentlyDenied)
        );
        assert_eq!(
            backend.request(Permission::Camera).await,
            Ok(Status::PermanentlyDenied)
        );
        assert_eq!(started(&dialogs), 0);
    }

    #[tokio::test]
    async fn android_restricted_surfaces_as_restricted() {
        let (backend, dialogs) = bridged(|script| script.restricted = true);
        assert_eq!(
            backend.check(Permission::Camera).await,
            Ok(Status::Restricted)
        );
        assert_eq!(
            backend.request(Permission::Bluetooth).await,
            Ok(Status::Restricted)
        );
        assert_eq!(started(&dialogs), 0);
    }

    #[tokio::test]
    async fn android_unsupported_kinds_are_coded() {
        let (backend, _dialogs) = bridged(|_| {});
        for kind in [
            Permission::PhotosAddOnly,
            Permission::Reminders,
            Permission::AppTrackingTransparency,
        ] {
            assert_eq!(
                backend.check(kind).await.unwrap_err().code(),
                "ERR_PERMISSIONS_UNSUPPORTED_PLATFORM"
            );
            assert_eq!(
                backend.request(kind).await.unwrap_err().kind(),
                ErrorKind::UnsupportedPlatform
            );
            assert_eq!(
                backend.open_settings(kind).await.unwrap_err().kind(),
                ErrorKind::UnsupportedPlatform
            );
        }
    }

    #[tokio::test]
    async fn android_granted_dialog_maps_to_granted() {
        let (backend, dialogs) = bridged(|script| script.access = Access::Missing);
        assert_eq!(backend.check(Permission::Camera).await, Ok(Status::Denied));
        assert_eq!(started(&dialogs), 0, "check never shows a dialog");
        assert_eq!(
            backend.request(Permission::Notifications).await,
            Ok(Status::Granted)
        );
        assert_eq!(started(&dialogs), 1);
    }

    #[tokio::test]
    async fn android_legacy_notifications_are_granted_at_install() {
        let (backend, dialogs) = bridged(|script| script.api = SDK_WITH_RUNTIME_NOTIFICATIONS - 1);
        assert_eq!(
            backend.check(Permission::Notifications).await,
            Ok(Status::Granted)
        );
        assert_eq!(
            backend.request(Permission::Notifications).await,
            Ok(Status::Granted)
        );
        assert_eq!(
            started(&dialogs),
            0,
            "no runtime notification permission exists to ask for"
        );
    }

    #[tokio::test]
    async fn android_legacy_notifications_disabled_are_permanent() {
        let (backend, dialogs) = bridged(|script| {
            script.api = SDK_WITH_RUNTIME_NOTIFICATIONS - 1;
            script.access = Access::Missing;
        });
        assert_eq!(
            backend.check(Permission::Notifications).await,
            Ok(Status::PermanentlyDenied)
        );
        assert_eq!(
            backend.request(Permission::Notifications).await,
            Ok(Status::PermanentlyDenied)
        );
        assert_eq!(started(&dialogs), 0);
    }

    #[tokio::test]
    async fn android_location_denials_follow_the_remembered_refusal() {
        let kinds = [
            Permission::LocationAlways,
            Permission::LocationWhenInUse,
            Permission::Location,
        ];
        for (refused, expected) in [(false, Status::Denied), (true, Status::PermanentlyDenied)] {
            for kind in kinds {
                let (backend, _dialogs) = bridged(|script| {
                    script.access = Access::Missing;
                    script.answer = Access::Missing;
                    script.refused = refused;
                });
                assert_eq!(backend.request(kind).await, Ok(expected), "{kind:?}");
            }
        }
    }

    #[tokio::test]
    async fn android_every_dialog_kind_reports_a_permanent_refusal() {
        for (refused, expected) in [(false, Status::Denied), (true, Status::PermanentlyDenied)] {
            let (backend, dialogs) = bridged(|script| {
                script.access = Access::Missing;
                script.answer = Access::Missing;
                script.refused = refused;
            });
            for kind in [
                Permission::Camera,
                Permission::Microphone,
                Permission::Speech,
                Permission::Photos,
                Permission::MediaLibrary,
                Permission::Calendar,
                Permission::Contacts,
                Permission::Motion,
            ] {
                assert_eq!(backend.check(kind).await, Ok(expected), "{kind:?}");
                assert_eq!(backend.request(kind).await, Ok(expected), "{kind:?}");
            }
            assert_eq!(started(&dialogs), 8);
        }
    }

    #[tokio::test]
    async fn android_background_location_asks_for_foreground_first() {
        let (backend, dialogs) = bridged(|script| script.access = Access::Missing);
        assert_eq!(
            backend.request(Permission::LocationAlways).await,
            Ok(Status::Granted)
        );
        assert_eq!(
            asked(&dialogs),
            [Permission::LocationWhenInUse, Permission::LocationAlways]
        );

        let (backend, dialogs) = bridged(|script| {
            script.access = Access::Missing;
            script.answer = Access::Missing;
        });
        assert_eq!(
            backend.request(Permission::LocationAlways).await,
            Ok(Status::Denied)
        );
        assert_eq!(asked(&dialogs), [Permission::LocationWhenInUse]);

        let (backend, dialogs) = bridged(|script| {
            script.access = Access::Missing;
            script.held = vec![Permission::LocationWhenInUse];
        });
        assert_eq!(
            backend.request(Permission::LocationAlways).await,
            Ok(Status::Granted)
        );
        assert_eq!(asked(&dialogs), [Permission::LocationAlways]);

        let (backend, dialogs) = bridged(|script| {
            script.access = Access::Missing;
            script.api = SDK_WITH_BACKGROUND_LOCATION - 1;
            script.target = SDK_WITH_BACKGROUND_LOCATION - 1;
        });
        assert_eq!(
            backend.request(Permission::LocationAlways).await,
            Ok(Status::Granted)
        );
        assert_eq!(asked(&dialogs), [Permission::LocationAlways]);
    }

    #[tokio::test]
    async fn android_partial_media_selection_is_limited() {
        let (backend, dialogs) = bridged(|script| script.access = Access::Partial);
        for kind in [Permission::Photos, Permission::MediaLibrary] {
            assert_eq!(backend.check(kind).await, Ok(Status::Limited));
            assert_eq!(backend.request(kind).await, Ok(Status::Limited));
        }
        assert_eq!(started(&dialogs), 0);

        let (backend, _dialogs) = bridged(|script| {
            script.access = Access::Missing;
            script.answer = Access::Partial;
        });
        assert_eq!(
            backend.request(Permission::Photos).await,
            Ok(Status::Limited)
        );
    }

    #[test]
    fn android_selected_photos_are_partial_access() {
        let images = [READ_MEDIA_IMAGES];
        let library = [READ_MEDIA_IMAGES, READ_MEDIA_VIDEO, READ_MEDIA_AUDIO];
        let photos = Permission::Photos;
        assert_eq!(
            access_from(photos, 34, 34, &images, &[false], true),
            Access::Partial
        );
        assert_eq!(
            access_from(photos, 34, 34, &images, &[true], true),
            Access::Full
        );
        assert_eq!(
            access_from(photos, 34, 34, &images, &[false], false),
            Access::Missing
        );
        assert_eq!(
            access_from(photos, 33, 34, &images, &[false], true),
            Access::Missing
        );
        let media = Permission::MediaLibrary;
        assert_eq!(
            access_from(media, 34, 34, &library, &[false, false, true], true),
            Access::Partial
        );
        assert_eq!(
            access_from(media, 34, 34, &library, &[false, false, false], true),
            Access::Missing,
            "a photo selection says nothing about audio"
        );
    }

    #[test]
    fn android_one_location_permission_is_enough_below_background() {
        let both = [ACCESS_FINE_LOCATION, ACCESS_COARSE_LOCATION];
        let here = Permission::Location;
        assert_eq!(
            access_from(here, 34, 34, &both, &[false, true], false),
            Access::Full
        );
        assert_eq!(
            access_from(here, 34, 34, &both, &[false, false], false),
            Access::Missing
        );
        assert!(!refused_for_good(here, 34, &[true, false]));
        assert!(refused_for_good(here, 34, &[true, true]));
        assert!(!refused_for_good(here, 34, &[]));
        let contacts = [READ_CONTACTS, WRITE_CONTACTS];
        assert_eq!(
            access_from(
                Permission::Contacts,
                34,
                34,
                &contacts,
                &[true, false],
                false
            ),
            Access::Missing
        );
        assert!(refused_for_good(Permission::Contacts, 34, &[false, true]));
    }

    #[tokio::test]
    async fn android_open_settings_passes_through() {
        let (backend, _dialogs) = bridged(|_| {});
        assert_eq!(backend.open_settings(Permission::Camera).await, Ok(()));
    }

    #[cfg(not(target_os = "android"))]
    #[tokio::test]
    async fn android_default_backend_reports_the_missing_host_bridge() {
        let backend = default_backend();
        assert_eq!(
            backend.check(Permission::Camera).await.unwrap_err().kind(),
            ErrorKind::BridgeUnavailable
        );
        assert_eq!(
            backend
                .request(Permission::Camera)
                .await
                .unwrap_err()
                .kind(),
            ErrorKind::BridgeUnavailable
        );
        assert_eq!(
            backend
                .open_settings(Permission::Camera)
                .await
                .unwrap_err()
                .kind(),
            ErrorKind::BridgeUnavailable
        );
        assert_eq!(
            backend
                .open_settings(Permission::Bluetooth)
                .await
                .unwrap_err()
                .kind(),
            ErrorKind::BridgeUnavailable
        );
        let raw = NshAndroidRaw;
        for error in [
            raw.declared(Permission::Camera).await.err(),
            raw.access(Permission::Camera).await.err(),
            raw.refused(Permission::Camera).await.err(),
            raw.restricted().await.err(),
            raw.api_level().await.err(),
            raw.target_sdk().await.err(),
            raw.prompt(Permission::Camera).await.err(),
        ] {
            assert_eq!(
                error.map(|error| error.kind()),
                Some(ErrorKind::BridgeUnavailable)
            );
        }
    }
}

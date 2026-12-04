use std::{future::ready, sync::Arc};

#[cfg(target_os = "android")]
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

#[cfg(target_os = "android")]
use jni::{
    Env, JValue, jni_sig, jni_str,
    objects::{JObject, JObjectArray, JString},
    sys::{jint, jsize},
    vm::JavaVM,
};
#[cfg(target_os = "android")]
use libc::{RTLD_NOW, c_char, c_int, c_void};

use crate::{
    backend::{BackendFuture, PermissionBackend},
    error::{ErrorKind, PermissionsError},
    permission::{Permission, Platform, supports},
    status::Status,
};

const SDK_WITH_RUNTIME_NOTIFICATIONS: u32 = 33;

const LAST_LEGACY_TARGET: u32 = 32;

const SDK_WITH_RUNTIME_BLUETOOTH: u32 = 31;

const BLUETOOTH: &str = "android.permission.BLUETOOTH";
const BLUETOOTH_ADMIN: &str = "android.permission.BLUETOOTH_ADMIN";
const BLUETOOTH_SCAN: &str = "android.permission.BLUETOOTH_SCAN";
const BLUETOOTH_CONNECT: &str = "android.permission.BLUETOOTH_CONNECT";
const BLUETOOTH_ADVERTISE: &str = "android.permission.BLUETOOTH_ADVERTISE";

const BLUETOOTH_RUNTIME: [&str; 3] = [BLUETOOTH_SCAN, BLUETOOTH_CONNECT, BLUETOOTH_ADVERTISE];
const BLUETOOTH_LEGACY: [&str; 2] = [BLUETOOTH, BLUETOOTH_ADMIN];

#[cfg(target_os = "android")]
const REQUEST_CODE: jint = 1001;
#[cfg(target_os = "android")]
const GET_PERMISSIONS: jint = 0x0000_1000;
#[cfg(target_os = "android")]
const PERMISSION_GRANTED: jint = 0;
#[cfg(target_os = "android")]
const DIALOG_POLL: Duration = Duration::from_millis(200);
#[cfg(target_os = "android")]
const DIALOG_WINDOW: Duration = Duration::from_secs(25);
#[cfg(any(target_os = "android", test))]
const DIALOG_GRACE_MS: u64 = 1500;

#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
fn bluetooth_permissions(api: u32, target_sdk: u32) -> &'static [&'static str] {
    if api >= SDK_WITH_RUNTIME_BLUETOOTH && target_sdk >= SDK_WITH_RUNTIME_BLUETOOTH {
        &BLUETOOTH_RUNTIME
    } else {
        &BLUETOOTH_LEGACY
    }
}

#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
fn missing_permissions<'a>(required: &'a [&'a str], granted: &[bool]) -> Vec<&'a str> {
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DialogPoll {
    Waiting,
    Granted,
    Denied,
}

#[cfg_attr(not(any(target_os = "android", test)), expect(dead_code))]
fn poll_dialog(
    granted: bool,
    dialog_seen: bool,
    focused: bool,
    elapsed_ms: u64,
    grace_ms: u64,
) -> DialogPoll {
    if granted {
        return DialogPoll::Granted;
    }
    if !focused {
        return DialogPoll::Waiting;
    }
    if dialog_seen || elapsed_ms >= grace_ms {
        return DialogPoll::Denied;
    }
    DialogPoll::Waiting
}

pub trait AndroidRaw: Send + Sync {
    fn declared(&self, kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>>;

    fn rationale(&self, kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>>;

    fn restricted(&self) -> BackendFuture<'_, Result<bool, PermissionsError>>;

    fn api_level(&self) -> BackendFuture<'_, Result<u32, PermissionsError>>;

    fn target_sdk(&self) -> BackendFuture<'_, Result<u32, PermissionsError>>;

    fn granted(&self, kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>>;

    fn start_dialog(&self, kind: Permission)
    -> BackendFuture<'_, Result<Status, PermissionsError>>;

    fn open_settings(&self, kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>>;
}

pub struct NshAndroidRaw;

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

    fn rationale(&self, _kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>> {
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

    fn granted(&self, _kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>> {
        unavailable()
    }

    fn start_dialog(
        &self,
        _kind: Permission,
    ) -> BackendFuture<'_, Result<Status, PermissionsError>> {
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
impl From<jni::errors::Error> for PermissionsError {
    fn from(_: jni::errors::Error) -> Self {
        Self::new(ErrorKind::Backend)
    }
}

#[cfg(target_os = "android")]
type GetCreatedVms = unsafe extern "C" fn(*mut *mut jni::sys::JavaVM, jsize, *mut jsize) -> jint;

#[cfg(target_os = "android")]
unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

#[cfg(target_os = "android")]
static CONTEXT: Mutex<bool> = Mutex::new(false);

#[cfg(target_os = "android")]
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(target_os = "android")]
fn find_vm() -> Result<*mut jni::sys::JavaVM, PermissionsError> {
    // SAFETY: both names are valid C strings, and the symbol is called with the JNI signature.
    unsafe {
        let library = dlopen(c"libnativehelper.so".as_ptr(), RTLD_NOW);
        if library.is_null() {
            return bridge_unavailable();
        }
        let symbol = dlsym(library, c"JNI_GetCreatedJavaVMs".as_ptr());
        if symbol.is_null() {
            return bridge_unavailable();
        }
        let get: GetCreatedVms = std::mem::transmute::<*mut c_void, GetCreatedVms>(symbol);
        let mut vm: *mut jni::sys::JavaVM = std::ptr::null_mut();
        let mut count: jsize = 0;
        if get(&raw mut vm, 1, &raw mut count) != 0 || count < 1 || vm.is_null() {
            return bridge_unavailable();
        }
        Ok(vm)
    }
}

#[cfg(target_os = "android")]
fn with_vm<R>(
    vm: *mut jni::sys::JavaVM,
    work: impl FnOnce(&mut Env<'_>) -> Result<R, PermissionsError>,
) -> Result<R, PermissionsError> {
    if vm.is_null() {
        return bridge_unavailable();
    }
    // SAFETY: the pointer came from the runtime's own VM list and is only used to attach.
    let vm = unsafe { JavaVM::from_raw(vm) };
    vm.attach_current_thread(work)
}

#[cfg(target_os = "android")]
fn ensure_context() -> Result<(), PermissionsError> {
    let mut ready = lock(&CONTEXT);
    if *ready {
        return Ok(());
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let probe = catch_unwind(AssertUnwindSafe(ndk_context::android_context));
    std::panic::set_hook(previous);
    if probe.is_ok() {
        *ready = true;
        return Ok(());
    }
    let vm = find_vm()?;
    let context = with_vm(vm, |env| {
        let application = env
            .call_static_method(
                jni_str!("android/app/ActivityThread"),
                jni_str!("currentApplication"),
                jni_sig!("()Landroid/app/Application;"),
                &[],
            )?
            .l()?;
        if application.is_null() {
            return bridge_unavailable();
        }
        let global = env.new_global_ref(application)?;
        Ok::<_, PermissionsError>(global.into_raw().cast::<c_void>())
    })?;
    // SAFETY: the VM and the application are the process's own, and the probe showed neither is set.
    unsafe { ndk_context::initialize_android_context(vm.cast(), context) };
    *ready = true;
    Ok(())
}

#[cfg(target_os = "android")]
fn attached<R>(
    work: impl FnOnce(&mut Env<'_>) -> Result<R, PermissionsError>,
) -> Result<R, PermissionsError> {
    ensure_context()?;
    let vm = ndk_context::android_context().vm();
    with_vm(vm.cast(), work)
}

#[cfg(target_os = "android")]
fn dispatched<R: Send + 'static>(
    work: impl FnOnce(&mut Env<'_>) -> Result<R, PermissionsError> + Send + 'static,
) -> BackendFuture<'static, Result<R, PermissionsError>> {
    let (answered, listening) = tokio::sync::oneshot::channel();
    let spawned = thread::Builder::new()
        .name("nsh-permissions-android".to_owned())
        .spawn(move || {
            let answer = attached(work);
            let _ = answered.send(answer);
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
fn current_activity<'local>(env: &mut Env<'local>) -> Option<JObject<'local>> {
    let walked = (|| {
        let thread = env
            .call_static_method(
                jni_str!("android/app/ActivityThread"),
                jni_str!("currentActivityThread"),
                jni_sig!("()Landroid/app/ActivityThread;"),
                &[],
            )
            .ok()?
            .l()
            .ok()?;
        let records = env
            .get_field(
                &thread,
                jni_str!("mActivities"),
                jni_sig!("Landroid/util/ArrayMap;"),
            )
            .ok()?
            .l()
            .ok()?;
        let values = env
            .call_method(
                &records,
                jni_str!("values"),
                jni_sig!("()Ljava/util/Collection;"),
                &[],
            )
            .ok()?
            .l()
            .ok()?;
        let iterator = env
            .call_method(
                &values,
                jni_str!("iterator"),
                jni_sig!("()Ljava/util/Iterator;"),
                &[],
            )
            .ok()?
            .l()
            .ok()?;
        let mut paused = None;
        while env
            .call_method(&iterator, jni_str!("hasNext"), jni_sig!("()Z"), &[])
            .ok()?
            .z()
            .ok()?
        {
            let record = env
                .call_method(
                    &iterator,
                    jni_str!("next"),
                    jni_sig!("()Ljava/lang/Object;"),
                    &[],
                )
                .ok()?
                .l()
                .ok()?;
            let activity = env
                .get_field(
                    &record,
                    jni_str!("activity"),
                    jni_sig!("Landroid/app/Activity;"),
                )
                .and_then(|value| value.l())
                .ok()?;
            if activity.is_null() {
                continue;
            }
            let paused_now = env
                .get_field(&record, jni_str!("paused"), jni_sig!("Z"))
                .and_then(|value| value.z())
                .ok()?;
            if !paused_now {
                return Some(activity);
            }
            paused.get_or_insert(activity);
        }
        paused
    })();
    if walked.is_none() && env.exception_check() {
        env.exception_clear();
    }
    walked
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
fn all_granted(
    env: &mut Env<'_>,
    context: &JObject<'_>,
    required: &[&str],
) -> Result<bool, PermissionsError> {
    let flags = granted_flags(env, context, required)?;
    Ok(missing_permissions(required, &flags).is_empty())
}

#[cfg(target_os = "android")]
fn read_declared(env: &mut Env<'_>) -> Result<bool, PermissionsError> {
    let api = sdk_int(env)?;
    let target = target_sdk_int(env)?;
    let required = bluetooth_permissions(api, target);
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
        return Ok(false);
    }
    let requested = env.cast_local::<JObjectArray<JString>>(requested)?;
    let mut names = Vec::with_capacity(requested.len(env)?);
    for index in 0..requested.len(env)? {
        names.push(requested.get_element(env, index)?.try_to_string(env)?);
    }
    Ok(all_declared(required, &names))
}

#[cfg(target_os = "android")]
fn read_granted(env: &mut Env<'_>) -> Result<bool, PermissionsError> {
    let api = sdk_int(env)?;
    let target = target_sdk_int(env)?;
    let required = bluetooth_permissions(api, target);
    if required == &BLUETOOTH_LEGACY[..] {
        return Ok(true);
    }
    let context = app_context(env)?;
    all_granted(env, &context, required)
}

#[cfg(target_os = "android")]
fn read_rationale(env: &mut Env<'_>) -> Result<bool, PermissionsError> {
    let api = sdk_int(env)?;
    let target = target_sdk_int(env)?;
    let required = bluetooth_permissions(api, target);
    if required == &BLUETOOTH_LEGACY[..] {
        return Ok(false);
    }
    let context = app_context(env)?;
    let Some(activity) = current_activity(env) else {
        return Ok(false);
    };
    for name in required {
        let permission: JObject<'_> = JString::from_str(env, *name)?.into();
        if permission_granted(env, &context, &permission)? {
            continue;
        }
        let rationale = env
            .call_method(
                &activity,
                jni_str!("shouldShowRequestPermissionRationale"),
                jni_sig!("(Ljava/lang/String;)Z"),
                &[JValue::Object(&permission)],
            )?
            .z()?;
        if rationale {
            return Ok(true);
        }
    }
    Ok(false)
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
fn request_array<'local>(
    env: &mut Env<'local>,
    required: &[&str],
) -> Result<JObjectArray<'local, JString<'local>>, PermissionsError> {
    let first = JString::from_str(env, required[0])?;
    let array = JObjectArray::<JString>::new(env, required.len(), &first)?;
    for (index, name) in required.iter().enumerate().skip(1) {
        let element = JString::from_str(env, *name)?;
        array.set_element(env, index, &element)?;
    }
    Ok(array)
}

#[cfg(target_os = "android")]
fn run_dialog(env: &mut Env<'_>) -> Result<Status, PermissionsError> {
    let api = sdk_int(env)?;
    let target = target_sdk_int(env)?;
    let required = bluetooth_permissions(api, target);
    if required == &BLUETOOTH_LEGACY[..] {
        return Ok(Status::Granted);
    }
    let context = app_context(env)?;
    if all_granted(env, &context, required)? {
        return Ok(Status::Granted);
    }
    let Some(activity) = current_activity(env) else {
        return bridge_unavailable();
    };
    let focused = env
        .call_method(&activity, jni_str!("hasWindowFocus"), jni_sig!("()Z"), &[])?
        .z()?;
    if !focused {
        return bridge_unavailable();
    }
    let requested = request_array(env, required)?;
    env.call_method(
        &activity,
        jni_str!("requestPermissions"),
        jni_sig!("([Ljava/lang/String;I)V"),
        &[
            JValue::Object(requested.as_ref()),
            JValue::Int(REQUEST_CODE),
        ],
    )?;
    let started = Instant::now();
    let mut dialog_seen = false;
    loop {
        let granted = all_granted(env, &context, required)?;
        let focused = env
            .call_method(&activity, jni_str!("hasWindowFocus"), jni_sig!("()Z"), &[])?
            .z()?;
        if !focused {
            dialog_seen = true;
        }
        let elapsed = started.elapsed().as_millis() as u64;
        match poll_dialog(granted, dialog_seen, focused, elapsed, DIALOG_GRACE_MS) {
            DialogPoll::Granted => return Ok(Status::Granted),
            DialogPoll::Denied => return Ok(Status::Denied),
            DialogPoll::Waiting => {}
        }
        if started.elapsed() >= DIALOG_WINDOW {
            return Err(PermissionsError::new(ErrorKind::Timeout));
        }
        thread::sleep(DIALOG_POLL);
    }
}

#[cfg(target_os = "android")]
impl AndroidRaw for NshAndroidRaw {
    fn declared(&self, kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>> {
        if kind != Permission::Bluetooth {
            return unavailable();
        }
        dispatched(read_declared)
    }

    fn rationale(&self, kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>> {
        if kind != Permission::Bluetooth {
            return unavailable();
        }
        dispatched(read_rationale)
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

    fn granted(&self, kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>> {
        if kind != Permission::Bluetooth {
            return unavailable();
        }
        dispatched(read_granted)
    }

    fn start_dialog(
        &self,
        kind: Permission,
    ) -> BackendFuture<'_, Result<Status, PermissionsError>> {
        if kind != Permission::Bluetooth {
            return unavailable();
        }
        dispatched(run_dialog)
    }

    fn open_settings(&self, _kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
        unavailable()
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

    async fn dialog_status(&self, kind: Permission) -> Result<Status, PermissionsError> {
        match self.raw.start_dialog(kind).await? {
            Status::Granted => Ok(Status::Granted),
            Status::Denied => {
                if infers_denial(kind) && !self.raw.rationale(kind).await? {
                    Ok(Status::PermanentlyDenied)
                } else {
                    Ok(Status::Denied)
                }
            }
            _ => Err(PermissionsError::new(ErrorKind::Backend)),
        }
    }

    async fn legacy_notifications(&self) -> Result<bool, PermissionsError> {
        Ok(self.raw.api_level().await? < SDK_WITH_RUNTIME_NOTIFICATIONS
            || self.raw.target_sdk().await? <= LAST_LEGACY_TARGET)
    }

    async fn status(&self, kind: Permission) -> Result<Status, PermissionsError> {
        Self::gate(kind)?;
        if !self.raw.declared(kind).await? {
            return Ok(Status::PermanentlyDenied);
        }
        if self.raw.restricted().await? {
            return Ok(Status::Restricted);
        }
        if kind == Permission::Notifications && self.legacy_notifications().await? {
            return Ok(Status::Granted);
        }
        self.dialog_status(kind).await
    }

    async fn bluetooth_check(&self, kind: Permission) -> Result<Status, PermissionsError> {
        Self::gate(kind)?;
        if !self.raw.declared(kind).await? {
            return Ok(Status::PermanentlyDenied);
        }
        if self.raw.restricted().await? {
            return Ok(Status::Restricted);
        }
        if self.raw.granted(kind).await? {
            return Ok(Status::Granted);
        }
        self.raw.rationale(kind).await?;
        Ok(Status::Denied)
    }
}

fn infers_denial(kind: Permission) -> bool {
    matches!(
        kind,
        Permission::Notifications
            | Permission::LocationAlways
            | Permission::LocationWhenInUse
            | Permission::Bluetooth
    )
}

impl<R: AndroidRaw> PermissionBackend for AndroidBridge<R> {
    fn check(&self, kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>> {
        if kind != Permission::Bluetooth {
            return Box::pin(self.status(kind));
        }
        Box::pin(self.bluetooth_check(kind))
    }

    fn request(&self, kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>> {
        Box::pin(self.status(kind))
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
        rationale: bool,
        restricted: bool,
        granted: bool,
        api: u32,
        target: u32,
        answer: Status,
        dialogs: Arc<Mutex<Vec<Permission>>>,
    }

    impl Script {
        fn modern_device() -> Self {
            Self {
                declared: true,
                rationale: false,
                restricted: false,
                granted: true,
                api: SDK_WITH_RUNTIME_NOTIFICATIONS + 1,
                target: SDK_WITH_RUNTIME_NOTIFICATIONS + 1,
                answer: Status::Granted,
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

        fn rationale(
            &self,
            _kind: Permission,
        ) -> BackendFuture<'_, Result<bool, PermissionsError>> {
            done(self.rationale)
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

        fn granted(&self, _kind: Permission) -> BackendFuture<'_, Result<bool, PermissionsError>> {
            done(self.granted)
        }

        fn start_dialog(
            &self,
            kind: Permission,
        ) -> BackendFuture<'_, Result<Status, PermissionsError>> {
            self.dialogs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(kind);
            done(self.answer)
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

    #[test]
    fn android_bluetooth_dialog_open_is_not_permanent() {
        for elapsed in [0, 200, 2_000, 10_000, 24_000] {
            assert_eq!(
                poll_dialog(false, false, false, elapsed, DIALOG_GRACE_MS),
                DialogPoll::Waiting,
                "a focused-loss dialog is still open at {elapsed} ms"
            );
        }
    }

    #[test]
    fn android_bluetooth_dialog_dismissed_is_denied() {
        assert_eq!(
            poll_dialog(false, true, true, 2_000, DIALOG_GRACE_MS),
            DialogPoll::Denied
        );
        assert_eq!(
            poll_dialog(false, true, false, 2_000, DIALOG_GRACE_MS),
            DialogPoll::Waiting,
            "the dialog is still open"
        );
    }

    #[test]
    fn android_bluetooth_dialog_never_shown_waits_for_grace() {
        assert_eq!(
            poll_dialog(false, false, true, DIALOG_GRACE_MS - 1, DIALOG_GRACE_MS),
            DialogPoll::Waiting
        );
        assert_eq!(
            poll_dialog(false, false, true, DIALOG_GRACE_MS, DIALOG_GRACE_MS),
            DialogPoll::Denied
        );
    }

    #[test]
    fn android_bluetooth_request_granted() {
        assert_eq!(
            poll_dialog(true, false, true, 0, DIALOG_GRACE_MS),
            DialogPoll::Granted
        );
        assert_eq!(
            poll_dialog(true, false, false, 0, DIALOG_GRACE_MS),
            DialogPoll::Granted
        );
    }

    #[tokio::test]
    async fn android_bluetooth_check_does_not_start_dialog() {
        let (backend, dialogs) = bridged(|script| {
            script.granted = false;
            script.rationale = false;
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
            script.answer = Status::Denied;
            script.rationale = false;
        });
        assert_eq!(
            backend.request(Permission::Bluetooth).await,
            Ok(Status::PermanentlyDenied)
        );
        assert_eq!(started(&dialogs), 1);
    }

    #[tokio::test]
    async fn android_notification_denial_is_inferred_from_rationale() {
        let (backend, dialogs) = bridged(|script| {
            script.answer = Status::Denied;
            script.rationale = true;
        });
        assert_eq!(
            backend.request(Permission::Notifications).await,
            Ok(Status::Denied)
        );
        assert_eq!(
            backend.check(Permission::Notifications).await,
            Ok(Status::Denied)
        );
        assert_eq!(started(&dialogs), 2);

        let (backend, _dialogs) = bridged(|script| {
            script.answer = Status::Denied;
            script.rationale = false;
        });
        assert_eq!(
            backend.request(Permission::Notifications).await,
            Ok(Status::PermanentlyDenied)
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
        let (backend, dialogs) = bridged(|_| {});
        assert_eq!(backend.check(Permission::Camera).await, Ok(Status::Granted));
        assert_eq!(
            backend.request(Permission::Notifications).await,
            Ok(Status::Granted)
        );
        assert_eq!(started(&dialogs), 2);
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
    async fn android_location_denials_read_the_rationale() {
        let (backend, _dialogs) = bridged(|script| {
            script.answer = Status::Denied;
            script.rationale = true;
        });
        assert_eq!(
            backend.request(Permission::LocationAlways).await,
            Ok(Status::Denied)
        );
        assert_eq!(
            backend.request(Permission::LocationWhenInUse).await,
            Ok(Status::Denied)
        );
        assert_eq!(
            backend.request(Permission::Location).await,
            Ok(Status::Denied)
        );

        let (backend, _dialogs) = bridged(|script| {
            script.answer = Status::Denied;
            script.rationale = false;
        });
        assert_eq!(
            backend.request(Permission::LocationAlways).await,
            Ok(Status::PermanentlyDenied)
        );
        assert_eq!(
            backend.request(Permission::LocationWhenInUse).await,
            Ok(Status::PermanentlyDenied)
        );
        assert_eq!(
            backend.request(Permission::Location).await,
            Ok(Status::Denied)
        );
    }

    #[tokio::test]
    async fn android_camera_denial_stays_denied() {
        let (backend, _dialogs) = bridged(|script| {
            script.answer = Status::Denied;
            script.rationale = false;
        });
        assert_eq!(backend.check(Permission::Camera).await, Ok(Status::Denied));
        assert_eq!(
            backend.request(Permission::Calendar).await,
            Ok(Status::Denied)
        );
    }

    #[tokio::test]
    async fn android_dialog_answers_outside_the_seam_are_backend_errors() {
        let (backend, _dialogs) = bridged(|script| script.answer = Status::Restricted);
        assert_eq!(
            backend.check(Permission::Camera).await.unwrap_err().kind(),
            ErrorKind::Backend
        );
    }

    #[tokio::test]
    async fn android_open_settings_passes_through() {
        let (backend, _dialogs) = bridged(|_| {});
        assert_eq!(backend.open_settings(Permission::Camera).await, Ok(()));
    }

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
        assert_eq!(
            raw.declared(Permission::Camera).await.unwrap_err().kind(),
            ErrorKind::BridgeUnavailable
        );
        assert_eq!(
            raw.rationale(Permission::Camera).await.unwrap_err().kind(),
            ErrorKind::BridgeUnavailable
        );
        assert_eq!(
            raw.restricted().await.unwrap_err().kind(),
            ErrorKind::BridgeUnavailable
        );
        assert_eq!(
            raw.api_level().await.unwrap_err().kind(),
            ErrorKind::BridgeUnavailable
        );
        assert_eq!(
            raw.target_sdk().await.unwrap_err().kind(),
            ErrorKind::BridgeUnavailable
        );
        assert_eq!(
            raw.granted(Permission::Camera).await.unwrap_err().kind(),
            ErrorKind::BridgeUnavailable
        );
        assert_eq!(
            raw.start_dialog(Permission::Camera)
                .await
                .unwrap_err()
                .kind(),
            ErrorKind::BridgeUnavailable
        );
    }
}

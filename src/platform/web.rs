use std::{future::ready, sync::Arc};

#[cfg(target_arch = "wasm32")]
use std::sync::{Mutex, PoisonError};

#[cfg(target_arch = "wasm32")]
use js_sys::{Function, Object, Promise, Reflect};
#[cfg(target_arch = "wasm32")]
use tokio::sync::oneshot;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_futures::JsFuture;
#[cfg(target_arch = "wasm32")]
use web_sys::{
    MediaStream, MediaStreamConstraints, MediaStreamTrack, Notification, NotificationPermission,
    PermissionState, PermissionStatus, PositionError,
};

use crate::{
    backend::{BackendFuture, PermissionBackend},
    error::{ErrorKind, PermissionsError},
    permission::{Permission, Platform, supports},
    status::Status,
};

#[cfg_attr(not(any(target_arch = "wasm32", test)), expect(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RawState {
    Prompt,
    Granted,
    Denied,
}

trait WebRaw: Send + Sync {
    fn query(&self, kind: Permission) -> BackendFuture<'_, Result<RawState, PermissionsError>>;

    fn request(&self, kind: Permission) -> BackendFuture<'_, Result<RawState, PermissionsError>>;
}

struct WebBridge<R: WebRaw> {
    raw: R,
}

impl<R: WebRaw> WebBridge<R> {
    fn new(raw: R) -> Self {
        Self { raw }
    }
}

fn unsupported<T>() -> Result<T, PermissionsError> {
    Err(PermissionsError::new(ErrorKind::UnsupportedPlatform))
}

impl<R: WebRaw> PermissionBackend for WebBridge<R> {
    fn check(&self, kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>> {
        Box::pin(async move {
            if !supports(Platform::Web, kind) {
                return unsupported();
            }
            match self.raw.query(kind).await? {
                RawState::Granted => Ok(Status::Granted),
                RawState::Denied | RawState::Prompt => Ok(Status::Denied),
            }
        })
    }

    fn request(&self, kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>> {
        Box::pin(async move {
            if !supports(Platform::Web, kind) {
                return unsupported();
            }
            match self.raw.query(kind).await? {
                RawState::Granted => Ok(Status::Granted),
                RawState::Denied => Ok(Status::Denied),
                RawState::Prompt => match self.raw.request(kind).await? {
                    RawState::Granted => Ok(Status::Granted),
                    RawState::Denied | RawState::Prompt => Ok(Status::Denied),
                },
            }
        })
    }

    fn open_settings(&self, _kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
        Box::pin(ready(unsupported()))
    }
}

#[cfg(target_arch = "wasm32")]
fn web_name(kind: Permission) -> &'static str {
    match kind {
        Permission::Camera => "camera",
        Permission::Microphone => "microphone",
        Permission::Location => "geolocation",
        Permission::Notifications => "notifications",
        Permission::Motion => "accelerometer",
        _ => "",
    }
}

#[cfg(target_arch = "wasm32")]
fn notification_raw_state() -> Result<RawState, PermissionsError> {
    let window =
        web_sys::window().ok_or_else(|| PermissionsError::new(ErrorKind::UnsupportedPlatform))?;
    if Reflect::get(&window, &"Notification".into())
        .ok()
        .is_none_or(|v| v.is_undefined() || v.is_null())
    {
        return unsupported();
    }
    match Notification::permission() {
        NotificationPermission::Granted => Ok(RawState::Granted),
        NotificationPermission::Denied => Ok(RawState::Denied),
        NotificationPermission::Default => Ok(RawState::Prompt),
        _ => Ok(RawState::Prompt),
    }
}

#[cfg(target_arch = "wasm32")]
async fn query_browser(kind: Permission) -> Result<RawState, PermissionsError> {
    let window =
        web_sys::window().ok_or_else(|| PermissionsError::new(ErrorKind::UnsupportedPlatform))?;
    let navigator = window.navigator();
    if let Ok(permissions) = navigator.permissions() {
        let desc = Object::new();
        let _ = Reflect::set(&desc, &"name".into(), &web_name(kind).into());
        if let Ok(promise) = permissions.query(&desc)
            && let Ok(val) = JsFuture::from(promise).await
            && let Ok(status) = val.dyn_into::<PermissionStatus>()
        {
            return Ok(match status.state() {
                PermissionState::Granted => RawState::Granted,
                PermissionState::Denied => RawState::Denied,
                _ => RawState::Prompt,
            });
        }
    }
    match kind {
        Permission::Notifications => notification_raw_state(),
        Permission::Camera | Permission::Microphone => {
            if navigator.media_devices().is_ok() {
                Ok(RawState::Prompt)
            } else {
                unsupported()
            }
        }
        Permission::Location => {
            if navigator.geolocation().is_ok() {
                Ok(RawState::Prompt)
            } else {
                unsupported()
            }
        }
        Permission::Motion => {
            let dme = Reflect::get(&window, &"DeviceMotionEvent".into()).ok();
            match dme {
                Some(val) if !val.is_undefined() && !val.is_null() => {
                    let has_req = Reflect::get(&val, &"requestPermission".into())
                        .ok()
                        .is_some_and(|f| f.is_function());
                    Ok(if has_req {
                        RawState::Prompt
                    } else {
                        RawState::Granted
                    })
                }
                _ => unsupported(),
            }
        }
        _ => unsupported(),
    }
}

#[cfg(target_arch = "wasm32")]
async fn request_browser(kind: Permission) -> Result<RawState, PermissionsError> {
    let window =
        web_sys::window().ok_or_else(|| PermissionsError::new(ErrorKind::UnsupportedPlatform))?;
    let navigator = window.navigator();
    match kind {
        Permission::Notifications => {
            let promise = Notification::request_permission()
                .map_err(|_| PermissionsError::new(ErrorKind::Backend))?;
            let val = JsFuture::from(promise)
                .await
                .map_err(|_| PermissionsError::new(ErrorKind::Backend))?;
            Ok(match val.as_string().as_deref() {
                Some("granted") => RawState::Granted,
                Some("denied") => RawState::Denied,
                _ => RawState::Prompt,
            })
        }
        Permission::Camera | Permission::Microphone => {
            let devices = navigator
                .media_devices()
                .map_err(|_| PermissionsError::new(ErrorKind::UnsupportedPlatform))?;
            let constraints = MediaStreamConstraints::new();
            if kind == Permission::Camera {
                constraints.set_video_bool(true);
            } else {
                constraints.set_audio_bool(true);
            }
            let promise = devices
                .get_user_media_with_constraints(&constraints)
                .map_err(|_| PermissionsError::new(ErrorKind::Backend))?;
            match JsFuture::from(promise).await {
                Ok(val) => {
                    if let Ok(stream) = val.dyn_into::<MediaStream>() {
                        for track in stream.get_tracks().iter() {
                            if let Ok(track) = track.dyn_into::<MediaStreamTrack>() {
                                track.stop();
                            }
                        }
                    }
                    Ok(RawState::Granted)
                }
                Err(err) => {
                    let name = Reflect::get(&err, &"name".into())
                        .ok()
                        .and_then(|v| v.as_string());
                    if matches!(
                        name.as_deref(),
                        Some("NotAllowedError" | "PermissionDeniedError")
                    ) {
                        Ok(RawState::Denied)
                    } else {
                        Err(PermissionsError::new(ErrorKind::Backend))
                    }
                }
            }
        }
        Permission::Location => {
            let geo = navigator
                .geolocation()
                .map_err(|_| PermissionsError::new(ErrorKind::UnsupportedPlatform))?;
            let (sender, receiver) = oneshot::channel();
            let slot = Arc::new(Mutex::new(Some(sender)));
            let ok_slot = Arc::clone(&slot);
            let on_ok = Closure::<dyn FnMut(JsValue)>::new(move |_pos: JsValue| {
                if let Some(tx) = ok_slot
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take()
                {
                    let _ = tx.send(RawState::Granted);
                }
            });
            let err_slot = Arc::clone(&slot);
            let on_err = Closure::<dyn FnMut(JsValue)>::new(move |err: JsValue| {
                let code = Reflect::get(&err, &"code".into())
                    .ok()
                    .and_then(|v| v.as_f64());
                let state = if code == Some(f64::from(PositionError::PERMISSION_DENIED)) {
                    RawState::Denied
                } else {
                    RawState::Prompt
                };
                if let Some(tx) = err_slot
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take()
                {
                    let _ = tx.send(state);
                }
            });
            geo.get_current_position_with_error_callback(
                on_ok.as_ref().unchecked_ref::<Function>(),
                Some(on_err.as_ref().unchecked_ref::<Function>()),
            )
            .map_err(|_| PermissionsError::new(ErrorKind::Backend))?;
            let state = receiver.await.unwrap_or(RawState::Denied);
            drop(on_ok);
            drop(on_err);
            Ok(state)
        }
        Permission::Motion => {
            if let Ok(dme) = Reflect::get(&window, &"DeviceMotionEvent".into())
                && let Ok(func_val) = Reflect::get(&dme, &"requestPermission".into())
                && let Ok(func) = func_val.dyn_into::<Function>()
            {
                let promise_val = func
                    .call0(&dme)
                    .map_err(|_| PermissionsError::new(ErrorKind::Backend))?;
                let promise: Promise = promise_val
                    .dyn_into()
                    .map_err(|_| PermissionsError::new(ErrorKind::Backend))?;
                let answer = JsFuture::from(promise)
                    .await
                    .map_err(|_| PermissionsError::new(ErrorKind::Backend))?;
                return Ok(if answer.as_string().as_deref() == Some("granted") {
                    RawState::Granted
                } else {
                    RawState::Denied
                });
            }
            query_browser(kind).await
        }
        _ => unsupported(),
    }
}

#[cfg(target_arch = "wasm32")]
struct WasmRaw;

#[cfg(target_arch = "wasm32")]
impl WebRaw for WasmRaw {
    fn query(&self, kind: Permission) -> BackendFuture<'_, Result<RawState, PermissionsError>> {
        Box::pin(query_browser(kind))
    }

    fn request(&self, kind: Permission) -> BackendFuture<'_, Result<RawState, PermissionsError>> {
        Box::pin(request_browser(kind))
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct HostRaw;

#[cfg(not(target_arch = "wasm32"))]
impl WebRaw for HostRaw {
    fn query(&self, _kind: Permission) -> BackendFuture<'_, Result<RawState, PermissionsError>> {
        unavailable()
    }

    fn request(&self, _kind: Permission) -> BackendFuture<'_, Result<RawState, PermissionsError>> {
        unavailable()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn unavailable<T: 'static>() -> BackendFuture<'static, Result<T, PermissionsError>> {
    Box::pin(ready(Err(PermissionsError::new(
        ErrorKind::BridgeUnavailable,
    ))))
}

pub fn default_backend() -> Arc<dyn PermissionBackend> {
    #[cfg(target_arch = "wasm32")]
    {
        Arc::new(WebBridge::new(WasmRaw))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Arc::new(WebBridge::new(HostRaw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Permission::*;
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    const WEB_KINDS: [Permission; 5] = [Camera, Microphone, Location, Notifications, Motion];

    const OFF_WEB_KINDS: [Permission; 11] = [
        Photos,
        PhotosAddOnly,
        LocationAlways,
        LocationWhenInUse,
        Bluetooth,
        Speech,
        Calendar,
        Contacts,
        Reminders,
        MediaLibrary,
        AppTrackingTransparency,
    ];

    #[derive(Clone)]
    struct Scripted {
        state: Arc<Mutex<ScriptedState>>,
    }

    struct ScriptedState {
        query: RawState,
        request: RawState,
        queries: usize,
        requests: usize,
    }

    impl Scripted {
        fn new(query: RawState, request: RawState) -> Self {
            Self {
                state: Arc::new(Mutex::new(ScriptedState {
                    query,
                    request,
                    queries: 0,
                    requests: 0,
                })),
            }
        }

        fn lock(&self) -> MutexGuard<'_, ScriptedState> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn queries(&self) -> usize {
            self.lock().queries
        }

        fn requests(&self) -> usize {
            self.lock().requests
        }
    }

    impl WebRaw for Scripted {
        fn query(
            &self,
            _kind: Permission,
        ) -> BackendFuture<'_, Result<RawState, PermissionsError>> {
            let mut state = self.lock();
            state.queries += 1;
            let answer = state.query;
            Box::pin(ready(Ok(answer)))
        }

        fn request(
            &self,
            _kind: Permission,
        ) -> BackendFuture<'_, Result<RawState, PermissionsError>> {
            let mut state = self.lock();
            state.requests += 1;
            let answer = state.request;
            Box::pin(ready(Ok(answer)))
        }
    }

    #[tokio::test]
    async fn web_notification_dismissed_is_denied() {
        let raw = Scripted::new(RawState::Prompt, RawState::Denied);
        let bridge = WebBridge::new(raw.clone());
        assert_eq!(
            bridge.request(Permission::Notifications).await,
            Ok(Status::Denied)
        );
        assert_eq!(raw.requests(), 1);
    }

    #[tokio::test]
    async fn web_unsupported_kinds_are_coded() {
        let raw = Scripted::new(RawState::Granted, RawState::Granted);
        let bridge = WebBridge::new(raw.clone());
        for kind in OFF_WEB_KINDS {
            let error = bridge.check(kind).await.unwrap_err();
            assert_eq!(error.kind(), ErrorKind::UnsupportedPlatform, "{kind:?}");
            assert_eq!(error.code(), "ERR_PERMISSIONS_UNSUPPORTED_PLATFORM");
            let error = bridge.request(kind).await.unwrap_err();
            assert_eq!(error.kind(), ErrorKind::UnsupportedPlatform, "{kind:?}");
            let error = bridge.open_settings(kind).await.unwrap_err();
            assert_eq!(error.kind(), ErrorKind::UnsupportedPlatform, "{kind:?}");
        }
        assert_eq!(raw.queries(), 0);
        assert_eq!(raw.requests(), 0);
    }

    #[tokio::test]
    async fn check_maps_the_raw_states() {
        for kind in WEB_KINDS {
            for (raw_state, status) in [
                (RawState::Granted, Status::Granted),
                (RawState::Denied, Status::Denied),
                (RawState::Prompt, Status::Denied),
            ] {
                let bridge = WebBridge::new(Scripted::new(raw_state, RawState::Denied));
                assert_eq!(
                    bridge.check(kind).await,
                    Ok(status),
                    "{kind:?}/{raw_state:?}"
                );
            }
        }
    }

    #[tokio::test]
    async fn check_never_prompts() {
        let raw = Scripted::new(RawState::Prompt, RawState::Denied);
        let bridge = WebBridge::new(raw.clone());
        assert_eq!(bridge.check(Permission::Camera).await, Ok(Status::Denied));
        assert_eq!(raw.queries(), 1);
        assert_eq!(raw.requests(), 0);
    }

    #[tokio::test]
    async fn request_does_not_prompt_a_decided_kind() {
        for (raw_state, status) in [
            (RawState::Granted, Status::Granted),
            (RawState::Denied, Status::Denied),
        ] {
            let raw = Scripted::new(raw_state, RawState::Granted);
            let bridge = WebBridge::new(raw.clone());
            assert_eq!(
                bridge.request(Permission::Location).await,
                Ok(status),
                "{raw_state:?}"
            );
            assert_eq!(raw.requests(), 0, "{raw_state:?}");
        }
    }

    #[tokio::test]
    async fn request_maps_the_users_decision() {
        for (answer, status) in [
            (RawState::Granted, Status::Granted),
            (RawState::Denied, Status::Denied),
        ] {
            let raw = Scripted::new(RawState::Prompt, answer);
            let bridge = WebBridge::new(raw.clone());
            assert_eq!(
                bridge.request(Permission::Microphone).await,
                Ok(status),
                "{answer:?}"
            );
            assert_eq!(raw.requests(), 1, "{answer:?}");
        }
    }

    #[tokio::test]
    async fn web_undecided_request_answer_is_denied() {
        let raw = Scripted::new(RawState::Prompt, RawState::Prompt);
        let bridge = WebBridge::new(raw.clone());
        assert_eq!(bridge.request(Permission::Camera).await, Ok(Status::Denied));
        assert_eq!(raw.requests(), 1);
    }

    #[tokio::test]
    async fn open_settings_has_no_page_on_the_web() {
        let bridge = WebBridge::new(Scripted::new(RawState::Granted, RawState::Granted));
        for kind in WEB_KINDS {
            assert_eq!(
                bridge.open_settings(kind).await.unwrap_err().kind(),
                ErrorKind::UnsupportedPlatform,
                "{kind:?}"
            );
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn the_host_bridge_reports_itself_missing() {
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
    }
}

use std::{future::ready, sync::Arc};

#[cfg(target_vendor = "apple")]
use std::time::Duration;

#[cfg(target_vendor = "apple")]
use objc2::AnyThread;
#[cfg(target_vendor = "apple")]
use objc2::rc::Retained;
#[cfg(target_vendor = "apple")]
use objc2_core_bluetooth::{CBCentralManager, CBManager};

use crate::{
    backend::{BackendFuture, PermissionBackend},
    error::{ErrorKind, PermissionsError},
    permission::Permission,
    status::Status,
};

#[cfg_attr(not(test), expect(dead_code))]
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

trait AppleRaw: Send + Sync {
    fn raw_status(
        &self,
        kind: Permission,
    ) -> BackendFuture<'_, Result<RawStatus, PermissionsError>>;

    fn prompt(&self, kind: Permission) -> BackendFuture<'_, Result<RawStatus, PermissionsError>>;

    fn open_settings(&self, kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>>;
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

#[cfg(target_vendor = "apple")]
const PROMPT_POLL: Duration = Duration::from_millis(100);
#[cfg(target_vendor = "apple")]
const PROMPT_TIMEOUT: Duration = Duration::from_secs(25);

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
fn authorization() -> RawStatus {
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
struct AppleRouter;

#[cfg(target_vendor = "apple")]
impl AppleRaw for AppleRouter {
    fn raw_status(
        &self,
        kind: Permission,
    ) -> BackendFuture<'_, Result<RawStatus, PermissionsError>> {
        if kind != Permission::Bluetooth {
            return unavailable();
        }
        Box::pin(async move { Ok(authorization()) })
    }

    fn prompt(&self, kind: Permission) -> BackendFuture<'_, Result<RawStatus, PermissionsError>> {
        if kind != Permission::Bluetooth {
            return unavailable();
        }
        Box::pin(async move {
            let current = authorization();
            if current != RawStatus::NotDetermined {
                return Ok(current);
            }
            let _manager = central_manager();
            let started = std::time::Instant::now();
            loop {
                tokio::time::sleep(PROMPT_POLL).await;
                let current = authorization();
                if current != RawStatus::NotDetermined {
                    return Ok(current);
                }
                if started.elapsed() >= PROMPT_TIMEOUT {
                    return Err(PermissionsError::new(ErrorKind::Timeout));
                }
            }
        })
    }

    fn open_settings(&self, _kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
        unavailable()
    }
}

fn unavailable<T: 'static>() -> BackendFuture<'static, Result<T, PermissionsError>> {
    Box::pin(ready(Err(PermissionsError::new(
        ErrorKind::BridgeUnavailable,
    ))))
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

    #[cfg(target_vendor = "apple")]
    #[tokio::test]
    async fn apple_bluetooth_check_does_not_prompt() {
        let backend = default_backend();
        let answer = backend.check(Permission::Bluetooth).await;
        assert!(
            answer.is_ok(),
            "check must answer without an error: {answer:?}"
        );
        assert_eq!(
            backend
                .open_settings(Permission::Bluetooth)
                .await
                .unwrap_err()
                .kind(),
            ErrorKind::BridgeUnavailable
        );
    }

    #[tokio::test]
    async fn ios_missing_bridge_is_never_silent_denial() {
        let backend = default_backend();
        for kind in EVERY_KIND
            .into_iter()
            .filter(|kind| *kind != Permission::Bluetooth)
        {
            let check = backend.check(kind).await.unwrap_err();
            assert_eq!(check.kind(), ErrorKind::BridgeUnavailable, "{kind:?}");
            assert_eq!(check.code(), "ERR_PERMISSIONS_BRIDGE_UNAVAILABLE");

            let request = backend.request(kind).await.unwrap_err();
            assert_eq!(request.kind(), ErrorKind::BridgeUnavailable, "{kind:?}");

            let settings = backend.open_settings(kind).await.unwrap_err();
            assert_eq!(settings.kind(), ErrorKind::BridgeUnavailable, "{kind:?}");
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

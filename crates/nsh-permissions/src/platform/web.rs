use std::{future::ready, sync::Arc};

use crate::{
    backend::{BackendFuture, PermissionBackend},
    error::{ErrorKind, PermissionsError},
    permission::{Permission, Platform, supports},
    status::Status,
};

#[cfg_attr(not(test), expect(dead_code))]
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

struct HostRaw;

impl WebRaw for HostRaw {
    fn query(&self, _kind: Permission) -> BackendFuture<'_, Result<RawState, PermissionsError>> {
        unavailable()
    }

    fn request(&self, _kind: Permission) -> BackendFuture<'_, Result<RawState, PermissionsError>> {
        unavailable()
    }
}

fn unavailable<T: 'static>() -> BackendFuture<'static, Result<T, PermissionsError>> {
    Box::pin(ready(Err(PermissionsError::new(
        ErrorKind::BridgeUnavailable,
    ))))
}

pub fn default_backend() -> Arc<dyn PermissionBackend> {
    Arc::new(WebBridge::new(HostRaw))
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

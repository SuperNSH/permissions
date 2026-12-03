use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::Duration,
};

use nsh_core::element::timer;
use tokio::sync::oneshot;

use crate::{
    backend::{BackendFuture, PermissionBackend},
    error::{ErrorKind, PermissionsError},
    permission::Permission,
    status::Status,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    pub request: Duration,
    pub query: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            request: Duration::from_secs(30),
            query: Duration::from_secs(10),
        }
    }
}

struct Pending {
    cancel: Option<oneshot::Sender<()>>,
}

struct Shared {
    backend: Arc<dyn PermissionBackend>,
    timeouts: Mutex<Timeouts>,
    requests: Mutex<HashMap<Permission, Pending>>,
}

impl Shared {
    fn requests(&self) -> MutexGuard<'_, HashMap<Permission, Pending>> {
        self.requests.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Clone)]
pub struct Permissions {
    shared: Arc<Shared>,
}

impl Permissions {
    pub fn new() -> Self {
        static PLATFORM: OnceLock<Permissions> = OnceLock::new();
        PLATFORM
            .get_or_init(|| Self::with_backend(crate::platform::default_backend()))
            .clone()
    }

    pub fn with_backend(backend: Arc<dyn PermissionBackend>) -> Self {
        Self {
            shared: Arc::new(Shared {
                backend,
                timeouts: Mutex::new(Timeouts::default()),
                requests: Mutex::new(HashMap::new()),
            }),
        }
    }

    #[must_use]
    pub fn with_timeouts(self, timeouts: Timeouts) -> Self {
        *self
            .shared
            .timeouts
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = timeouts;
        self
    }

    fn timeouts(&self) -> Timeouts {
        *self
            .shared
            .timeouts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub async fn check(&self, kind: Permission) -> Result<Status, PermissionsError> {
        let deadline = self.timeouts().query;
        self.answer_within(deadline, |backend| backend.check(kind))
            .await
    }

    pub async fn request(&self, kind: Permission) -> Result<Status, PermissionsError> {
        let (cancel_sender, cancel_receiver) = oneshot::channel::<()>();
        {
            let mut requests = self.shared.requests();
            if requests.contains_key(&kind) {
                return Err(PermissionsError::new(ErrorKind::InProgress));
            }
            requests.insert(
                kind,
                Pending {
                    cancel: Some(cancel_sender),
                },
            );
        }
        let gate = GateFree {
            shared: &self.shared,
            kind,
        };
        let answer = tokio::select! {
            answer = self.shared.backend.request(kind) => answer,
            _ = cancel_receiver => Err(PermissionsError::new(ErrorKind::Cancelled)),
            _ = timer(self.timeouts().request) => Err(PermissionsError::new(ErrorKind::Timeout)),
        };
        drop(gate);
        answer
    }

    pub async fn open_settings(&self, kind: Permission) -> Result<(), PermissionsError> {
        let deadline = self.timeouts().query;
        self.answer_within(deadline, |backend| backend.open_settings(kind))
            .await
    }

    pub fn cancel(&self, kind: Permission) -> bool {
        let mut requests = self.shared.requests();
        match requests.get_mut(&kind) {
            Some(pending) => {
                if let Some(sender) = pending.cancel.take() {
                    let _ = sender.send(());
                }
                true
            }
            None => false,
        }
    }

    async fn answer_within<T>(
        &self,
        deadline: Duration,
        call: impl FnOnce(&dyn PermissionBackend) -> BackendFuture<'_, Result<T, PermissionsError>>,
    ) -> Result<T, PermissionsError> {
        let future = call(&*self.shared.backend);
        tokio::select! {
            answer = future => answer,
            _ = timer(deadline) => Err(PermissionsError::new(ErrorKind::Timeout)),
        }
    }
}

impl Default for Permissions {
    fn default() -> Self {
        Self::new()
    }
}

struct GateFree<'a> {
    shared: &'a Shared,
    kind: Permission,
}

impl Drop for GateFree<'_> {
    fn drop(&mut self) {
        self.shared.requests().remove(&self.kind);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_the_frozen_deadlines() {
        let timeouts = Timeouts::default();
        assert_eq!(timeouts.request, Duration::from_secs(30));
        assert_eq!(timeouts.query, Duration::from_secs(10));
    }
}

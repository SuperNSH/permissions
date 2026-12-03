use std::{future::ready, sync::Arc};

use crate::{
    backend::{BackendFuture, PermissionBackend},
    error::{ErrorKind, PermissionsError},
    permission::Permission,
    status::Status,
};

struct LinuxBridge;

impl PermissionBackend for LinuxBridge {
    fn check(&self, _kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>> {
        unsupported()
    }

    fn request(&self, _kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>> {
        unsupported()
    }

    fn open_settings(&self, _kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
        unsupported()
    }
}

fn unsupported<T: 'static>() -> BackendFuture<'static, Result<T, PermissionsError>> {
    Box::pin(ready(Err(PermissionsError::new(
        ErrorKind::UnsupportedPlatform,
    ))))
}

pub fn default_backend() -> Arc<dyn PermissionBackend> {
    Arc::new(LinuxBridge)
}

#[cfg(test)]
mod tests {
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

    #[tokio::test]
    async fn linux_every_kind_is_coded_unsupported() {
        let backend = default_backend();
        for kind in EVERY_KIND {
            assert_eq!(
                backend.check(kind).await.unwrap_err().code(),
                "ERR_PERMISSIONS_UNSUPPORTED_PLATFORM",
                "check {kind:?}"
            );
            assert_eq!(
                backend.request(kind).await.unwrap_err().code(),
                "ERR_PERMISSIONS_UNSUPPORTED_PLATFORM",
                "request {kind:?}"
            );
            assert_eq!(
                backend.open_settings(kind).await.unwrap_err().code(),
                "ERR_PERMISSIONS_UNSUPPORTED_PLATFORM",
                "open_settings {kind:?}"
            );
        }
    }
}

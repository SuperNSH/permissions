use std::{future::Future, pin::Pin};

use crate::{error::PermissionsError, permission::Permission, status::Status};

pub type BackendFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

pub trait PermissionBackend: Send + Sync {
    fn check(&self, kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>>;

    fn request(&self, kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>>;

    fn open_settings(&self, kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>>;
}

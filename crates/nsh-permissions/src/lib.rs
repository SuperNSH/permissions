mod backend;
mod error;
mod fake;
mod native;
mod permission;
mod permissions;
mod platform;
mod status;

use nsh_core::prelude::*;

pub use backend::{BackendFuture, PermissionBackend};
pub use error::{ErrorKind, PermissionsError};
pub use fake::FakeBackend;
pub use native::NativePermissions;
pub use permission::{Permission, Platform, kind_from_wire, kind_wire_name, supports};
pub use permissions::{Permissions, Timeouts};
pub use status::{Status, status_from_wire, status_wire_name};

#[native_module("nsh-permissions/native")]
fn native(registry: &mut Registry) {
    registry.class::<NativePermissions>();
}

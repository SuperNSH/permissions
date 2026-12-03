mod android;
mod apple;
mod linux;
mod notifications;
mod unsupported;
mod web;
mod windows;

use std::sync::Arc;

use crate::backend::PermissionBackend;

pub(crate) fn default_backend() -> Arc<dyn PermissionBackend> {
    if cfg!(target_vendor = "apple") {
        notifications::via_nsh(apple::default_backend())
    } else if cfg!(target_os = "android") {
        notifications::via_nsh(android::default_backend())
    } else if cfg!(target_os = "windows") {
        windows::default_backend()
    } else if cfg!(target_os = "linux") {
        linux::default_backend()
    } else if cfg!(target_arch = "wasm32") {
        notifications::via_nsh(web::default_backend())
    } else {
        unsupported::default_backend()
    }
}

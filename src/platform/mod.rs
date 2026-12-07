mod android;
mod apple;
mod linux;
mod unsupported;
mod web;
mod windows;

use std::sync::Arc;

use crate::backend::PermissionBackend;

pub(crate) fn default_backend() -> Arc<dyn PermissionBackend> {
    if cfg!(target_vendor = "apple") {
        apple::default_backend()
    } else if cfg!(target_os = "android") {
        android::default_backend()
    } else if cfg!(target_os = "windows") {
        windows::default_backend()
    } else if cfg!(target_os = "linux") {
        linux::default_backend()
    } else if cfg!(target_arch = "wasm32") {
        web::default_backend()
    } else {
        unsupported::default_backend()
    }
}

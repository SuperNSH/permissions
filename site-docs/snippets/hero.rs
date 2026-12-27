use nsh_permissions::{Permission, Permissions, PermissionsError, Status};

pub async fn ask_for_camera() -> Result<Status, PermissionsError> {
    Permissions::new().request(Permission::Camera).await
}

---
title: Check, request and settings
summary: Handle every status, send the user to settings, and test the flow.
---

## The flow

Check first. Request only when the answer is `denied`. When it is `permanentlyDenied`, a new request shows no dialog, so offer the settings page.

```tsx
import { Permissions } from "nsh-permissions";

const permissions = new Permissions();

export async function ensureMicrophone() {
  let status = await permissions.check("microphone");
  if (status === "denied") status = await permissions.request("microphone");
  if (status === "permanentlyDenied") await permissions.openSettings("microphone");
  return status === "granted";
}
```

```rust
use nsh_permissions::{Permission, Permissions, PermissionsError, Status};

pub async fn ensure_microphone() -> Result<bool, PermissionsError> {
    let permissions = Permissions::new();
    let mut status = permissions.check(Permission::Microphone).await?;
    if status == Status::Denied {
        status = permissions.request(Permission::Microphone).await?;
    }
    if status == Status::PermanentlyDenied {
        permissions.open_settings(Permission::Microphone).await?;
    }
    Ok(status == Status::Granted)
}
```

## What each status means

| Status | When you see it |
| --- | --- |
| `granted` | The app has the permission |
| `denied` | Not granted. On Apple this is the not-yet-asked state. In a Linux sandbox, a camera or location not yet asked |
| `permanentlyDenied` | The system will not ask again. On Apple this is any refusal. On Android it also covers a kind missing from the manifest. In a Linux sandbox, a refused dialog or access the sandbox does not declare |
| `limited` | Partial access to photos and the media library: a selection on Apple and Android 14, the file chooser in a Linux sandbox |
| `restricted` | A policy blocks the permission |

Windows and the web answer `denied` for a refusal, not `permanentlyDenied`.

## One request per kind

A second `request` for the same kind fails with `ERR_PERMISSIONS_IN_PROGRESS`. `cancel(kind)` ends a pending request with `ERR_PERMISSIONS_CANCELLED` and returns `true` if there was one.

## Deadlines

A request has 30 seconds and `check` and `openSettings` have 10. Past that the call fails with `ERR_PERMISSIONS_TIMEOUT`. In TSX pass milliseconds: `new Permissions({ timeouts: { request: 60_000 } })`. In Rust call `with_timeouts(Timeouts { request, query })`. Handles from `Permissions::new()` share state, so this changes the deadlines for all of them.

## Other errors

- `ERR_PERMISSIONS_SERVICE_DISABLED`: location services are off on Apple, the Windows privacy setting for the kind is off, or on Linux the service or portal is missing or switched off.
- `ERR_PERMISSIONS_BACKEND`: the platform service failed. On Apple this is also what a missing usage description gives.
- `ERR_PERMISSIONS_BRIDGE_UNAVAILABLE`: the host bridge is missing.
- `ERR_PERMISSIONS_INVALID_ARGUMENT`: an unknown kind.

## Test the flow

Use `memoryBackend` in TSX and `FakeBackend` in Rust. Both answer `granted` unless you script something else.

```tsx
import { Permissions } from "nsh-permissions";
import { memoryBackend } from "nsh-permissions/memory";

export function refusedCamera() {
  const backend = memoryBackend({ check: { camera: "permanentlyDenied" } });
  return Permissions.withBackend(backend);
}
```

```rust
use std::sync::Arc;

use nsh_permissions::{FakeBackend, Permission, Permissions, Status};

pub fn refused_camera() -> Permissions {
    let backend = FakeBackend::new();
    backend.set_check(Permission::Camera, Ok(Status::PermanentlyDenied));
    Permissions::with_backend(Arc::new(backend))
}
```

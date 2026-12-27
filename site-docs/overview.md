---
title: Overview & Installation
summary: Check, request and open settings for camera, microphone, location, notifications and more.
---

## What it is

`nsh-permissions` gives Native Shell apps three calls for each permission kind: `check`, `request` and `openSettings` (`open_settings` in Rust). An answer is one of `granted`, `denied`, `permanentlyDenied`, `limited` or `restricted`. A kind the platform does not have fails with `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM`.

## Installation

```bash
# TSX
nsh add nsh-permissions

# Rust
cargo add nsh-permissions
```

TSX imports come from `nsh-permissions`, `nsh-permissions/rust` and `nsh-permissions/memory`.

Apple and Android apps must also declare the permissions they use. See [Platform setup](/permissions/latest/docs/guides/platform-setup/).

## Quick start

```tsx
import { signal, Text, View } from "nsh";
import { Permissions, PermissionsError } from "nsh-permissions";

const permissions = new Permissions();
const camera = signal("not asked");

export function CameraScreen() {
  const ask = () => {
    permissions.request("camera").then(
      (status) => camera.set(status),
      (error: unknown) => camera.set(error instanceof PermissionsError ? error.code : "unknown error"),
    );
  };

  return (
    <View class="flex-1 gap-3 p-4">
      <Text>{camera()}</Text>
      <Text role="button" onPress={ask}>Allow camera</Text>
    </View>
  );
}
```

```rust
use nsh_permissions::{Permission, Permissions, PermissionsError, Status};

pub async fn ask_for_camera() -> Result<Status, PermissionsError> {
    Permissions::new().request(Permission::Camera).await
}
```

## Platform support

| Platform | Supported kinds |
| --- | --- |
| iOS | All 16 |
| macOS | All except `motion` and `mediaLibrary` |
| Android | All except `photosAddOnly`, `reminders` and `appTrackingTransparency` |
| Windows | `camera`, `microphone`, `location` |
| Web | `camera`, `microphone`, `location`, `notifications`, `motion` |
| Linux | None. Every call fails with `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM` |

## Limits

- CI compiles each platform and tests the mapping against scripted answers. It does not show a system prompt or run on a device.
- `openSettings` is not available on the web or on Linux.
- On the web, `motion` can be checked, but a request from the undecided state returns `denied` in TSX.
- The TSX helper `supports("apple", kind)` returns `true` for every kind, including `motion` and `mediaLibrary` on macOS, where the call fails.

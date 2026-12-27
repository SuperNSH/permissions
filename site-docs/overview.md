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
| macOS | All 16. `motion` needs macOS 14 |
| Android | All except `photosAddOnly`, `reminders` and `appTrackingTransparency` |
| Windows | `camera`, `microphone`, `location` |
| Web | `camera`, `microphone`, `location`, `notifications`, `motion` |
| Linux | All 16. See [Linux](/permissions/latest/docs/guides/platform-setup/#linux) |

## Limits

- CI tests each platform's mapping against scripted answers, Linux against mock portals, and Android on emulators. Nothing is tried on a real device.
- `openSettings` is not available on the web. On Linux it needs GNOME or KDE.
- The library has no screen capture kind.

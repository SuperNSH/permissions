# nsh-permissions

Check, request and open settings for camera, microphone, photos, location, notifications and more.

Part of the [Native Shell](https://nsh.dev) (NSH) capability set. Rust and TSX exports live at the repository root, with examples under `examples/`.

## Install

In the app's directory:

```sh
nsh add nsh-permissions
```

Requires NSH 0.11.1 or later. TSX code imports from `nsh-permissions`, `nsh-permissions/rust`, and `nsh-permissions/memory`.

## Try the demo

The demo in `examples/demo` checks, requests and opens settings for a representative set of kinds. Open it on the web at https://supernsh.github.io/permissions/, or download a build of the latest `master`:

| Platform | Download |
|---|---|
| macOS (Apple silicon) | [permissions-demo-macos-arm64.zip](https://github.com/SuperNSH/permissions/releases/latest/download/permissions-demo-macos-arm64.zip) |
| macOS (Intel) | [permissions-demo-macos-x86_64.zip](https://github.com/SuperNSH/permissions/releases/latest/download/permissions-demo-macos-x86_64.zip) |
| Linux x86_64 | [permissions-demo-linux-x86_64.tar.gz](https://github.com/SuperNSH/permissions/releases/latest/download/permissions-demo-linux-x86_64.tar.gz) |
| Linux arm64 | [permissions-demo-linux-arm64.tar.gz](https://github.com/SuperNSH/permissions/releases/latest/download/permissions-demo-linux-arm64.tar.gz) |
| Windows x86_64 | [permissions-demo-windows-x86_64.zip](https://github.com/SuperNSH/permissions/releases/latest/download/permissions-demo-windows-x86_64.zip) |
| Windows arm64 | [permissions-demo-windows-arm64.zip](https://github.com/SuperNSH/permissions/releases/latest/download/permissions-demo-windows-arm64.zip) |
| iOS simulator | [permissions-demo-ios-simulator.zip](https://github.com/SuperNSH/permissions/releases/latest/download/permissions-demo-ios-simulator.zip) |
| Android (arm64) | [permissions-demo-android.apk](https://github.com/SuperNSH/permissions/releases/latest/download/permissions-demo-android.apk) |
| Web (static site) | [permissions-demo-web.tar.gz](https://github.com/SuperNSH/permissions/releases/latest/download/permissions-demo-web.tar.gz) |

- **macOS:** the app is signed ad hoc, not notarized, and needs macOS 14 or later. Clear the download quarantine before opening it: `xattr -dr com.apple.quarantine <the unzipped .app>`.
- **iOS simulator:** an arm64 simulator build, so it needs Xcode with an iOS simulator runtime on an Apple silicon Mac. Unzip it and install it on a booted simulator with `xcrun simctl install booted <the unzipped .app>`.

`examples/tsx-app` holds the TSX test suite, and `examples/rust-app` holds the Rust example and headless test.

## Install and use it in Rust

Add the crate to `Cargo.toml`:

```toml
[dependencies]
nsh-permissions = "0.6"
```

```rust
use nsh_permissions::{Permission, Permissions, PermissionsError, Status};

async fn camera_status(permissions: &Permissions) -> Result<Status, PermissionsError> {
    permissions.check(Permission::Camera).await
}
```

Match on `error.code()` for the cases an app handles, such as `ERR_PERMISSIONS_IN_PROGRESS` or `ERR_PERMISSIONS_TIMEOUT`.

## Install and use it in TSX

After `nsh add nsh-permissions`, import as below. From a local checkout instead, add a path dependency in the app's `nsh.json`:

```json
{
  "name": "My app",
  "id": "com.example.app",
  "version": "0.1.0",
  "build": 1,
  "entry": "App.tsx",
  "dependencies": {
    "nsh-permissions": { "path": "path/to/permissions" }
  }
}
```

```tsx
import { mount, Text, View } from "nsh";
import { Permissions, PermissionsError } from "nsh-permissions";

const permissions = new Permissions();

function App() {
  const check = () => {
    permissions.check("camera").then(
      (status) => console.log(status),
      (error: unknown) =>
        console.log(error instanceof PermissionsError ? error.code : "unknown error"),
    );
  };
  return (
    <View class="flex-1 p-4">
      <Text role="button" onPress={check} class="rounded-(--radius) bg-muted px-3 py-2">
        Check camera
      </Text>
    </View>
  );
}

mount(App);
```

**iOS and macOS need usage descriptions before a prompt can show.** The app declares them in its `nsh.json` `ios.infoPlist` / `macos.infoPlist`; `examples/demo/nsh.json` has the full set, and a prompt with no key returns `ERR_PERMISSIONS_BACKEND`.

**Android reads the app's manifest.** Declare the permissions for the kinds the app uses under `android.permissions`; a kind the manifest does not declare resolves `permanentlyDenied` without a dialog. `examples/demo/nsh.json` declares the ones its screen uses:

```json
{
  "android": {
    "permissions": ["android.permission.CAMERA", "android.permission.RECORD_AUDIO"]
  }
}
```

## Platforms

Every supported permission kind calls native platform APIs directly; unsupported kinds return `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM` immediately:

- **Apple (iOS and macOS):** `AVFoundation` (`camera`, `microphone`), `Photos` (`photos`, `photosAddOnly`), `CoreLocation` (`location`, `locationAlways`, `locationWhenInUse`), `UserNotifications` (`notifications`), `CoreBluetooth` (`bluetooth`), `Speech` (`speech`), `EventKit` (`calendar`, `reminders`), `Contacts` (`contacts`), `CoreMotion` (`motion`; on macOS 14 and later it is headphone motion), `MediaPlayer` on iOS and `StoreKit` on macOS (`mediaLibrary`), `AppTrackingTransparency` (`appTrackingTransparency`, iOS), plus `open_settings` via `UIApplication` (iOS) and `NSWorkspace` (macOS).
- **Android:** runtime checks and `PackageManager` manifest inspection over JNI, NSH's permission prompt (`nsh::permissions`) for requests, and `Settings` intents (`open_settings`) across all 13 Android-supported kinds (`camera`, `microphone`, `photos`, `location`, `locationAlways`, `locationWhenInUse`, `notifications`, `bluetooth`, `speech`, `calendar`, `contacts`, `motion`, `mediaLibrary`); `photosAddOnly`, `reminders`, and `appTrackingTransparency` return `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM`. A refusal Android will not ask about again is `permanentlyDenied`. Photos chosen one by one (Android 14) are `limited`. `locationAlways` asks for foreground location first.
- **Windows:** `AppCapability` (including `RequestAccessAsync` when Windows asks for a per-call prompt) + Windows Registry `ConsentStore` / `AppPrivacy` policy checks and `ShellExecuteW` `ms-settings:` URIs for `camera`, `microphone`, and `location`; the other 13 kinds return `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM`.
- **Linux:** all 16 kinds answer. See [Linux](#linux). Builds and passes tests in CI. Not yet tried on a real desktop, Flatpak or Snap.
- **Web (`wasm32` & TSX):** `navigator.permissions.query`, `Notification`, `MediaDevices.getUserMedia`, `Geolocation`, and `DeviceMotionEvent` for `camera`, `microphone`, `location`, `notifications`, and `motion`; the other 11 kinds and `open_settings` return `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM`.

## Linux

An ordinary app has no permission step on Linux, so most kinds are `granted`. These read the system:

| Kind | Ordinary app |
|---|---|
| `camera` | `permanentlyDenied` when there are cameras and the user can open none of them (`/dev/video*`); else `granted` |
| `location`, `locationWhenInUse`, `locationAlways` | asks GeoClue: `granted`; `permanentlyDenied` when its settings refuse the app; `ERR_PERMISSIONS_SERVICE_DISABLED` when location is off or GeoClue is missing |
| `notifications` | `granted` when a notification service runs or can be started; else `ERR_PERMISSIONS_SERVICE_DISABLED` |
| `bluetooth` | the same, for BlueZ |
| all others | `granted` |

A Flatpak or a strictly confined Snap gets what its sandbox allows, and asks through [xdg-desktop-portal](https://flatpak.github.io/xdg-desktop-portal/docs/):

| Kind | Flatpak | Snap plug | Without it |
|---|---|---|---|
| `camera` | `--device=all` | `camera` | the Camera portal: `check` never prompts, `request` does |
| `microphone`, `speech` | `--socket=pulseaudio` | `audio-record` | `permanentlyDenied` |
| `photos`, `photosAddOnly` | access to `xdg-pictures` (read-only is not enough to add) | `home` | `limited`: the user picks files in the file chooser |
| `mediaLibrary` | access to `xdg-music` and `xdg-videos` | `home` | `limited` |
| `location`, `locationWhenInUse` | | | the Location portal on `request` |
| `locationAlways` | | | the Location portal, then the Background portal |
| `notifications` | `--talk-name=org.freedesktop.Notifications` | | the Notification portal |
| `bluetooth` | `--allow=bluetooth` or `--system-talk-name=org.bluez` | `bluez` | `permanentlyDenied` |
| `calendar`, `reminders` | `--talk-name` for Evolution Data Server or Akonadi | `calendar-service` | `permanentlyDenied` |
| `contacts` | the same | `contacts-service` | `permanentlyDenied` |
| `motion` | `--system-talk-name=net.hadess.SensorProxy` or `--device=all` | `iio` | `permanentlyDenied` |
| `appTrackingTransparency` | | | `granted` |

- The Location portal cannot be read without asking. In a sandbox, `check` for location is `granted` only after a `request` in the same run got it, and `denied` before that.
- A missing portal or bus, or a switch turned off in the system's privacy settings, is `ERR_PERMISSIONS_SERVICE_DISABLED`.
- A cancelled or timed-out request closes the portal's request.
- `locationAlways` asks the [Background portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Background.html) with autostart off. The portal then removes a start-at-login entry the app had set through it.
- `open_settings` opens GNOME Settings (the matching page on GNOME 45 and later) for camera, location, microphone, speech, notifications and Bluetooth, and KDE System Settings for microphone, speech, notifications and Bluetooth. Other desktops and kinds have no such page and return `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM`.
- There is no screen capture kind. On Linux that consent belongs to the capture session itself ([ScreenCast portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.ScreenCast.html)).

## Layout

- `src/`, `tests/`, `tsx/`, `Cargo.toml`, `nsh.json`: the unified root Rust crate and TypeScript exports.
- `examples/demo`: complete TSX demo app packaged for all 9 targets on `master`.
- `examples/tsx-app`: pure `nsh/test` suite and example app.
- `examples/rust-app`: Rust example app with `nsh_testing::Headless` integration test.
- `docs/`: brief, decisions, goals and the parity ledger.
- `.github/workflows/`: CI, crate publishing, and changelog release workflows.

## Checks

GitHub Actions compiles and tests every change: `format`; `rust` on Linux, macOS and Windows (clippy with `-D warnings`, then the crate and `examples/rust-app` tests, and on macOS clippy for iOS and the iOS simulator); `package` with `scripts/publish-crates.sh verify` and `scripts/check-nsh-add.sh`; `cross-check` for Android and wasm; `android` (the demo on API 30 and 35 emulators, answering the system's dialogs); `typescript` (`nsh check`, `nsh build` with no warnings, `nsh test`, and the demo check); and, on `master`, the demo for all 9 targets, the `latest` release, and the Pages deployment.

Each platform's mapping is tested against a scripted seam. Linux is also tested on a private D-Bus bus with mock portals, GeoClue and GNOME Settings. Android answers real system dialogs on emulators. Apple, Windows and web prompts are not shown in CI, and nothing is tried on a real device.

## Docs

- [docs/brief.md](docs/brief.md): the problem and the options considered.
- [docs/goals.md](docs/goals.md): the contract, error codes, support matrix and edge cases.
- [docs/parity.md](docs/parity.md): the row-by-row comparison with `permission_handler` and `react-native-permissions`.
- [docs/decisions.md](docs/decisions.md): the choices and why.

## License

MIT. See [LICENSE](LICENSE).

Repository: https://github.com/SuperNSH/permissions

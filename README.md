# nsh-permissions

Check, request and open settings for camera, microphone, photos, location, notifications and more.

Part of the [Native Shell](https://nsh.dev) (NSH) capability set. Unified root layout matching `nsh-biometrics` and `supernsh-icons`: Rust crate and TSX exports at the repository root, examples in `examples/`, docs in `docs/`, and CI on GitHub Actions.

## Install

In the app's directory:

```sh
nsh add nsh-permissions
```

Requires NSH 0.8.1 or later. TSX code imports from `nsh-permissions`, `nsh-permissions/rust`, and `nsh-permissions/memory`.

## Platforms

Every supported permission kind calls native platform APIs directly; unsupported kinds return `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM` immediately:

- **Apple (iOS and macOS):** `AVFoundation` (`camera`, `microphone`), `Photos` (`photos`, `photosAddOnly`), `CoreLocation` (`location`, `locationAlways`, `locationWhenInUse`), `UserNotifications` (`notifications`), `CoreBluetooth` (`bluetooth`), `Speech` (`speech`), `EventKit` (`calendar`, `reminders`), `Contacts` (`contacts`), `CoreMotion` (`motion`, iOS), `MediaPlayer` (`mediaLibrary`, iOS), `AppTrackingTransparency` (`appTrackingTransparency`), plus `open_settings` via `UIApplication` (iOS) and `NSWorkspace` (macOS).
- **Android:** pure JNI runtime checks, `PackageManager` manifest inspection, `shouldShowRequestPermissionRationale`, `Activity.requestPermissions` with window-focus polling, and `Settings` intents (`open_settings`) across all 13 Android-supported kinds (`camera`, `microphone`, `photos`, `location`, `locationAlways`, `locationWhenInUse`, `notifications`, `bluetooth`, `speech`, `calendar`, `contacts`, `motion`, `mediaLibrary`); `photosAddOnly`, `reminders`, and `appTrackingTransparency` return `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM`.
- **Windows:** `AppCapability` + Windows Registry `ConsentStore` / `AppPrivacy` policy checks and `ShellExecuteW` `ms-settings:` URIs for `camera`, `microphone`, and `location`; the other 13 kinds return `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM`.
- **Linux:** every kind returns `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM` (no desktop permission broker).
- **Web (`wasm32` & TSX):** `navigator.permissions.query`, `Notification`, `MediaDevices.getUserMedia`, `Geolocation`, and `DeviceMotionEvent` for `camera`, `microphone`, `location`, `notifications`, and `motion`; the other 11 kinds and `open_settings` return `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM`.

## Layout

- `src/`, `tests/`, `tsx/`, `Cargo.toml`, `nsh.json`: the unified root Rust crate and TypeScript exports.
- `examples/demo`: complete TSX demo app packaged for all 9 targets on `master`.
- `examples/tsx-app`: pure `nsh/test` suite and example app.
- `examples/rust-app`: Rust example app with `nsh_testing::Headless` integration test.
- `docs/`: brief, decisions, goals and the parity ledger.
- `.github/workflows/`: CI, crate publishing, and changelog release workflows.

## Checks

GitHub Actions compiles and tests every change (`format`, `rust` across Linux/macOS/Windows, `package` with `scripts/check-nsh-add.sh`, `cross-check` for iOS/iOS-sim/Android/wasm, `typescript`, and `demo` packaging). Nothing builds on a developer's machine.

## Licence

MIT. See [LICENSE](LICENSE).

Repository: https://github.com/SuperNSH/permissions

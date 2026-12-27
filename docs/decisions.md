# Decisions

Each entry says what was chosen and why. `docs/goals.md` holds the goals, acceptance criteria and edge cases; `docs/parity.md` lists what each API does on each platform.

## Open

None.

## Decided

### No external permissions crate

Decided 2026-11-09. The brief's research found no Rust crate that covers runtime permissions on all five platforms, so this crate owns the API itself: a `Permissions` facade over the `PermissionBackend` trait, with one bridge per platform that maps that platform's own answers through a raw seam. Flutter's `permission_handler` set the status model and react-native-permissions stays a reference for platform behaviour; neither becomes a dependency.

### Platforms in scope: apple, android, windows, linux, web

Decided 2026-11-09, amended 2026-12-05. Every platform now routes directly through native OS APIs without requiring NSH host bridge extensions: Apple calls `AVFoundation`, `Photos`, `CoreLocation`, `UserNotifications`, `CoreBluetooth`, `Speech`, `EventKit`, `Contacts`, `CoreMotion`, `MediaPlayer`, `AppTrackingTransparency`, `UIApplication`, and `NSWorkspace` via `objc2`; Android calls `checkSelfPermission`, `getPackageInfo`, `shouldShowRequestPermissionRationale`, `requestPermissions`, `NotificationManager`, and `Settings` intents over JNI; Windows calls `AppCapability`, Windows Registry `ConsentStore`/`AppPrivacy`, and `ShellExecuteW`; Web (`wasm32`) calls `web-sys` Permissions/Notification/MediaDevices/Geolocation/DeviceMotion APIs. Unsupported kinds return `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM` immediately. Linux was unsupported until 2026-12-27.

### Linux answers every kind

Decided 2026-12-27. Replaces "Linux supports nothing by design". An ordinary Linux app has no permission step, so reporting "unsupported" made portable code treat a working camera as missing. A kind is `granted` unless something real can refuse it: camera device files the user cannot open, GeoClue, and the notification and BlueZ services. A Flatpak or strictly confined Snap is limited by what it declares, and asks through xdg-desktop-portal where a portal exists. `locationAlways` maps to the Background portal, requested with autostart off. There is no screen capture kind: ScreenCast consent belongs to the capture session. The D-Bus calls use `zbus`, each call runs on its own thread, and every wait is bounded.

### Android requests go through NSH

Decided 2026-12-27. NSH gives Rust only the application context, so calling `Activity.requestPermissions` from this crate could not work. Requests now use `nsh::permissions` from `nsh-platform-android`, which drives the system prompt and remembers refusals Android will not ask about again. That replaces the window-focus polling and the rationale inference.

### NSH version: 0.8.1 unified root layout

Decided 2026-12-05. Upgraded `nsh-core` / `nsh-*` to `0.8.1`, `nsh.json` to `"nsh": ">=0.8.1"`, and adopted the unified root `nshm` layout (`Cargo.toml`, `nsh.json`, `src/`, `tsx/`, `tests/` at root, with `examples/{demo,tsx-app,rust-app}`).

### Bluetooth gets direct platform implementations

Decided 2026-12-05. Bluetooth was already in the support matrix, but every production seam answered `BridgeUnavailable`. It was the first kind after notifications to get a direct implementation: Apple reads `CBManager.authorizationClass()` and creates a `CBCentralManager` only from a request whose answer is `NotDetermined`, polling for up to 25 s. Android uses JNI `checkSelfPermission` and `GET_PERMISSIONS` for check and `requestPermissions` for request, mapping API 31+ with targetSdk 31+ to scan/connect/advertise and older devices or targets to the install-time pair. Check never prompts. The Android dialog poll tracks `hasWindowFocus` so a first prompt that is still open is not reported as permanent denial; a denial is permanent only after the dialog is gone (or a 1.5 s grace when the system shows none) and the rationale is false. CoreBluetooth objects are retained behind a small `CbPtr` wrapper because `Retained<CBCentralManager>` is not `Send`/`Sync`. `open_settings` opens the platform settings page. The 0.8.1 migration extended the direct approach to every supported kind; the demo declares the Android permissions and the Apple usage descriptions its screen uses, and the README shows where an app declares its own.

### The Android rationale rule was amended

Decided 2026-11-09. The frozen contract's Android row was inverted against both references: after a raw denied answer on API 33+, react-native-permissions maps `shouldShowRequestPermissionRationale` true to `DENIED` and false to `BLOCKED` (`RNPermissionsModuleImpl.kt`), and permission_handler infers the same through `ActivityCompat.shouldShowRequestPermissionRationale` (`PermissionUtils.java`). The corrected rule, now the contract: rationale true resolves `denied` (the user denied without "don't ask again", so the dialog can still show) and rationale false resolves `permanentlyDenied` (the dialog will never show).

Superseded on 2026-12-27 by "Android requests go through NSH": NSH reads the flag, not this crate.

### The targetSdk-32 notifications rule was amended

Decided 2026-11-09. The frozen contract's row said a notifications request on targetSdk 32 or lower resolves `denied` without starting the dialog, which contradicted both references and the contract's own legacy-grant row: react-native-permissions keys its pre-Android-13 path on API < 33 (`methods.android.ts`, `USES_LEGACY_NOTIFICATIONS`) and answers from `areNotificationsEnabled()` (`RNPermissionsModuleImpl.kt`), and permission_handler reads the same channel state in `checkNotificationPermissionStatus()` (`PermissionManager.java`). The corrected rule, now the contract: on `target_sdk <= 32` a notifications request resolves the same answer as check (a declared kind resolves `granted`, the legacy install-time grant; an undeclared kind resolves `permanentlyDenied` through the undeclared rule) and the dialog seam is never started. The pre-13 notification-channel state is not modelled, a documented simplification.

### References verified

`docs/brief.md` names the references without URLs. The four URLs came from the task brief and were verified against the clones' git remotes, which match the canonical upstreams exactly, so no canonical-URL correction was needed: `https://github.com/Baseflow/flutter-permission-handler`, `https://github.com/zoontek/react-native-permissions`, `https://github.com/longbridge/nsh`, `https://github.com/SuperNSH/biometrics`.

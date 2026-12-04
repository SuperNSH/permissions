# Decisions

Each entry says what was chosen and why. `docs/goals.md` holds the goals, acceptance criteria and edge cases; `docs/parity.md` lists what each API does on each platform.

## Open

None.

## Decided

### No external permissions crate

Decided 2026-11-09. The brief's research found no Rust crate that covers runtime permissions on all five platforms, so this crate owns the API itself: a `Permissions` facade over the `PermissionBackend` trait, with one bridge per platform that maps that platform's own answers through a raw seam. Flutter's `permission_handler` set the status model and react-native-permissions stays a reference for platform behaviour; neither becomes a dependency.

### Platforms in scope: apple, android, windows, linux, web

Decided 2026-11-09, amended 2026-12-05. The first release covers every platform an NSH app ships on, mostly with pure-logic bridges: the real OS bindings are the NSH-host integration point, and until the host wires them the production raw seams resolve `Err(BridgeUnavailable)`, stated honestly. That answer is coded, never panics, never hangs, and never reports a silent `denied`. Notifications are the exception since NSH 0.6.0: `platform/notifications.rs` wraps the Apple, Android and web bridges and answers that kind from `notification_permission` / `request_notification_permission` (`Default` reads `Denied`, `Denied` reads `PermanentlyDenied`, `Unavailable` is `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM`); `open_settings` and every other kind stay with the bridge. Bluetooth joined it on 2026-12-05: Apple and Android call CoreBluetooth and JNI directly, with `open_settings` still unavailable. NSH has no call for the other fourteen kinds. Linux supports nothing by design: there is no permission broker to talk to, so every kind resolves `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM` at once.

### NSH version: nsh-core 0.8.0 minimum, 0.8.1 locked

Decided 2026-11-09 on 0.4.0; moved to 0.5.0 on 2026-11-12 with the sibling libraries, and to 0.5.1 on 2026-11-17, and to 0.6.0 on 2026-11-18, to 0.7.1 on 2026-11-25, and to 0.8.0 on 2026-12-02. On 2026-12-05 the lock file and CI moved to 0.8.1, while the manifest keeps the caret requirement `nsh-core = "0.8.0"`. The minimum cannot rise without breaking apps built with NSH 0.8.0: `nsh-cli` 0.8.0 writes exact `nsh-core = "=0.8.0"` dependencies. The crate requires 0.8.0 or later and is tested and locked against 0.8.1; that lock move passed CI run 47446416266 green on every job.

### Bluetooth gets direct platform implementations

Decided 2026-12-05. Bluetooth was already in the support matrix, but every production seam answered `BridgeUnavailable`. It is now the second kind served outside the NSH host bridge. Apple reads `CBManager.authorizationClass()` and creates a `CBCentralManager` only from a request whose answer is `NotDetermined`, polling for up to 25 s. Android uses JNI `checkSelfPermission` and `GET_PERMISSIONS` for check and `requestPermissions` for request, mapping API 31+ with targetSdk 31+ to scan/connect/advertise and older devices or targets to the install-time pair. Check never prompts. The Android dialog poll tracks `hasWindowFocus` so a first prompt that is still open is not reported as permanent denial; a denial is permanent only after the dialog is gone (or a 1.5 s grace when the system shows none) and the rationale is false. CoreBluetooth objects are retained behind a small `CbPtr` wrapper because `Retained<CBCentralManager>` is not `Send`/`Sync`. `open_settings` stays `BridgeUnavailable`: NSH 0.8.0 has no Bluetooth settings call and this crate does not link the platform settings APIs. The other fourteen kinds remain host-gated.

### The Android rationale rule was amended

Decided 2026-11-09. The frozen contract's Android row was inverted against both references: after a raw denied answer on API 33+, react-native-permissions maps `shouldShowRequestPermissionRationale` true to `DENIED` and false to `BLOCKED` (`RNPermissionsModuleImpl.kt`), and permission_handler infers the same through `ActivityCompat.shouldShowRequestPermissionRationale` (`PermissionUtils.java`). The corrected rule, now the contract: rationale true resolves `denied` (the user denied without "don't ask again", so the dialog can still show) and rationale false resolves `permanentlyDenied` (the dialog will never show).

### The targetSdk-32 notifications rule was amended

Decided 2026-11-09. The frozen contract's row said a notifications request on targetSdk 32 or lower resolves `denied` without starting the dialog, which contradicted both references and the contract's own legacy-grant row: react-native-permissions keys its pre-Android-13 path on API < 33 (`methods.android.ts`, `USES_LEGACY_NOTIFICATIONS`) and answers from `areNotificationsEnabled()` (`RNPermissionsModuleImpl.kt`), and permission_handler reads the same channel state in `checkNotificationPermissionStatus()` (`PermissionManager.java`). The corrected rule, now the contract: on `target_sdk <= 32` a notifications request resolves the same answer as check (a declared kind resolves `granted`, the legacy install-time grant; an undeclared kind resolves `permanentlyDenied` through the undeclared rule) and the dialog seam is never started. The pre-13 notification-channel state is not modelled, a documented simplification.

### References verified

`docs/brief.md` names the references without URLs. The four URLs came from the task brief and were verified against the clones' git remotes, which match the canonical upstreams exactly, so no canonical-URL correction was needed: `https://github.com/Baseflow/flutter-permission-handler`, `https://github.com/zoontek/react-native-permissions`, `https://github.com/longbridge/nsh`, `https://github.com/SuperNSH/biometrics`.

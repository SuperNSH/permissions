# nsh-permissions

Check, request and open settings for camera, microphone, photos, location, notifications and more.

Part of the Native Shell (NSH) capability set. Same layout as the other SuperNSH repos: a Rust crate, docs in `docs/`, CI on GitHub Actions, and a web status page on GitHub Pages at https://supernsh.github.io/permissions/.

## Install

In the app's directory:

```sh
nsh add nsh-permissions
```

Requires NSH 0.8.0 or later; tested and locked against 0.8.1 (CI run [47446416266](https://github.com/SuperNSH/permissions/actions/runs/47446416266), green on every job). The manifest keeps the 0.8.0 minimum so apps built with NSH 0.8.0 still resolve.

TSX code imports from `nsh-permissions`.

## Status

**Implemented.** The frozen API passed run 44376370620 on `master` (https://github.com/SuperNSH/permissions/actions/runs/44376370620) on every job: `format`; `rust` on Linux, macOS and Windows (clippy `-D warnings`, `cargo test --all-targets`); `check` for aarch64-apple-ios-sim, aarch64-linux-android and wasm32-unknown-unknown; and `typescript` (`nsh check`, `nsh build` with no warnings, `nsh test`). The Rust crate in `crates/nsh-permissions` has the frozen API: 16 permission kinds, 5 statuses, 8 error codes, and the `Permissions` facade (check, request, open_settings, cancel) with the one-request-per-kind, resolve-exactly-once and deadline guarantees tested against a scripted backend. The TypeScript package in `packages/nsh-permissions` mirrors it, and every canonical test name in [docs/goals.md](docs/goals.md) exists on the side the table assigns it. That run predates the Bluetooth implementation below; the rest of the surface it covers is unchanged.

**Bluetooth is real on Apple and Android.** `check` reads the platform authorization without prompting: `CBManager.authorizationClass()` on Apple, `Context.checkSelfPermission` plus the manifest's `requestedPermissions` on Android. For Bluetooth, `request` is the only path that can show a dialog: Apple creates a `CBCentralManager` when the answer is `NotDetermined` and polls for up to 25 s; Android 31+ with targetSdk 31+ asks for `BLUETOOTH_SCAN`, `BLUETOOTH_CONNECT` and `BLUETOOTH_ADVERTISE`; API 30 and lower, and apps targeting 30 or lower on newer devices, use the install-time `BLUETOOTH`/`BLUETOOTH_ADMIN` pair. Android waits for the dialog to take and release window focus (or a 1.5 s grace period when no dialog appears) before it treats a denial as permanent, so a still-open dialog is not reported as permanent denial. A manifest that declares `BLUETOOTH_SCAN` without `android:usesPermissionFlags="neverForLocation"` can also need location permission on Android 12; that flag belongs to the app's manifest. On Apple the app needs `NSBluetoothAlwaysUsageDescription` in its Info.plist (and the `com.apple.security.device.bluetooth` entitlement on macOS); the Bluetooth module supplies both through its crate metadata, and an app using only `nsh-permissions` must add them itself. The new tests — `apple_bluetooth_maps_authorization_statuses`, `apple_bluetooth_check_does_not_prompt`, `android_bluetooth_permission_sets_follow_the_api_level`, `android_bluetooth_missing_permissions_are_the_ungranted`, `android_bluetooth_declared_requires_every_permission`, `android_bluetooth_check_does_not_start_dialog`, `android_bluetooth_check_granted`, `android_bluetooth_dialog_open_is_not_permanent`, `android_bluetooth_dialog_dismissed_is_denied`, `android_bluetooth_dialog_never_shown_waits_for_grace`, `android_bluetooth_request_granted` and `android_bluetooth_denied_request_is_permanent` — passed CI run 47423588303 (https://github.com/SuperNSH/permissions/actions/runs/47423588303) on 2026-12-05, which was green on every job. No test opens a real radio or a device permission prompt.

**Still blocked.** The other fourteen kinds remain pure logic over scripted seams: their production seams answer `ERR_PERMISSIONS_BRIDGE_UNAVAILABLE` until the NSH host integration lands, so no real device or OS dialog has answered for them. Notifications are the one other exception: Apple, Android and the web serve that kind through NSH 0.8.0's `notification_permission` and `request_notification_permission`, tested against a scripted source. `open_settings` stays unavailable for Bluetooth because NSH 0.8.0 has no call for it and this crate does not link the platform settings APIs. Device testing, screenshots on a simulator and real-OS prompts for the other kinds need that integration plus hardware, and are not claimed. Read [docs/brief.md](docs/brief.md) for the approach and [docs/parity.md](docs/parity.md) for the row-by-row API ledger against Flutter's `permission_handler` and `react-native-permissions`.

## Approach

The status model is `permission_handler`'s: `granted`, `denied`, `permanentlyDenied`, `limited`, `restricted`, as a Rust enum and a TypeScript union with stable wire names. Check, request, then open settings when permanently denied. One request runs per kind at a time, and every call resolves exactly once within its deadline (a status, a coded error, or a cancel). Each platform's rules (iOS prompts once, then only Settings changes it; Android infers permanent denial from the rationale flag after the dialog is gone; the Windows privacy toggle gates everything) sit behind one `PermissionBackend` trait, scripted in tests. Bluetooth is the exception: its Apple and Android arms call CoreBluetooth and JNI directly, while the other kinds' production seams wait on the NSH host integration.

## Layout

- `crates/nsh-permissions`: the Rust crate, one member of the workspace at the repo root.
- `packages/nsh-permissions`: the TypeScript package.
- `docs/`: brief, decisions, goals and the parity ledger.
- `.github/workflows/ci.yml`: the CI gates; `site/` is the status page, published by `.github/workflows/pages.yml`.
- `.zcode/workflow.ts`: the phases this area will run through.

## Checks

GitHub Actions compiles and tests every change. Local runs are for iteration only, and a status claim needs a passing CI run.

## Licence

MIT. See [LICENSE](LICENSE).

Repository: https://github.com/SuperNSH/permissions

# Goals: nsh-permissions

## 1. Goals

One API for runtime permissions in Native Shell apps, called from Rust and from TSX: `check`, `request` and `open_settings` for camera, microphone, photos, location, notifications and eleven more kinds, across Apple, Android, Windows, Linux and the web. The status model mirrors Flutter's `permission_handler`: `granted`, `denied`, `permanentlyDenied`, `limited`, `restricted`. The intended flow is the brief's: check, request, then open settings when the answer is `permanentlyDenied`.

Two guarantees hold on every platform:

- Every call resolves exactly once: a success, a coded failure, or a cancel. Never a hang, never a second answer.
- One request per kind runs at a time; a second concurrent request resolves `ERR_PERMISSIONS_IN_PROGRESS` at once.

Failures carry stable codes, never a silent `denied`. A missing host bridge reports itself as `ERR_PERMISSIONS_BRIDGE_UNAVAILABLE`, and a kind a platform does not have reports `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM` instead of pretending a dialog could show.

## 2. Acceptance criteria

- [x] The frozen API surface is implemented in Rust (`src/`) and TypeScript (`tsx/`, with the tests in `examples/tsx-app/tests/`) with identical wire names: the sixteen kind strings and the five status strings are byte-identical on both sides.
- [x] Every behaviour row has a test under its canonical name below, in both suites where the row applies. The bridge modules compile on every host, so every bridge's tests run on every CI runner.
- [x] The gates are green in CI, exactly the jobs `.github/workflows/ci.yml` runs: `format` with `cargo fmt --all -- --check` for the root crate and `examples/rust-app`; `rust` on the Linux, macOS and Windows matrix with `cargo clippy -p nsh-permissions --all-targets --all-features -- -D warnings`, `cargo test -p nsh-permissions --all-features --no-fail-fast`, and the `examples/rust-app` clippy and tests; `package` with `scripts/publish-crates.sh verify` and `scripts/check-nsh-add.sh`; `cross-check` for Android and wasm with `cargo clippy -p nsh-permissions --target <target> --all-features -- -D warnings`, and the same for iOS and the iOS simulator in the macOS `rust` job; `android`, which packages the demo and answers its system dialogs on API 30 and 35 emulators (`scripts/android-permissions.py`); and `typescript` in `examples/tsx-app` with `nsh check`, `nsh build` passing with no warnings, `nsh test`, and the demo check. On `master`, the same run also packages the demo for all nine targets, replaces the `latest` release, and deploys Pages. The last full `master` run before this follow-up is 47886626729 (https://github.com/SuperNSH/permissions/actions/runs/47886626729), green on every job.
- [x] The 0.8.1 migration and the direct platform implementations pass the same matrix; run 47886626729 is their acceptance gate, green on every job including all nine demo builds.
- [x] No panic on any input: no `unwrap` or `expect` on external data, and a scripted hostile backend gets coded errors out, never a panic.
- [x] No call hangs past its deadline: requests 30 s and queries 10 s by default (`Timeouts`), enforced by the facade.

### Canonical test names

In both suites:

| Name | Rust | TypeScript |
|---|---|---|
| `every_kind_has_its_code_and_a_message` | inline in `src/error.rs` | `tests/errors.test.ts` |
| `every_kind_reaches_the_caller_with_its_code` | `tests/permissions.rs` | `tests/permissions.test.ts` |
| `unknown_kind_string_is_refused` | inline in `src/native.rs` | `tests/permissions.test.ts` |
| `status_wire_names_round_trip` | inline in `src/status.rs` | `tests/status.test.ts` |
| `support_matrix_matches_the_spec` | inline in `src/permission.rs` | `tests/permission.test.ts` |
| `second_request_while_one_runs_is_in_progress` | `tests/permissions.rs` | `tests/permissions.test.ts` |
| `a_call_resolves_exactly_once` | `tests/permissions.rs` | `tests/memory.test.ts` |
| `cancel_resolves_with_cancelled` | `tests/permissions.rs` | `tests/memory.test.ts` |
| `deadline_resolves_with_timeout` | `tests/permissions.rs` | `tests/memory.test.ts` |
| `ios_missing_bridge_is_never_silent_denial` | inline in `src/platform/apple.rs` | `tests/permissions.test.ts` |
| `web_notification_dismissed_is_denied` | inline in `src/platform/web.rs` | `tests/web.test.ts` |
| `web_unsupported_kinds_are_coded` | inline in `src/platform/web.rs` | `tests/web.test.ts` |

Rust only: the mapping lives in the bridge, and the TypeScript suite runs the memory and web backends, not the native bridges. `ios_prompt_once_then_permanent_denial`, `ios_limited_photos_is_distinct`, `ios_restricted_surfaces_as_restricted`, `apple_bluetooth_maps_authorization_statuses`, `apple_bluetooth_check_does_not_prompt` (`src/platform/apple.rs`); `android_notification_refusal_is_permanent_once_nsh_remembers_it`, `android_target_sdk_32_never_shows_the_dialog`, `android_legacy_notifications_disabled_are_permanent`, `android_undeclared_kind_never_prompts`, `android_restricted_surfaces_as_restricted`, `android_unsupported_kinds_are_coded`, `android_bluetooth_permission_sets_follow_the_api_level`, `android_bluetooth_missing_permissions_are_the_ungranted`, `android_bluetooth_declared_requires_every_permission`, `android_bluetooth_check_does_not_start_dialog`, `android_bluetooth_check_granted`, `android_bluetooth_check_undeclared_is_permanent`, `android_bluetooth_denied_request_is_permanent`, `android_every_dialog_kind_reports_a_permanent_refusal`, `android_background_location_asks_for_foreground_first`, `android_partial_media_selection_is_limited`, `android_selected_photos_are_partial_access`, `android_one_location_permission_is_enough_below_background` (`src/platform/android.rs`); `windows_privacy_disabled_reports_service_disabled`, `windows_unsupported_kinds_are_coded` (`src/platform/windows.rs`); `linux_ordinary_apps_are_granted_what_has_no_permission_step`, `linux_ordinary_apps_report_what_really_blocks_them`, `linux_an_empty_flatpak_gets_only_what_it_declares`, `linux_a_flatpak_with_holes_is_granted_through_them`, `linux_snap_plugs_decide_what_a_snap_may_use` (`src/platform/linux/tests.rs`); `linux_portal_camera_is_checked_without_a_dialog_and_granted_by_one`, `linux_dropped_request_closes_the_portal_request`, `linux_missing_portal_is_service_disabled`, `linux_host_location_is_what_geoclue_says` (`src/platform/linux/native_tests.rs`, on a private D-Bus bus with mock services).

Rust paths are under `src/`, TypeScript tests under `examples/tsx-app/tests/`. The TSX example's `App.tsx` screen, which runs `check("camera")` and shows the resulting status, has its `tests/app.test.tsx`, run by the `typescript` job.

## 3. The error enum

Every failure is a `PermissionsError` with an `ErrorKind`, a stable code and a one-sentence message. `Display` writes the code; apps match on `code()`. `Backend` carries the platform's own status code in `status()` where the platform gives one.

| Kind | Code | Fires when | Example |
|---|---|---|---|
| `UnsupportedPlatform` | `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM` | this platform has no such permission | `photosAddOnly` on Android, which `permission_handler` marks iOS-only; `open_settings` on a Linux desktop with no page for the kind |
| `InvalidArgument` | `ERR_PERMISSIONS_INVALID_ARGUMENT` | unknown kind string or a bad argument | a caller sends `"locationalways"`; the wire mapping refuses it instead of guessing |
| `BridgeUnavailable` | `ERR_PERMISSIONS_BRIDGE_UNAVAILABLE` | the host bridge is missing | the missing-iOS-Podfile-macro class of failure: a `permission_handler` app that forgets the `PERMISSION_CAMERA` macro gets a silent `denied`; here the unreachable raw seam reports this code, never a silent denial |
| `ServiceDisabled` | `ERR_PERMISSIONS_SERVICE_DISABLED` | a global service is off | location services turned off in the OS settings, the Windows camera privacy toggle off, or a Linux portal or service that is missing or switched off |
| `InProgress` | `ERR_PERMISSIONS_IN_PROGRESS` | one request per kind runs at a time | `request("camera")` is waiting on the system prompt and a second `request("camera")` arrives |
| `Cancelled` | `ERR_PERMISSIONS_CANCELLED` | the caller or the system cancelled | the app calls `cancel("camera")` while the prompt is showing; that request resolves `Cancelled` exactly once |
| `Timeout` | `ERR_PERMISSIONS_TIMEOUT` | the deadline passed; resolves once, never hangs | a backend that never answers; the facade resolves at the request deadline (30 s by default) |
| `Backend` | `ERR_PERMISSIONS_BACKEND` | the platform service failed | the OS API returns its own failure and the error keeps its status code in `status()` |

## 4. The support matrix

A `no` cell resolves `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM` at once. Both suites assert this table (`support_matrix_matches_the_spec`).

| Kind | Apple | Android | Windows | Linux | Web |
|---|---|---|---|---|---|
| `camera` | yes | yes | yes | yes | yes |
| `microphone` | yes | yes | yes | yes | yes |
| `photos` | yes | yes | no | yes | no |
| `photosAddOnly` | yes | no | no | yes | no |
| `location` | yes | yes | yes | yes | yes |
| `locationAlways` | yes | yes | no | yes | no |
| `locationWhenInUse` | yes | yes | no | yes | no |
| `notifications` | yes | yes | no | yes | yes |
| `bluetooth` | yes | yes | no | yes | no |
| `speech` | yes | yes | no | yes | no |
| `calendar` | yes | yes | no | yes | no |
| `contacts` | yes | yes | no | yes | no |
| `reminders` | yes | no | no | yes | no |
| `motion` | yes | yes | no | yes | yes |
| `mediaLibrary` | yes | yes | no | yes | no |
| `appTrackingTransparency` | yes | no | no | yes | no |

## 5. Edge cases

Each row names the edge case, the platform it belongs to, what this library does, and the canonical tests from section 2. A `—` means no test on that side; the row says why. "All" rows are facade guarantees tested through a scripted backend.

| Edge case | Platform | Our behaviour | Rust test | TS test |
|---|---|---|---|---|
| iOS prompts once; after a denial only Settings can change it | apple | `NotDetermined` plus a request prompts exactly once. Once the raw answer is `Denied`, check and request return `permanentlyDenied` and the prompt seam is never touched again. | `ios_prompt_once_then_permanent_denial` | — (apple bridge logic; the TS suite has no apple backend) |
| A missing Podfile macro must surface as `ERR_PERMISSIONS_BRIDGE_UNAVAILABLE`, never a silent denial | apple | an unreachable raw seam resolves `ERR_PERMISSIONS_BRIDGE_UNAVAILABLE`; the bridge never guesses `denied` | `ios_missing_bridge_is_never_silent_denial` | `ios_missing_bridge_is_never_silent_denial` |
| iOS 14+ limited photo access is distinct from authorized | apple | `limited` is reachable only for `photos`, `photosAddOnly` and `mediaLibrary`; no other kind reports it | `ios_limited_photos_is_distinct` | — (apple bridge logic) |
| MDM and parental controls surface as restricted | apple | a raw `Restricted` answer surfaces as `restricted` on check and request; the user cannot change it from the app | `ios_restricted_surfaces_as_restricted` | — (apple bridge logic) |
| Provisional notification authorization (iOS 12+) has no status here | apple | `permission_handler` carries a sixth status, `provisional`; this status model does not, and the raw seam does not model it. Not surfaced in the first release. | — (the raw seam has no provisional state to script) | — |
| iOS Bluetooth service state is hidden while the permission is denied | apple | `permission_handler` documents that Bluetooth's service status is always disabled when the permission is denied, and that iOS 13.0 misreported every check as denied. This API has no service-status query; bluetooth answers the authorization state only, so neither limitation applies. | — (no service-status surface exists to test) | — |
| iOS 14+ reduced location accuracy has no API here | apple | a user may grant approximate location; react-native-permissions exposes `checkLocationAccuracy` and `requestLocationAccuracy` for it. This release exposes no accuracy API, so location statuses do not distinguish full from reduced access. | — (no accuracy API this release) | — |
| Android has no status for "will not ask again" | android | NSH's permission prompt remembers a refusal Android will not ask about again. After a missing grant, a remembered refusal resolves `permanentlyDenied`; anything else, including a dismissed dialog, resolves `denied` | `android_notification_refusal_is_permanent_once_nsh_remembers_it` | — (android bridge logic) |
| `check` reports the permanent denial too | android | `permission_handler` returns `permanentlyDenied` only from a request, never a status check. Here the remembered refusal answers check and request alike, so a caller learns the dialog is gone without requesting. A deliberate divergence. | `android_notification_refusal_is_permanent_once_nsh_remembers_it` | — (android bridge logic) |
| targetSdk 32 or lower never shows the notification dialog | android | a notifications request resolves the same answer as check: a declared kind follows `NotificationManager.areNotificationsEnabled()` (`granted` when on, `permanentlyDenied` when off), an undeclared kind resolves `permanentlyDenied` through the undeclared rule, and the dialog seam is never started. | `android_target_sdk_32_never_shows_the_dialog`; `android_legacy_notifications_disabled_are_permanent` | — (android bridge logic) |
| Before API 33, notifications follow the channel state | android | with the kind declared and `api_level` below 33, check returns `granted` when notifications are enabled and `permanentlyDenied` when the user turned them off | `android_legacy_notifications_are_granted_at_install`; `android_legacy_notifications_disabled_are_permanent` | — |
| An undeclared Android manifest permission can never be granted | android | a kind missing from the manifest resolves `permanentlyDenied` on check and request, and the dialog is never started; Android cannot grant what is not declared | `android_undeclared_kind_never_prompts` | — (android bridge logic) |
| The photos permission changes name with the API level | android | API 32 and lower use `READ_EXTERNAL_STORAGE`, API 33+ uses `READ_MEDIA_IMAGES` (per `permission_handler`'s photos docs). The raw seam's `declared(kind)` hides the name; with neither declared, the undeclared rule above applies. | `android_undeclared_kind_never_prompts` | — (android bridge logic) |
| Android 11+ one-time grants are auto-revoked | android | a camera, microphone or location grant the user answered as "only this time" is revoked by the system 30-60 s after the app is terminated or backgrounded, so a `granted` status can go stale; callers re-check before each use | — (no dedicated canonical test this release) | — |
| MDM or work policy restricts a kind | android | `restricted()` true resolves `restricted`; the dialog never starts | `android_restricted_surfaces_as_restricted` | — (android bridge logic) |
| Bluetooth on Apple reads authorization without prompting | apple | check reads `CBManager.authorizationClass()` and maps NotDetermined to denied; it never creates a manager. request prompts only when the answer is NotDetermined. | `apple_bluetooth_maps_authorization_statuses`; `apple_bluetooth_check_does_not_prompt` | — (apple bridge logic) |
| Android 12+ requests the three Bluetooth runtime permissions | android | API 31+ with targetSdk 31+ maps `Bluetooth` to `BLUETOOTH_SCAN`, `BLUETOOTH_CONNECT` and `BLUETOOTH_ADVERTISE`; the manifest must declare all three, or the kind is permanently denied without a dialog. | `android_bluetooth_permission_sets_follow_the_api_level`; `android_bluetooth_missing_permissions_are_the_ungranted`; `android_bluetooth_declared_requires_every_permission`; `android_bluetooth_check_undeclared_is_permanent` | — (android bridge logic) |
| Android 11 and lower, or targetSdk 30 and lower, treats Bluetooth as install-time | android | API 30 and lower, or targetSdk 30 and lower on a newer device, maps `Bluetooth` to `BLUETOOTH` and `BLUETOOTH_ADMIN`; a declared kind is granted, no runtime dialog is started. | `android_bluetooth_permission_sets_follow_the_api_level`; `android_bluetooth_missing_permissions_are_the_ungranted` | — (android bridge logic) |
| Android 14 partial photo selection | android | with `READ_MEDIA_VISUAL_USER_SELECTED` granted and `READ_MEDIA_IMAGES` not, `photos` and `mediaLibrary` are `limited` | `android_partial_media_selection_is_limited`; `android_selected_photos_are_partial_access` | — (android bridge logic) |
| Background location needs foreground location first (Android 10+) | android | a `locationAlways` request asks for foreground location first and stops there if it is refused | `android_background_location_asks_for_foreground_first` | — (android bridge logic) |
| A refusal Android will not ask about again | android | NSH's permission prompt remembers it, and every dialog kind reports `permanentlyDenied` from check and request. A dismissed dialog stays `denied` | `android_every_dialog_kind_reports_a_permanent_refusal`; `android_bluetooth_denied_request_is_permanent` | — (android bridge logic) |
| Android Bluetooth check never prompts | android | check reads the manifest and `checkSelfPermission`; only request asks | `android_bluetooth_check_does_not_start_dialog`; `android_bluetooth_check_granted` | — (android bridge logic) |
| Kinds outside the Android matrix refuse at once | android | `photosAddOnly`, `reminders`, `appTrackingTransparency` resolve `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM` | `android_unsupported_kinds_are_coded` | — (android bridge logic) |
| Windows privacy toggles off mean the service is disabled | windows | the privacy toggle off for a kind resolves `ERR_PERMISSIONS_SERVICE_DISABLED` on check and request | `windows_privacy_disabled_reports_service_disabled` | — (windows bridge logic) |
| A locked policy surfaces as restricted | windows | `policy_locked(kind)` true resolves `restricted` | — (the frozen list names no Windows test for the locked-policy path) | — |
| Windows can ask for consent per call | windows | `AppCapability.CheckAccess` can answer `UserPromptRequired`; `request` then calls `AppCapability.RequestAccessAsync`, while `check` reports the current access without prompting. The scripted Windows tests cover the status mapping, not a real prompt. | — (no runner has a Windows consent dialog) | — |
| Kinds outside the Windows matrix refuse at once | windows | everything but camera, microphone and location resolves `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM` | `windows_unsupported_kinds_are_coded` | — (windows bridge logic) |
| An ordinary Linux app has no permission step | linux | a kind is `granted` unless the system can really refuse: unopenable cameras, GeoClue, a missing notification service or BlueZ | `linux_ordinary_apps_are_granted_what_has_no_permission_step`; `linux_ordinary_apps_report_what_really_blocks_them`; `linux_host_location_is_what_geoclue_says` | — (linux bridge logic) |
| A Flatpak or Snap gets only what it declares | linux | a missing hole or plug is `permanentlyDenied`, or `limited` where the file chooser still works | `linux_an_empty_flatpak_gets_only_what_it_declares`; `linux_a_flatpak_with_holes_is_granted_through_them`; `linux_snap_plugs_decide_what_a_snap_may_use` | — (linux bridge logic) |
| A portal check never shows a dialog | linux | camera check reads the permission store's answer through the portal; location has no such read, so check is `denied` until a request in the same run was granted | `linux_portal_camera_is_checked_without_a_dialog_and_granted_by_one`; `linux_sandboxed_location_is_remembered_once_granted` | — (linux bridge logic) |
| A portal request the caller gives up on is closed | linux | cancel, timeout or drop calls `Request.Close` | `linux_dropped_request_closes_the_portal_request` | — (linux bridge logic) |
| A dismissed web notification prompt resolves denied | web | a dismissed `Notification.requestPermission` dialog answers as denied, and the call resolves exactly once | `web_notification_dismissed_is_denied` | `web_notification_dismissed_is_denied` |
| The web has no settings app | web | `open_settings` resolves `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM` | — (the frozen list's web tests cover kinds and the dismissed dialog; no name covers `open_settings`) | — (same) |
| Kinds outside the web matrix refuse at once | web | everything but camera, microphone, location, notifications and motion resolves `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM` | `web_unsupported_kinds_are_coded` | `web_unsupported_kinds_are_coded` |
| A backend that answers twice resolves the caller once | all | the facade takes the first answer and drops later ones | `a_call_resolves_exactly_once` | `a_call_resolves_exactly_once` |
| A backend that never answers resolves `Timeout` at the deadline | all | the facade resolves `ERR_PERMISSIONS_TIMEOUT` when the deadline passes (30 s request, 10 s query by default) | `deadline_resolves_with_timeout` | `deadline_resolves_with_timeout` |
| A second request while one runs is refused | all | one in-flight request per kind; the second resolves `ERR_PERMISSIONS_IN_PROGRESS` at once | `second_request_while_one_runs_is_in_progress` | `second_request_while_one_runs_is_in_progress` |
| Cancelling resolves the running request once | all | `cancel(kind)` returns true only when a request for that kind is running, and that request resolves `ERR_PERMISSIONS_CANCELLED` exactly once | `cancel_resolves_with_cancelled` | `cancel_resolves_with_cancelled` |
| An unknown kind string is refused | all | a kind string outside the sixteen wire names resolves `ERR_PERMISSIONS_INVALID_ARGUMENT` | `unknown_kind_string_is_refused` | `unknown_kind_string_is_refused` |

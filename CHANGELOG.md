# Changelog

## [0.7.1] - 2026-12-30

- Require NSH 0.12.0.

## [0.7.0] - 2026-12-28

### Added

- Linux: every kind of permission answers. Flatpak and Snap apps use xdg-desktop-portal, and `open_settings` works on GNOME and KDE.
- macOS: `motion` and `mediaLibrary`.
- Android: `limited` when the user shares only some photos.

### Fixed

- Android: permission requests work, including on Android 8 to 11.
- iOS and macOS: `locationAlways` no longer times out when the user keeps "While Using".
- The web backend in TSX answers like the one in Rust.

### Changed

- Breaking: calls on Linux that failed with `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM` now return a status.
- Breaking: a request on the web fails as unsupported when the browser has no API for it. Before, it answered `denied`.
- Breaking: a packaged Windows app that does not declare contacts, appointments or userDataTasks gets `permanentlyDenied` instead of `granted`.
- A Flatpak or Snap app without direct access to notifications gets `ERR_PERMISSIONS_BACKEND` for `notifications` when xdg-desktop-portal is 1.19.0 or older: that version cannot tell whether the user turned them off.
- In a Linux sandbox, `locationAlways` removes a start-at-login entry that was set through the Background portal.

## [0.6.0] - 2026-12-27

- Require NSH 0.11.1.

## [0.5.0] - 2026-12-24

- Require NSH 0.11.0.

## [0.4.0] - 2026-12-18

- Require NSH 0.10.1.

## [0.3.0] - 2026-12-09

- Every platform's supported permission kinds now call the platform APIs directly instead of a host bridge; unsupported kinds still resolve `ERR_PERMISSIONS_UNSUPPORTED_PLATFORM`.
- Require NSH 0.9.
- The demo declares the Android permissions and the Apple usage descriptions its screen uses, and the README shows where an app declares its own.
- CI run [48341537548](https://github.com/SuperNSH/permissions/actions/runs/48341537548) passed every Linux, Windows, Android and web job; with GitHub's macOS runners unavailable, the macOS and iOS jobs' commands passed locally on 2026-12-09.

## [0.2.1] - 2026-12-05

- NSH 0.8.1 is now the version this crate is locked and tested against: `Cargo.lock` and CI's `NSH_VERSION` use 0.8.1.
- The manifest keeps `nsh-core = "0.8.0"` as its minimum, so apps built with `nsh-cli` 0.8.0, which writes exact `nsh-core = "=0.8.0"` dependencies, still resolve.
- CI run [47446416266](https://github.com/SuperNSH/permissions/actions/runs/47446416266) was green on every job on 2026-12-05.

## [0.2.0] - 2026-12-05

- Bluetooth permission support on Apple and Android through the platforms' own APIs: CoreBluetooth authorization on Apple, and JNI checks plus the runtime dialog on Android 12+.
- Target-gated dependencies: `objc2-core-bluetooth` on Apple and `jni`/`ndk-context` on Android, so every other host builds unchanged.
- Legacy Android targets: targetSdk 30 and lower, or API 30 and lower, use the install-time `BLUETOOTH`/`BLUETOOTH_ADMIN` pair, and a still-open first dialog is not reported as permanent denial.
- First CI run for the Bluetooth tests: [47423588303](https://github.com/SuperNSH/permissions/actions/runs/47423588303), green on every job on 2026-12-05.

## [0.1.0] - 2026-11-24

- First release on crates.io.

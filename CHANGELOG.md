# Changelog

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

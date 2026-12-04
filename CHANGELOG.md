# Changelog

## [0.2.0] - 2026-12-05

- Bluetooth permission support on Apple and Android through the platforms' own APIs: CoreBluetooth authorization on Apple, and JNI checks plus the runtime dialog on Android 12+.
- Target-gated dependencies: `objc2-core-bluetooth` on Apple and `jni`/`ndk-context` on Android, so every other host builds unchanged.
- Legacy Android targets: targetSdk 30 and lower, or API 30 and lower, use the install-time `BLUETOOTH`/`BLUETOOTH_ADMIN` pair, and a still-open first dialog is not reported as permanent denial.
- First CI run for the Bluetooth tests: [47423588303](https://github.com/SuperNSH/permissions/actions/runs/47423588303), green on every job on 2026-12-05.

## [0.1.0] - 2026-11-24

- First release on crates.io.

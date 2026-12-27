---
title: Platform setup
summary: Declare usage descriptions and manifest permissions for the kinds you use.
---

## Apple

iOS and macOS need a usage description before a prompt can show. Add them under `ios.infoPlist` and `macos.infoPlist` in the app's `nsh.json`. In a bundled app a missing key makes `request` fail with `ERR_PERMISSIONS_BACKEND`. `bluetooth` has no such check, so add its key before you request it.

| Kind | Key |
| --- | --- |
| `camera` | `NSCameraUsageDescription` |
| `microphone` | `NSMicrophoneUsageDescription` |
| `photos` | `NSPhotoLibraryUsageDescription` |
| `photosAddOnly` | `NSPhotoLibraryAddUsageDescription` |
| `speech` | `NSSpeechRecognitionUsageDescription` |
| `contacts` | `NSContactsUsageDescription` |
| `motion` | `NSMotionUsageDescription` |
| `mediaLibrary` | `NSAppleMusicUsageDescription` |
| `appTrackingTransparency` | `NSUserTrackingUsageDescription` |
| `location`, `locationWhenInUse` | `NSLocationWhenInUseUsageDescription` |
| `locationAlways` | `NSLocationAlwaysAndWhenInUseUsageDescription` and `NSLocationWhenInUseUsageDescription` |
| `bluetooth` | `NSBluetoothAlwaysUsageDescription` |
| `calendar` | `NSCalendarsFullAccessUsageDescription`, and `NSCalendarsUsageDescription` for older systems |
| `reminders` | `NSRemindersFullAccessUsageDescription`, and `NSRemindersUsageDescription` for older systems |

The full access keys are for iOS 17, macOS 14 and later.

## Android

Declare each permission under `android.permissions`. A kind the manifest does not declare answers `permanentlyDenied` without a dialog.

```json
{
  "android": {
    "permissions": ["android.permission.CAMERA", "android.permission.RECORD_AUDIO"]
  },
  "ios": {
    "infoPlist": {
      "NSCameraUsageDescription": "Scan documents with the camera.",
      "NSMicrophoneUsageDescription": "Record voice notes."
    }
  }
}
```

The crate does not add any permission or usage description for you.

## Windows

Only `camera`, `microphone` and `location` are supported. If the matching Windows privacy setting is off, the call fails with `ERR_PERMISSIONS_SERVICE_DISABLED`. `openSettings` opens the `ms-settings:` page.

## Web

TSX uses the browser backend when `navigator.permissions` exists. A request can show the browser's camera, microphone, location or notification prompt.

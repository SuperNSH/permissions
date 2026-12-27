---
title: Platform setup
summary: Declare usage descriptions and manifest permissions for the kinds you use.
---

## Apple

iOS and macOS need a usage description before a prompt can show. Add them under `ios.infoPlist` and `macos.infoPlist` in the app's `nsh.json`. In a bundled app a missing key makes `request` fail with `ERR_PERMISSIONS_BACKEND`.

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

On macOS, `motion` is headphone motion (macOS 14 and later). macOS may not ask until headphones that report motion are connected; the request then ends with `ERR_PERMISSIONS_TIMEOUT`.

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

For `locationAlways`, declare a foreground location permission too. The request asks for foreground location first, then background.

## Windows

Only `camera`, `microphone` and `location` are supported. If the matching Windows privacy setting is off, the call fails with `ERR_PERMISSIONS_SERVICE_DISABLED`. `openSettings` opens the `ms-settings:` page.

## Linux

An ordinary app needs no setup. A Flatpak or Snap must declare what it uses, or the kind answers `permanentlyDenied` or `limited`.

| Kind | Flatpak `finish-args` | Snap plug |
| --- | --- | --- |
| `camera` | none, the Camera portal asks | `camera`, or the portal asks |
| `microphone`, `speech` | `--socket=pulseaudio` | `audio-record` |
| `photos`, `photosAddOnly` | `--filesystem=xdg-pictures` | `home` |
| `mediaLibrary` | `--filesystem=xdg-music` and `--filesystem=xdg-videos` | `home` |
| `location`, `locationWhenInUse`, `locationAlways` | none, the portals ask | none |
| `notifications` | none, the portal is used | none |
| `bluetooth` | `--allow=bluetooth`, or `--system-talk-name=org.bluez` | `bluez` |
| `calendar`, `reminders` | `--talk-name=org.gnome.evolution.dataserver.*` | `calendar-service` |
| `contacts` | `--talk-name=org.gnome.evolution.dataserver.*` | `contacts-service` |
| `motion` | `--system-talk-name=net.hadess.SensorProxy` | `iio` |

In a sandbox, `check` for location is `granted` only after a `request` in the same run, because the Location portal cannot be read without asking. `locationAlways` also asks the Background portal with autostart off, which removes a start-at-login entry set through that portal.

An ordinary app gets `granted` except where the system can say no: cameras the user cannot open, GeoClue refusing the app or location being off, and a missing notification service or BlueZ.

## Web

TSX uses the browser backend when `navigator.permissions` exists. A request can show the browser's camera, microphone, location or notification prompt.

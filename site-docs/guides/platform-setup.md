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

An ordinary app needs no setup. It is `granted` except where the system can refuse: cameras the user cannot open, GeoClue refusing the app or location being off, and a missing notification service or BlueZ.

A Flatpak or Snap must declare what it uses, or the kind answers `permanentlyDenied`, or `limited` for files the user can still pick. The portals ask for location, background location and notifications, and for a camera that is not declared.

| Kind | Flatpak `finish-args` | Snap plug |
| --- | --- | --- |
| `camera` | `--device=all`, or none | `camera`, or none |
| `microphone`, `speech` | `--socket=pulseaudio` | `audio-record` |
| `photos`, `photosAddOnly` | `--filesystem=xdg-pictures` | `home` |
| `mediaLibrary` | `--filesystem=xdg-music` and `--filesystem=xdg-videos` | `home` |
| `bluetooth` | `--allow=bluetooth` or `--system-talk-name=org.bluez` | `bluez` |
| `calendar`, `reminders`, `contacts` | `--talk-name=org.gnome.evolution.dataserver.*` | `calendar-service`, `contacts-service` |
| `motion` | `--system-talk-name=net.hadess.SensorProxy` | `iio` |

- In a sandbox, `check` for location is `granted` only after a `request` in the same run, because the Location portal cannot be read without asking.
- `locationAlways` asks the [Background portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Background.html) with autostart off, which removes a start-at-login entry set through that portal.
- `openSettings` needs GNOME (camera, location, microphone, speech, notifications, Bluetooth) or KDE (the same without camera and location).
- There is no screen capture kind: that consent belongs to the capture session ([ScreenCast portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.ScreenCast.html)).

## Web

TSX uses the browser backend when `navigator.permissions` exists. A request can show the browser's camera, microphone, location or notification prompt.

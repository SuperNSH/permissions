---
title: Rust & TSX API
summary: Public exports of nsh-permissions in both languages.
---

## Permission kinds

`camera`, `microphone`, `photos`, `photosAddOnly`, `location`, `locationAlways`, `locationWhenInUse`, `notifications`, `bluetooth`, `speech`, `calendar`, `contacts`, `reminders`, `motion`, `mediaLibrary`, `appTrackingTransparency`. Rust uses the same names as `Permission` variants.

## Rust exports (`nsh_permissions`)

- **Calls:** `Permissions` with `new`, `with_backend`, `with_timeouts`, `check`, `request`, `open_settings`, `cancel`. `Timeouts`.
- **Values:** `Permission`, `Status`, `Platform`, `supports`, `kind_wire_name`, `kind_from_wire`, `status_wire_name`, `status_from_wire`.
- **Errors:** `PermissionsError` (`kind`, `code`, `message`, `status`), `ErrorKind`.
- **Backends and tests:** `PermissionBackend`, `BackendFuture`, `FakeBackend`.
- **TSX bridge:** `NativePermissions`.

## TSX exports (`"nsh-permissions"`)

- **Calls:** `Permissions` with `check`, `request`, `openSettings`, `cancel` and the static `withBackend`. Types: `PermissionsOptions`, `Timeouts`.
- **Values:** types `Permission`, `Status`, `Platform`. Functions `isPermission`, `isStatus`, `supports`, `platformOf`.
- **Errors:** `PermissionsError`, `PermissionsErrorCode`, `asPermissionsError`.
- **Backends:** `PermissionsBackend`, `rustBackend`, `webBackend`, `memoryBackend`. Types: `MemoryAnswer`, `MemoryPermissions`, `MemoryPermissionsConfig`, `WebBackendOptions`, `WebPermissionsService`, `WebPermissionState`, `WebNotificationService`, `WebNotificationAnswer`.

## Subpaths

- `nsh-permissions/rust`: `rustBackend`.
- `nsh-permissions/memory`: `memoryBackend`.

Sources: [tsx/index.ts](https://github.com/SuperNSH/permissions/blob/master/tsx/index.ts) and [src/lib.rs](https://github.com/SuperNSH/permissions/blob/master/src/lib.rs).

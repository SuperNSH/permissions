import { platform as hostPlatform } from "nsh";

export type Permission =
  | "camera"
  | "microphone"
  | "photos"
  | "photosAddOnly"
  | "location"
  | "locationAlways"
  | "locationWhenInUse"
  | "notifications"
  | "bluetooth"
  | "speech"
  | "calendar"
  | "contacts"
  | "reminders"
  | "motion"
  | "mediaLibrary"
  | "appTrackingTransparency";

const KINDS: ReadonlySet<Permission> = new Set<Permission>([
  "camera",
  "microphone",
  "photos",
  "photosAddOnly",
  "location",
  "locationAlways",
  "locationWhenInUse",
  "notifications",
  "bluetooth",
  "speech",
  "calendar",
  "contacts",
  "reminders",
  "motion",
  "mediaLibrary",
  "appTrackingTransparency",
]);

export function isPermission(s: string): s is Permission {
  return KINDS.has(s as Permission);
}

export type Platform = "apple" | "android" | "windows" | "linux" | "web";

const MATRIX: Record<Platform, ReadonlySet<Permission>> = {
  apple: KINDS,
  android: new Set([
    "camera",
    "microphone",
    "photos",
    "location",
    "locationAlways",
    "locationWhenInUse",
    "notifications",
    "bluetooth",
    "speech",
    "calendar",
    "contacts",
    "motion",
    "mediaLibrary",
  ]),
  windows: new Set(["camera", "microphone", "location"]),
  linux: new Set(),
  web: new Set(["camera", "microphone", "location", "notifications", "motion"]),
};

export function supports(platform: Platform, kind: Permission): boolean {
  return MATRIX[platform].has(kind);
}

export function platformOf(hint?: Platform): Platform {
  if (hint !== undefined) return hint;
  const navigator = (globalThis as { navigator?: { permissions?: unknown } }).navigator;
  if (navigator !== undefined && navigator.permissions !== undefined) return "web";
  switch (hostPlatform.os) {
    case "ios":
    case "macos":
      return "apple";
    case "android":
      return "android";
    case "windows":
      return "windows";
    case "web":
      return "web";
    default:
      return "linux";
  }
}

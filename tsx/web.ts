import type { PermissionsBackend } from "./backend";
import { asPermissionsError, PermissionsError } from "./errors";
import { supports, type Permission } from "./permission";
import type { Status } from "./status";

export type WebPermissionState = "granted" | "denied" | "prompt";

export interface WebPermissionsService {
  query(descriptor: { name: string }): Promise<{ state: WebPermissionState }>;
}

export type WebNotificationAnswer = "granted" | "denied" | "default";

export interface WebNotificationService {
  requestPermission(): Promise<WebNotificationAnswer>;
  readonly permission?: WebNotificationAnswer;
}

export interface WebBackendOptions {
  permissions?: WebPermissionsService;
  notification?: WebNotificationService;
}

interface MediaDevicesLike {
  getUserMedia(constraints: { audio?: boolean; video?: boolean }): Promise<{
    getTracks(): Array<{ stop(): void }>;
  }>;
}

interface GeolocationLike {
  getCurrentPosition(ok: () => void, err: (error?: { code?: number }) => void): void;
}

interface DeviceMotionLike {
  requestPermission?: () => Promise<string>;
}

interface WebGlobals {
  navigator?: {
    permissions?: WebPermissionsService;
    mediaDevices?: MediaDevicesLike;
    geolocation?: GeolocationLike;
  };
  Notification?: WebNotificationService;
  DeviceMotionEvent?: DeviceMotionLike;
}

const LOCATION_PERMISSION_DENIED = 1;

const WEB_NAMES: Partial<Record<Permission, string>> = {
  camera: "camera",
  microphone: "microphone",
  location: "geolocation",
  notifications: "notifications",
  motion: "accelerometer",
};

export function webBackend(options: WebBackendOptions = {}): PermissionsBackend {
  return new WebBackend(options);
}

function web(): WebGlobals {
  return globalThis as unknown as WebGlobals;
}

class WebBackend implements PermissionsBackend {
  private readonly options: WebBackendOptions;

  constructor(options: WebBackendOptions) {
    this.options = options;
  }

  async check(kind: Permission): Promise<Status> {
    return checkStatus(await this.state(kind));
  }

  async request(kind: Permission): Promise<Status> {
    const state = await this.state(kind);
    if (state !== "prompt") return checkStatus(state);
    if (kind === "notifications") {
      const notification = this.notification();
      if (notification === null) throw new PermissionsError("ERR_PERMISSIONS_BRIDGE_UNAVAILABLE");
      return notificationStatus(await notification.requestPermission());
    }
    if (kind === "camera" || kind === "microphone") return this.requestMedia(kind);
    if (kind === "location") return this.requestLocation();
    return this.requestMotion();
  }

  async openSettings(kind: Permission): Promise<void> {
    throw new PermissionsError("ERR_PERMISSIONS_UNSUPPORTED_PLATFORM");
  }

  private async requestMedia(kind: "camera" | "microphone"): Promise<Status> {
    const media = web().navigator?.mediaDevices;
    if (media === undefined) throw new PermissionsError("ERR_PERMISSIONS_UNSUPPORTED_PLATFORM");
    try {
      const stream = await media.getUserMedia(kind === "camera" ? { video: true } : { audio: true });
      for (const track of stream.getTracks()) track.stop();
      return "granted";
    } catch (error) {
      const name = (error as { name?: string } | null)?.name;
      if (name === "NotAllowedError" || name === "PermissionDeniedError") return "denied";
      throw new PermissionsError("ERR_PERMISSIONS_BACKEND");
    }
  }

  private requestLocation(): Promise<Status> {
    const geolocation = web().navigator?.geolocation;
    if (geolocation === undefined) {
      return Promise.reject(new PermissionsError("ERR_PERMISSIONS_UNSUPPORTED_PLATFORM"));
    }
    return new Promise<Status>((resolve) => {
      geolocation.getCurrentPosition(
        () => resolve("granted"),
        () => resolve("denied"),
      );
    });
  }

  private async requestMotion(): Promise<Status> {
    const motion = web().DeviceMotionEvent;
    if (motion?.requestPermission === undefined) return "denied";
    try {
      return (await motion.requestPermission()) === "granted" ? "granted" : "denied";
    } catch {
      throw new PermissionsError("ERR_PERMISSIONS_BACKEND");
    }
  }

  private async state(kind: Permission): Promise<WebPermissionState> {
    const name = WEB_NAMES[kind];
    if (name === undefined || !supports("web", kind)) {
      throw new PermissionsError("ERR_PERMISSIONS_UNSUPPORTED_PLATFORM");
    }
    const service = this.service();
    if (service === null) {
      if (kind === "notifications") return this.notificationState();
      const state = fallbackState(kind);
      if (state === null) throw new PermissionsError("ERR_PERMISSIONS_BRIDGE_UNAVAILABLE");
      return state;
    }
    try {
      return (await service.query({ name })).state;
    } catch (error) {
      if (kind === "notifications") return this.notificationState();
      const state = fallbackState(kind);
      if (state === null) throw asPermissionsError(error);
      return state;
    }
  }

  private notificationState(): WebPermissionState {
    const notification = this.notification();
    if (notification?.permission !== undefined) {
      return notification.permission === "default" ? "prompt" : notification.permission;
    }
    throw new PermissionsError("ERR_PERMISSIONS_BRIDGE_UNAVAILABLE");
  }

  private service(): WebPermissionsService | null {
    return this.options.permissions ?? web().navigator?.permissions ?? null;
  }

  private notification(): WebNotificationService | null {
    return this.options.notification ?? web().Notification ?? null;
  }
}

function fallbackState(kind: Permission): WebPermissionState | null {
  if (kind === "camera" || kind === "microphone") {
    return web().navigator?.mediaDevices === undefined ? null : "prompt";
  }
  if (kind === "location") return web().navigator?.geolocation === undefined ? null : "prompt";
  const motion = web().DeviceMotionEvent;
  if (motion === undefined) return null;
  return motion.requestPermission === undefined ? "granted" : "prompt";
}

function checkStatus(state: WebPermissionState): Status {
  return state === "granted" ? "granted" : "denied";
}

function notificationStatus(answer: WebNotificationAnswer): Status {
  return answer === "granted" ? "granted" : "denied";
}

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
    if (kind === "camera" || kind === "microphone") {
      const media = (
        globalThis as {
          navigator?: {
            mediaDevices?: {
              getUserMedia(constraints: { audio?: boolean; video?: boolean }): Promise<{
                getTracks(): Array<{ stop(): void }>;
              }>;
            };
          };
        }
      ).navigator?.mediaDevices;
      if (media === undefined) return "denied";
      try {
        const stream = await media.getUserMedia(kind === "camera" ? { video: true } : { audio: true });
        for (const track of stream.getTracks()) track.stop();
        return "granted";
      } catch {
        return "denied";
      }
    }
    if (kind === "location") {
      const geo = (
        globalThis as {
          navigator?: {
            geolocation?: {
              getCurrentPosition(ok: () => void, err: () => void): void;
            };
          };
        }
      ).navigator?.geolocation;
      if (geo === undefined) return "denied";
      return new Promise<Status>((resolve) => {
        geo.getCurrentPosition(
          () => resolve("granted"),
          () => resolve("denied"),
        );
      });
    }
    return "denied";
  }

  async openSettings(kind: Permission): Promise<void> {
    throw new PermissionsError("ERR_PERMISSIONS_UNSUPPORTED_PLATFORM");
  }

  private async state(kind: Permission): Promise<WebPermissionState> {
    const name = WEB_NAMES[kind];
    if (name === undefined || !supports("web", kind)) {
      throw new PermissionsError("ERR_PERMISSIONS_UNSUPPORTED_PLATFORM");
    }
    const service = this.service();
    if (service === null) {
      if (kind !== "notifications") throw new PermissionsError("ERR_PERMISSIONS_BRIDGE_UNAVAILABLE");
      return this.notificationState();
    }
    try {
      return (await service.query({ name })).state;
    } catch (error) {
      if (kind !== "notifications") throw asPermissionsError(error);
    }
    return this.notificationState();
  }

  private notificationState(): WebPermissionState {
    const notification = this.notification();
    if (notification?.permission !== undefined) {
      return notification.permission === "default" ? "prompt" : notification.permission;
    }
    throw new PermissionsError("ERR_PERMISSIONS_BRIDGE_UNAVAILABLE");
  }

  private service(): WebPermissionsService | null {
    return this.options.permissions ?? (globalThis as { navigator?: { permissions?: WebPermissionsService } }).navigator?.permissions ?? null;
  }

  private notification(): WebNotificationService | null {
    return this.options.notification ?? (globalThis as { Notification?: WebNotificationService }).Notification ?? null;
  }
}

function checkStatus(state: WebPermissionState): Status {
  return state === "granted" ? "granted" : "denied";
}

function notificationStatus(answer: WebNotificationAnswer): Status {
  return answer === "granted" ? "granted" : "denied";
}

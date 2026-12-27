import { expect, test } from "nsh/test";
import {
  webBackend,
  type Permission,
  type WebBackendOptions,
  type WebNotificationAnswer,
  type WebPermissionState,
} from "nsh-permissions";

function permissionsService(state: WebPermissionState): { service: WebBackendOptions["permissions"]; names: () => string[] } {
  const names: string[] = [];
  return {
    service: {
      query: async (descriptor: { name: string }) => {
        names.push(descriptor.name);
        return { state };
      },
    },
    names: () => names,
  };
}

function notificationService(answer: WebNotificationAnswer): { service: WebBackendOptions["notification"]; prompts: () => number } {
  let prompts = 0;
  return {
    service: {
      requestPermission: async () => {
        prompts += 1;
        return answer;
      },
    },
    prompts: () => prompts,
  };
}

test("web_unsupported_kinds_are_coded", async () => {
  const backend = webBackend({
    permissions: permissionsService("granted").service,
    notification: notificationService("granted").service,
  });
  const unsupported: Permission[] = [
    "photos",
    "photosAddOnly",
    "locationAlways",
    "locationWhenInUse",
    "bluetooth",
    "speech",
    "calendar",
    "contacts",
    "reminders",
    "mediaLibrary",
    "appTrackingTransparency",
  ];
  for (const kind of unsupported) {
    await expect(backend.check(kind)).rejects.toMatchObject({ code: "ERR_PERMISSIONS_UNSUPPORTED_PLATFORM" });
    await expect(backend.request(kind)).rejects.toMatchObject({ code: "ERR_PERMISSIONS_UNSUPPORTED_PLATFORM" });
  }
  await expect(backend.openSettings("camera")).rejects.toMatchObject({ code: "ERR_PERMISSIONS_UNSUPPORTED_PLATFORM" });
});

test("web_notification_dismissed_is_denied", async () => {
  const permissions = permissionsService("prompt");
  const notification = notificationService("default");
  const backend = webBackend({ permissions: permissions.service, notification: notification.service });
  expect(await backend.request("notifications")).toBe("denied");
  expect(notification.prompts()).toBe(1);
  const granted = webBackend({
    permissions: permissionsService("prompt").service,
    notification: notificationService("granted").service,
  });
  expect(await granted.request("notifications")).toBe("granted");
});

test("check maps the query states, and a decided kind is never re-prompted", async () => {
  for (const state of ["granted", "denied", "prompt"] as WebPermissionState[]) {
    const permissions = permissionsService(state);
    const notification = notificationService("granted");
    const backend = webBackend({ permissions: permissions.service, notification: notification.service });
    let asked = 0;
    const mediaDevices = {
      getUserMedia: async () => {
        asked += 1;
        throw Object.assign(new Error("refused"), { name: "NotAllowedError" });
      },
    };
    await withGlobals({ navigator: { mediaDevices } }, async () => {
      expect(await backend.check("camera")).toBe(state === "granted" ? "granted" : "denied");
      expect(await backend.request("camera")).toBe(state === "granted" ? "granted" : "denied");
    });
    expect(asked).toBe(state === "prompt" ? 1 : 0);
    expect(notification.prompts()).toBe(0);
  }
});

test("the web names reach the Permissions API, and a refused query keeps its code", async () => {
  const permissions = permissionsService("granted");
  const backend = webBackend({ permissions: permissions.service });
  await backend.check("location");
  await backend.check("motion");
  expect(permissions.names()).toEqual(["geolocation", "accelerometer"]);
  const broken = webBackend({
    permissions: {
      query: async () => {
        throw new Error("unsupported");
      },
    },
  });
  await expect(broken.check("camera")).rejects.toMatchObject({ code: "ERR_PERMISSIONS_BACKEND" });
});

test("notifications fall back to Notification's own answer when the query refuses", async () => {
  const backend = webBackend({
    permissions: {
      query: async () => {
        throw new Error("no notifications query");
      },
    },
    notification: { requestPermission: async () => "granted", permission: "denied" },
  });
  expect(await backend.check("notifications")).toBe("denied");
});

test("with no seams and no globals, every call reports the missing bridge", async () => {
  const backend = webBackend();
  await expect(backend.check("camera")).rejects.toMatchObject({ code: "ERR_PERMISSIONS_BRIDGE_UNAVAILABLE" });
  await expect(backend.request("notifications")).rejects.toMatchObject({ code: "ERR_PERMISSIONS_BRIDGE_UNAVAILABLE" });
});

async function withGlobals(globals: Record<string, unknown>, run: () => Promise<void>): Promise<void> {
  const target = globalThis as unknown as Record<string, unknown>;
  const before = Object.keys(globals).map((key) => [key, target[key]] as const);
  Object.assign(target, globals);
  try {
    await run();
  } finally {
    for (const [key, value] of before) {
      if (value === undefined) delete target[key];
      else target[key] = value;
    }
  }
}

function failing(name: string) {
  return {
    getUserMedia: async () => {
      throw Object.assign(new Error(name), { name });
    },
  };
}

test("a refused query falls back to the browser's own API", async () => {
  const refusing = {
    query: async () => {
      throw new TypeError("not a queryable name");
    },
  };
  let asked = 0;
  await withGlobals(
    {
      DeviceMotionEvent: {
        requestPermission: async () => {
          asked += 1;
          return "granted";
        },
      },
    },
    async () => {
      const backend = webBackend({ permissions: refusing });
      expect(await backend.check("motion")).toBe("denied");
      expect(asked).toBe(0);
      expect(await backend.request("motion")).toBe("granted");
      expect(asked).toBe(1);
    },
  );
  await withGlobals({ DeviceMotionEvent: {} }, async () => {
    expect(await webBackend({ permissions: refusing }).check("motion")).toBe("granted");
  });
});

test("only a refusal is denied when media is asked for", async () => {
  const permissions = permissionsService("prompt").service;
  await withGlobals({ navigator: { mediaDevices: failing("NotAllowedError") } }, async () => {
    expect(await webBackend({ permissions }).request("camera")).toBe("denied");
  });
  await withGlobals({ navigator: { mediaDevices: failing("NotFoundError") } }, async () => {
    await expect(webBackend({ permissions }).request("microphone")).rejects.toMatchObject({
      code: "ERR_PERMISSIONS_BACKEND",
    });
  });
});

test("a request the browser has no API for is unsupported, not denied", async () => {
  const permissions = permissionsService("prompt").service;
  await withGlobals({ navigator: {} }, async () => {
    for (const kind of ["camera", "location"] as Permission[]) {
      await expect(webBackend({ permissions }).request(kind)).rejects.toMatchObject({
        code: "ERR_PERMISSIONS_UNSUPPORTED_PLATFORM",
      });
    }
  });
});

test("a notification seam alone never answers another kind", async () => {
  const backend = webBackend({
    notification: { requestPermission: async () => "granted", permission: "granted" },
  });
  for (const kind of ["camera", "microphone", "location", "motion"] as Permission[]) {
    await expect(backend.check(kind)).rejects.toMatchObject({ code: "ERR_PERMISSIONS_BRIDGE_UNAVAILABLE" });
    await expect(backend.request(kind)).rejects.toMatchObject({ code: "ERR_PERMISSIONS_BRIDGE_UNAVAILABLE" });
  }
  expect(await backend.check("notifications")).toBe("granted");
});

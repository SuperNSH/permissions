import type { PermissionsBackend } from "./backend";
import { asPermissionsError, PermissionsError } from "./errors";
import { isPermission, type Permission } from "./permission";
import { rustBackend } from "./rust";
import type { Status } from "./status";
import { webBackend } from "./web";

export interface Timeouts {
  request: number;
  query: number;
}

const DEFAULT_TIMEOUTS: Timeouts = { request: 30_000, query: 10_000 };

export interface PermissionsOptions {
  backend?: PermissionsBackend;
  timeouts?: Partial<Timeouts>;
}

type Outcome = { ok: true; value: Status | void } | { ok: false; error: PermissionsError };
type Gate = (outcome: Outcome) => void;

const sharedGates = new Map<Permission, Gate>();

export class Permissions {
  private readonly backend: PermissionsBackend;
  private readonly timeouts: Timeouts;
  private running: Map<Permission, Gate>;

  constructor(options: PermissionsOptions = {}) {
    this.backend = options.backend ?? defaultBackend();
    this.timeouts = { ...DEFAULT_TIMEOUTS, ...options.timeouts };
    this.running = sharedGates;
  }

  static withBackend(backend: PermissionsBackend, timeouts?: Partial<Timeouts>): Permissions {
    const permissions = new Permissions({ backend, timeouts });
    permissions.running = new Map();
    return permissions;
  }

  check(kind: Permission): Promise<Status> {
    if (!isPermission(kind)) return Promise.reject(new PermissionsError("ERR_PERMISSIONS_INVALID_ARGUMENT"));
    return this.run(kind, this.timeouts.query, () => this.backend.check(kind)) as Promise<Status>;
  }

  request(kind: Permission): Promise<Status> {
    if (!isPermission(kind)) return Promise.reject(new PermissionsError("ERR_PERMISSIONS_INVALID_ARGUMENT"));
    if (this.running.has(kind)) return Promise.reject(new PermissionsError("ERR_PERMISSIONS_IN_PROGRESS"));
    return this.run(kind, this.timeouts.request, () => this.backend.request(kind), true) as Promise<Status>;
  }

  openSettings(kind: Permission): Promise<void> {
    if (!isPermission(kind)) return Promise.reject(new PermissionsError("ERR_PERMISSIONS_INVALID_ARGUMENT"));
    return this.run(kind, this.timeouts.query, () => this.backend.openSettings(kind)) as Promise<void>;
  }

  cancel(kind: Permission): boolean {
    const settle = this.running.get(kind);
    if (settle === undefined) return false;
    this.running.delete(kind);
    settle({ ok: false, error: new PermissionsError("ERR_PERMISSIONS_CANCELLED") });
    return true;
  }

  private run(
    kind: Permission,
    deadline: number,
    operation: () => Promise<Status> | Promise<void>,
    track = false,
  ): Promise<Status | void> {
    return new Promise((resolve, reject) => {
      let signal: AbortSignal;
      try {
        signal = AbortSignal.timeout(deadline);
      } catch {
        reject(new PermissionsError("ERR_PERMISSIONS_INVALID_ARGUMENT"));
        return;
      }
      let settled = false;
      const settle = (outcome: Outcome) => {
        if (settled) return;
        settled = true;
        if (this.running.get(kind) === settle) this.running.delete(kind);
        if (outcome.ok) resolve(outcome.value);
        else reject(outcome.error);
      };
      if (track) this.running.set(kind, settle);
      signal.addEventListener("abort", () => settle({ ok: false, error: new PermissionsError("ERR_PERMISSIONS_TIMEOUT") }));
      let call: Promise<Status | void>;
      try {
        call = operation();
      } catch (error) {
        call = Promise.reject(error);
      }
      call.then(
        (value) => settle({ ok: true, value }),
        (error: unknown) => settle({ ok: false, error: asPermissionsError(error) }),
      );
    });
  }
}

function defaultBackend(): PermissionsBackend {
  const navigator = (globalThis as { navigator?: { permissions?: unknown } }).navigator;
  return navigator !== undefined && navigator.permissions !== undefined ? webBackend() : rustBackend();
}

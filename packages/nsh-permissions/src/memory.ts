import type { PermissionsBackend } from "./backend";
import { type PermissionsErrorCode, PermissionsError } from "./errors";
import type { Permission } from "./permission";
import { isStatus, type Status } from "./status";

export type MemoryAnswer = Status | PermissionsErrorCode;

export interface MemoryPermissionsConfig {
  check?: Partial<Record<Permission, MemoryAnswer>>;
  request?: Partial<Record<Permission, MemoryAnswer[]>>;
  openSettings?: Partial<Record<Permission, PermissionsErrorCode>>;
}

export interface MemoryPermissions extends PermissionsBackend {
  setCheck(kind: Permission, answer: MemoryAnswer): void;
  setRequestAnswer(kind: Permission, answer: MemoryAnswer): void;
  setOpenSettings(kind: Permission, code?: PermissionsErrorCode): void;
  holdRequestsForTheTest(): void;
  answerRequestsAtOnce(): void;
  neverAnswerRequests(): void;
  answerRequestsTwice(): void;
  failNextRequest(code: PermissionsErrorCode): void;
  requestPending(kind: Permission): boolean;
  finishRequest(kind: Permission, answer: MemoryAnswer): boolean;
  requestsStarted(): number;
}

type RequestMode = "answers" | "never" | "twice" | "manual";

export function memoryBackend(config: MemoryPermissionsConfig = {}): MemoryPermissions {
  let mode: RequestMode = "answers";
  let failNext: PermissionsErrorCode | null = null;
  const checks: Partial<Record<Permission, MemoryAnswer>> = { ...config.check };
  const settings: Partial<Record<Permission, PermissionsErrorCode>> = { ...config.openSettings };
  const queues: Partial<Record<Permission, MemoryAnswer[]>> = {};
  const last: Partial<Record<Permission, MemoryAnswer>> = {};
  const waiting: Partial<Record<Permission, (answer: MemoryAnswer) => void>> = {};
  let started = 0;

  for (const kind of Object.keys(config.request ?? {}) as Permission[]) {
    queues[kind] = [...(config.request?.[kind] ?? [])];
  }

  const deliver = (
    resolve: (status: Status) => void,
    reject: (error: PermissionsError) => void,
    answer: MemoryAnswer,
  ) => {
    if (isStatus(answer)) resolve(answer);
    else reject(new PermissionsError(answer));
  };

  const nextAnswer = (kind: Permission): MemoryAnswer => {
    const queue = queues[kind];
    if (queue !== undefined && queue.length > 0) {
      const answer = queue.shift() as MemoryAnswer;
      last[kind] = answer;
      return answer;
    }
    return last[kind] ?? "granted";
  };

  return {
    check: (kind) =>
      new Promise<Status>((resolve, reject) => {
        deliver(resolve, reject, checks[kind] ?? "granted");
      }),
    request: (kind) =>
      new Promise<Status>((resolve, reject) => {
        if (failNext !== null) {
          const code = failNext;
          failNext = null;
          reject(new PermissionsError(code));
          return;
        }
        started += 1;
        const answer = nextAnswer(kind);
        if (mode === "never") return;
        if (mode === "twice") {
          deliver(resolve, reject, answer);
          deliver(resolve, reject, answer);
          return;
        }
        if (mode === "manual") {
          waiting[kind] = (finish) => deliver(resolve, reject, finish);
          return;
        }
        deliver(resolve, reject, answer);
      }),
    openSettings: (kind) =>
      new Promise<void>((resolve, reject) => {
        const code = settings[kind];
        if (code !== undefined) reject(new PermissionsError(code));
        else resolve();
      }),
    setCheck: (kind, answer) => {
      checks[kind] = answer;
    },
    setRequestAnswer: (kind, answer) => {
      const queue = queues[kind] ?? [];
      queue.push(answer);
      queues[kind] = queue;
    },
    setOpenSettings: (kind, code) => {
      if (code === undefined) delete settings[kind];
      else settings[kind] = code;
    },
    holdRequestsForTheTest: () => {
      mode = "manual";
    },
    answerRequestsAtOnce: () => {
      mode = "answers";
    },
    neverAnswerRequests: () => {
      mode = "never";
    },
    answerRequestsTwice: () => {
      mode = "twice";
    },
    failNextRequest: (code) => {
      failNext = code;
    },
    requestPending: (kind) => waiting[kind] !== undefined,
    finishRequest: (kind, answer) => {
      const done = waiting[kind];
      delete waiting[kind];
      done?.(answer);
      return done !== undefined;
    },
    requestsStarted: () => started,
  };
}

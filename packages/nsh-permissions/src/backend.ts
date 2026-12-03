import type { Permission } from "./permission";
import type { Status } from "./status";

export interface PermissionsBackend {
  check(kind: Permission): Promise<Status>;
  request(kind: Permission): Promise<Status>;
  openSettings(kind: Permission): Promise<void>;
}

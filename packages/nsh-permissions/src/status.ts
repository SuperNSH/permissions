export type Status = "granted" | "denied" | "permanentlyDenied" | "limited" | "restricted";

const STATUSES: ReadonlySet<string> = new Set([
  "granted",
  "denied",
  "permanentlyDenied",
  "limited",
  "restricted",
]);

export function isStatus(s: string): s is Status {
  return STATUSES.has(s);
}

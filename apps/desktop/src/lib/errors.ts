import type { CmdError, ErrorKind } from "./types";

/**
 * A failed command, as thrown to callers. `String(e)` and `${e}` give the
 * message alone, as the plain string errors before it did.
 */
export class CloveError extends Error {
  readonly kind: ErrorKind | null;
  readonly users: string[];

  constructor(e: CmdError) {
    super(e.message);
    this.name = "CloveError";
    this.kind = e.kind;
    this.users = e.users ?? [];
  }

  override toString() {
    return this.message;
  }
}

/** The backend's error shape, from whatever a command or op threw. */
export function toCmdError(e: unknown): CmdError {
  if (e instanceof CloveError) return { kind: e.kind, message: e.message, users: e.users };
  if (e && typeof e === "object" && "message" in e && typeof e.message === "string") {
    const kind = "kind" in e && (e.kind === "busy" || e.kind === "in_use" || e.kind === "cancelled") ? e.kind : null;
    const users = "users" in e && Array.isArray(e.users) ? e.users.map(String) : [];
    return { kind, message: e.message, users };
  }
  return { kind: null, message: String(e) };
}

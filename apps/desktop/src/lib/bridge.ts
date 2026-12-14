// One door to the backend. Inside Tauri it calls the Rust commands; in a
// plain browser (dev, screenshots, a future landing page) it loads the mock.
// clove's own commands go through `call`, to this computer's clove or to the
// active machine's over ssh; the app's own (windows, apps, the clipboard)
// stay here, and the ones that open something get the machine to reach.

import type { ArgsParam, Command, CommandResult } from "./commands";
import { CloveError, toCmdError } from "./errors";
import { activeMachine } from "./machine";

/** Commands this app answers itself, whatever machine it shows. */
const APP_COMMANDS = new Set<string>([
  "installed_apps",
  "app_icon",
  "open_in",
  "open_url",
  "copy_text",
  "resolve_in_terminal",
  "edit_config",
  "resume_session",
  "machines",
  "machine_save",
  "machine_remove",
  "machine_connect",
  "machine_install",
  "set_active_machine",
  "upgrade_status",
  "check_upgrade",
  "clear_upgrade_error",
  "upgrade_cli",
  "start_upgrade",
  "restart_app",
  "open_release",
  "open_main",
  "hide_popover",
  "quit",
]);

/** App commands that open something on the machine shown. */
const MACHINE_AWARE = new Set<string>(["open_in", "resolve_in_terminal", "edit_config", "resume_session"]);

type Unlisten = () => void;
type Backend = {
  invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T>;
  listen<T>(event: string, cb: (payload: T) => void): Promise<Unlisten>;
};

export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

let backend: Promise<Backend> | undefined;

function load(): Promise<Backend> {
  backend ??= isTauri
    ? Promise.all([import("@tauri-apps/api/core"), import("@tauri-apps/api/event")]).then(([core, event]) => ({
        invoke: (cmd, args) => {
          const machine = activeMachine();
          if (!APP_COMMANDS.has(cmd)) return core.invoke("call", { machine, cmd, args: args ?? {} });
          return core.invoke(cmd, MACHINE_AWARE.has(cmd) ? { ...args, machine } : args);
        },
        listen: (name, cb) => event.listen(name, (e) => cb(e.payload as never)),
      }))
    : import("@/mock/backend").then((m) => m.mockBackend);
  return backend;
}

/** Rejects with a {@link CloveError}: commands fail with a `CmdError` object. */
export async function invoke<K extends Command>(cmd: K, ...[args]: ArgsParam<K>): Promise<CommandResult<K>> {
  return (await load()).invoke<CommandResult<K>>(cmd, args).catch((e: unknown) => {
    throw e instanceof CloveError ? e : new CloveError(toCmdError(e));
  });
}

/** A clove command on a given machine, whichever one the app shows. */
export async function invokeOn<K extends Command>(
  machine: string | null,
  cmd: K,
  ...[args]: ArgsParam<K>
): Promise<CommandResult<K>> {
  if (!isTauri) return invoke(cmd, ...([args] as ArgsParam<K>));
  const core = await import("@tauri-apps/api/core");
  return core.invoke<CommandResult<K>>("call", { machine, cmd, args: args ?? {} }).catch((e: unknown) => {
    throw new CloveError(toCmdError(e));
  });
}

export async function listen<T>(event: string, cb: (payload: T) => void): Promise<Unlisten> {
  return (await load()).listen<T>(event, cb);
}

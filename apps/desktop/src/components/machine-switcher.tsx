import { useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import {
  Bot,
  Box,
  Briefcase,
  Building2,
  Cloud,
  Container,
  Cpu,
  Database,
  Flame,
  FlaskConical,
  Gamepad2,
  Globe,
  HardDrive,
  House,
  Laptop,
  Leaf,
  Loader,
  type LucideIcon,
  Monitor,
  MoreHorizontal,
  Mountain,
  Pencil,
  Plus,
  Rocket,
  Router,
  Satellite,
  Server,
  Terminal,
  Trash2,
  Zap,
} from "lucide-react";
import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { api } from "@/lib/api";
import { invokeOn } from "@/lib/bridge";
import { PALETTE } from "@/lib/groups";
import { setActiveMachine, useMachine } from "@/lib/machine";
import { keys } from "@/lib/queries";
import { toast } from "@/lib/toast";
import type { Hello, Machine } from "@/lib/types";
import { cn } from "@/lib/utils";
import { Fade, Item } from "./sidebar";

const HERE = navigator.userAgent.includes("Mac") ? "This Mac" : "This computer";

export const MACHINE_ICONS: Record<string, LucideIcon> = {
  server: Server,
  laptop: Laptop,
  desktop: Monitor,
  cloud: Cloud,
  home: House,
  database: Database,
  disk: HardDrive,
  cpu: Cpu,
  container: Container,
  terminal: Terminal,
  router: Router,
  globe: Globe,
  box: Box,
  rocket: Rocket,
  zap: Zap,
  flame: Flame,
  leaf: Leaf,
  mountain: Mountain,
  satellite: Satellite,
  bot: Bot,
  lab: FlaskConical,
  game: Gamepad2,
  office: Building2,
  work: Briefcase,
};

/** Tile colours, from the app's palette: mid-tones that read in both themes. */
export const MACHINE_COLORS = PALETTE;

export function machineIcon(m: Pick<Machine, "icon"> | null): LucideIcon {
  if (!m) return Laptop;
  return MACHINE_ICONS[m.icon ?? ""] ?? Server;
}

export function machineColor(m: Pick<Machine, "color"> | null): string {
  return MACHINE_COLORS[m?.color ?? ""] ?? MACHINE_COLORS.bottle;
}

/**
 * The sidebar's Machines section: this computer and the ones from
 * `clove machines`, reached over ssh. Picking one connects first, so a dead
 * machine stays unpicked with ssh's own error; the rest of the app then
 * shows that machine's repos.
 */
export function MachinesSection({ compact }: { compact: boolean }) {
  const machine = useMachine();
  const [machines, setMachines] = useState<Machine[]>([]);
  const [hellos, setHellos] = useState<Record<string, Hello>>({});
  const [connecting, setConnecting] = useState<string | null>(null);
  const [editing, setEditing] = useState<Machine | "new" | null>(null);
  const qc = useQueryClient();
  const navigate = useNavigate();

  useEffect(() => {
    void api
      .machines()
      .then(setMachines)
      .catch(() => undefined);
  }, []);

  // Tell the backend which machine's events to pass on; on start too.
  useEffect(() => {
    void api.setActiveMachine(machine).catch(() => undefined);
    if (machine)
      void api
        .connectMachine(machine)
        .then((h) => setHellos((x) => ({ ...x, [machine]: h })))
        .catch(() => undefined);
  }, [machine]);

  const pick = async (name: string | null) => {
    if (name === machine) return;
    if (name) {
      setConnecting(name);
      try {
        const h = await api.connectMachine(name);
        setHellos((x) => ({ ...x, [name]: h }));
      } catch (e) {
        toast.error(`Couldn't reach ${name}`, { description: e instanceof Error ? e.message : String(e) });
        return;
      } finally {
        setConnecting(null);
      }
    }
    // Its repo list first, so the view switches in one step instead of
    // emptying while the other machine answers.
    const list = await invokeOn(name, "repo_list").catch(() => undefined);
    setActiveMachine(name);
    if (list) qc.setQueryData(keys.repoList, list);
    if (list?.[0]) void navigate({ to: "/repo/$repoId", params: { repoId: list[0].id } });
    else void navigate({ to: "/" });
  };

  const remove = async (name: string) => {
    setMachines(await api.removeMachine(name));
    if (machine === name) await pick(null);
  };

  return (
    <div className="mb-3">
      <div
        className="group/section flex items-center justify-between overflow-hidden pr-4 pl-4 transition-[height] duration-200 ease-out"
        style={{ height: compact ? 8 : 24 }}
      >
        <Fade compact={compact} className="text-[11.5px] font-medium text-muted-foreground">
          Machines
        </Fade>
        <button
          type="button"
          aria-label="Add machine"
          tabIndex={compact ? -1 : 0}
          onClick={() => setEditing("new")}
          className={cn(
            "rounded p-0.5 text-muted-foreground opacity-0 transition-opacity hover:bg-foreground/5 hover:text-foreground",
            !compact && "group-hover/section:opacity-100",
          )}
        >
          <Plus className="size-3.5" />
        </button>
      </div>
      <div className="flex flex-col transition-[gap] duration-200 ease-out" style={{ gap: compact ? 4 : 1 }}>
        <Item
          compact={compact}
          active={machine === null}
          onClick={() => void pick(null)}
          icon={<MachineTile Icon={Laptop} />}
          big
          label={HERE}
          tip={HERE}
        />
        {machines.map((m) => {
          const active = machine === m.name;
          const h = hellos[m.name];
          return (
            <div key={m.name} className="group/m relative">
              <Item
                compact={compact}
                active={active}
                onClick={() => void pick(m.name)}
                icon={<MachineTile Icon={machineIcon(m)} color={machineColor(m)} />}
                big
                spinning={connecting === m.name}
                label={m.name}
                tip={`${m.name} · ssh ${m.ssh}${h ? ` · ${h.os}, clove ${h.version}` : ""}`}
                right={
                  connecting === m.name ? (
                    <Loader className="size-3 animate-spin text-bottle" />
                  ) : (
                    <span className="text-[11px] text-faint group-hover/m:invisible">{h?.os ?? ""}</span>
                  )
                }
              />
              {!compact && (
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <button
                      type="button"
                      aria-label={`${m.name} options`}
                      className="absolute top-1/2 right-4 hidden -translate-y-1/2 rounded p-0.5 text-muted-foreground group-hover/m:block hover:bg-foreground/5 hover:text-foreground data-[state=open]:block"
                    >
                      <MoreHorizontal className="size-3.5" />
                    </button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="start" side="right" className="w-44">
                    <DropdownMenuItem onSelect={() => setEditing(m)}>
                      <Pencil className="size-3.5" />
                      Edit…
                    </DropdownMenuItem>
                    <DropdownMenuItem onSelect={() => void remove(m.name)} className="text-destructive">
                      <Trash2 className="size-3.5" />
                      Remove
                    </DropdownMenuItem>
                  </DropdownMenuContent>
                </DropdownMenu>
              )}
            </div>
          );
        })}
        <Item
          compact={compact}
          onClick={() => setEditing("new")}
          muted
          big
          icon={
            <span className="flex size-[18px] items-center justify-center rounded-[5px] border border-dashed border-foreground/20">
              <Plus className="!size-3" />
            </span>
          }
          label="Add machine…"
          tip="Add machine…"
        />
      </div>
      <MachineDialog
        editing={editing}
        onClose={() => {
          setEditing(null);
          // A machine is saved before its connection test: list it even if that failed.
          void api
            .machines()
            .then(setMachines)
            .catch(() => undefined);
        }}
        onSaved={(list, saved, previous) => {
          setMachines(list);
          void qc.invalidateQueries({ queryKey: ["machine-list"] });
          setEditing(null);
          // A renamed machine that was showing keeps showing.
          if (previous && previous === machine && saved !== previous) setActiveMachine(saved);
          else if (!previous) void pick(saved);
        }}
      />
    </div>
  );
}

/** Like a repo's tile: the colour filled, the icon white. */
function MachineTile({ Icon, color }: { Icon: LucideIcon; color?: string }) {
  return (
    <span
      className={cn(
        "flex size-[18px] items-center justify-center rounded-[5px]",
        color ? "[&_svg]:!text-white" : "bg-foreground/[0.08]",
      )}
      style={color ? { backgroundColor: color } : undefined}
    >
      <Icon className="!size-3" />
    </span>
  );
}

/** Add a machine, or edit one: name, ssh destination, clove's path, icon. */
function MachineDialog({
  editing,
  onClose,
  onSaved,
}: {
  editing: Machine | "new" | null;
  onClose: () => void;
  onSaved: (list: Machine[], name: string, previous: string | null) => void;
}) {
  const open = editing !== null;
  const existing = editing && editing !== "new" ? editing : null;
  const [name, setName] = useState("");
  const [ssh, setSsh] = useState("");
  const [clove, setClove] = useState("");
  const [icon, setIcon] = useState("server");
  const [color, setColor] = useState("bottle");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [installing, setInstalling] = useState(false);
  useEffect(() => {
    if (!open) return;
    setName(existing?.name ?? "");
    setSsh(existing?.ssh ?? "");
    setClove(existing?.clove ?? "");
    setIcon(existing?.icon ?? "server");
    setColor(existing?.color ?? "bottle");
    setError(null);
  }, [open, existing]);

  // ssh worked but clove isn't there. Too old to serve the app has its own message.
  const missing = !!error && ["command not found", "not found: clove", "No such file"].some((s) => error.includes(s));

  const install = async () => {
    const n = name.trim() || ssh.trim();
    setInstalling(true);
    setError(null);
    try {
      const list = await api.installClove(n);
      // The install saved where it put clove; show it, so a later save keeps it.
      setClove(list.find((m) => m.name === n)?.clove ?? "");
      await api.connectMachine(n);
      toast.success(`Installed clove on ${n}`);
      onSaved(list, n, existing?.name ?? null);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setInstalling(false);
    }
  };

  const submit = async () => {
    const n = name.trim() || ssh.trim();
    setBusy(true);
    setError(null);
    try {
      const list = await api.saveMachine(existing?.name ?? null, {
        name: n,
        ssh: ssh.trim(),
        clove: clove.trim() || null,
        icon,
        color,
      });
      // Check it answers, so a typo shows now. It's saved either way.
      try {
        await api.connectMachine(n);
      } catch (e) {
        setError(e instanceof Error ? e.message : String(e));
        return;
      }
      onSaved(list, n, existing?.name ?? null);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={(o) => !o && onClose()}>
      <DialogContent width="md" className="gap-4">
        <DialogHeader>
          <DialogTitle className="text-[15px]">{existing ? `Edit ${existing.name}` : "Add a machine"}</DialogTitle>
          <DialogDescription className="text-[13px] leading-relaxed">
            The app runs clove there over ssh (
            <code className="font-mono text-[12px]">ssh &lt;destination&gt; clove serve --stdio</code>). It needs clove
            installed there and a key ssh can use without a prompt.
          </DialogDescription>
        </DialogHeader>
        <form
          className="flex flex-col gap-3"
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
        >
          <label className="flex flex-col gap-1 text-[12px] text-muted-foreground">
            SSH destination
            <Input
              autoFocus={!existing}
              value={ssh}
              onChange={(e) => setSsh(e.target.value)}
              placeholder="beelink or me@192.168.1.20"
              className="font-mono text-[13px]"
            />
          </label>
          <div className="flex gap-3">
            <label className="flex flex-1 flex-col gap-1 text-[12px] text-muted-foreground">
              Name
              <Input value={name} onChange={(e) => setName(e.target.value)} placeholder={ssh.trim() || "homelab"} />
            </label>
            <label className="flex flex-1 flex-col gap-1 text-[12px] text-muted-foreground">
              clove there (optional)
              <Input
                value={clove}
                onChange={(e) => setClove(e.target.value)}
                placeholder="clove"
                className="font-mono text-[13px]"
              />
            </label>
          </div>
          <div className="flex flex-col gap-1.5 text-[12px] text-muted-foreground">
            <span className="flex items-center gap-2">
              Icon and colour
              <MachineTile Icon={MACHINE_ICONS[icon] ?? Server} color={MACHINE_COLORS[color]} />
            </span>
            <div className="flex flex-wrap gap-1.5">
              {Object.entries(MACHINE_COLORS).map(([id, hex]) => (
                <button
                  key={id}
                  type="button"
                  aria-pressed={color === id}
                  aria-label={id}
                  title={id}
                  onClick={() => setColor(id)}
                  className={cn(
                    "size-6 rounded-full ring-offset-2 ring-offset-background",
                    color === id && "ring-2 ring-foreground/60",
                  )}
                  style={{ backgroundColor: hex }}
                />
              ))}
            </div>
            <div className="grid grid-cols-12 gap-1">
              {Object.entries(MACHINE_ICONS).map(([id, Icon]) => (
                <button
                  key={id}
                  type="button"
                  aria-pressed={icon === id}
                  aria-label={id}
                  title={id}
                  onClick={() => setIcon(id)}
                  className={cn(
                    "flex aspect-square items-center justify-center rounded-md border text-muted-foreground hover:bg-foreground/5",
                    icon === id && "border-transparent text-white",
                  )}
                  style={icon === id ? { backgroundColor: MACHINE_COLORS[color] } : undefined}
                >
                  <Icon className="size-4" />
                </button>
              ))}
            </div>
          </div>
          {error && !missing && <p className="text-[12px] break-words text-destructive">{error}</p>}
          {missing && (
            <div className="flex items-center justify-between gap-3 rounded-md border border-bottle/30 bg-bottle/5 p-2.5 text-[12px]">
              <span className="text-muted-foreground">
                ssh works, but clove isn't installed on {name.trim() || ssh.trim()}. Install its latest release in
                ~/.local/bin?
              </span>
              <Button type="button" size="sm" className="shrink-0" disabled={installing} onClick={() => void install()}>
                {installing && <Loader className="size-3.5 animate-spin" />}
                Install clove there
              </Button>
            </div>
          )}
          <div className="flex justify-end gap-2">
            <Button type="button" variant="ghost" size="sm" onClick={onClose}>
              Cancel
            </Button>
            <Button type="submit" size="sm" disabled={busy || !ssh.trim()}>
              {busy && <Loader className="size-3.5 animate-spin" />}
              {existing ? "Save" : error ? "Try again" : "Add and connect"}
            </Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}

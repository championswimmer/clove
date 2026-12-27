import { useNavigate, useSearch } from "@tanstack/react-router";
import {
  BrushCleaning,
  ChevronDown,
  CircleCheck,
  Clock,
  FileCog,
  FilePen,
  FilePlus,
  Laptop,
  List,
  ListChecks,
  Monitor,
  Moon,
  RotateCcw,
  Settings as SettingsIcon,
  Sun,
  TriangleAlert,
  Unplug,
} from "lucide-react";
import { type ComponentType, type ReactNode, useEffect, useRef, useState } from "react";
import { PageTitle, PaneHeader } from "@/components/app-shell";
import { CloveMark } from "@/components/glyph";
import { NestedNotes } from "@/components/nested-notes";
import { PathCode } from "@/components/path-code";
import { RepoMark } from "@/components/repo-color";
import { Rosette } from "@/components/rosette";
import { SectionNav, tocProps } from "@/components/section-nav";
import { Segmented } from "@/components/segmented";
import { Shortcut } from "@/components/shortcut";
import { TerminalCommands } from "@/components/terminal-commands";
import { Tip } from "@/components/tip";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { type EffectsPref, useEffects } from "@/lib/effects";
import { tildify } from "@/lib/format";
import { isMac, THIS_MACHINE } from "@/lib/platform";
import { type Prefs, setPrefs, usePrefs } from "@/lib/prefs";
import {
  editConfig,
  useAgents,
  useAgentsToggle,
  useConfigSet,
  useRepoConfig,
  useRepos,
  useService,
  useServiceToggle,
  useShell,
  useShellInstall,
} from "@/lib/queries";
import { type FieldState, LAYERS, type Layer, type RepoConfig, type StepOrigin } from "@/lib/types";
import { setUi } from "@/lib/ui";
import { cn } from "@/lib/utils";

/** The resolved config for one repo, where each layer lives, and the machine-wide pieces. */
export function SettingsPage() {
  const { repo: repoId, scope = "general", key } = useSearch({ from: "/shell/settings" });
  const navigate = useNavigate();
  const { data: repos = [] } = useRepos();
  const repo = repos.find((r) => r.id === repoId) ?? repos[0];
  const cfg = useRepoConfig(repo?.root);
  const scroller = useRef<HTMLDivElement>(null);
  useRevealSetting(key, !!cfg.data);

  return (
    <>
      <PaneHeader>
        <PageTitle icon={<SettingsIcon />}>Settings</PageTitle>
        <div data-tauri-drag-region className="h-full flex-1" />
        {repo && (
          <Segmented
            label="Settings scope"
            value={scope}
            onChange={(next) =>
              void navigate({
                to: "/settings",
                search: { repo: repo.id, scope: next === "repository" ? next : undefined },
              })
            }
            options={[
              { value: "general", label: "General" },
              { value: "repository", label: "Repository" },
            ]}
          />
        )}
      </PaneHeader>
      <div key={scope} ref={scroller} className="@container min-h-0 flex-1 overflow-y-auto">
        {scope === "general" || !repo ? (
          <div className="mx-auto max-w-[820px] px-7 pt-7 pb-16">
            <AppearanceRow />
            <MachineSection stateHome={cfg.data?.state_home} />
          </div>
        ) : (
          <div className="mx-auto flex max-w-[860px] justify-center gap-8 px-7 pt-6 pb-16 @min-[1060px]:max-w-[1080px]">
            <aside className="hidden w-[158px] shrink-0 @min-[1060px]:block">
              <div className="sticky top-5">
                <SectionNav scroller={scroller} iconOf={(key) => <SectionIcon name={key} />} />
              </div>
            </aside>
            <div className="flex min-w-0 max-w-[860px] flex-1 flex-col gap-3">
              <div className="mb-2 flex items-center justify-between gap-4">
                <h2 className="text-[18px] font-semibold tracking-tight">Repository settings</h2>
                <Select
                  value={repo.id}
                  onValueChange={(id) => void navigate({ to: "/settings", search: { repo: id, scope: "repository" } })}
                >
                  <SelectTrigger aria-label="Repository" className="max-w-[55%] min-w-[150px] bg-card">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {repos.map((r) => (
                      <SelectItem key={r.id} value={r.id}>
                        <RepoMark root={r.root} name={r.name} />
                        {r.name}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
              {cfg.error ? (
                <Card>
                  <div className="px-4 py-3 font-mono text-[12px] text-destructive">{String(cfg.error)}</div>
                </Card>
              ) : !cfg.data ? (
                <Skeleton className="h-64 rounded-xl" />
              ) : (
                <RepoSections key={repo.id} cfg={cfg.data} root={repo.root} name={repo.name} />
              )}
            </div>
          </div>
        )}
      </div>
    </>
  );
}

/**
 * Scrolls to the setting `key` names (as the schedule page links to it),
 * opens its section and flashes it. `key` may also name a section: "steps".
 */
function useRevealSetting(key: string | undefined, ready: boolean) {
  useEffect(() => {
    if (!key || !ready) return;
    const frame = requestAnimationFrame(() => {
      const el =
        document.querySelector<HTMLElement>(`[data-setting="${CSS.escape(key)}"]`) ??
        document.getElementById(`section-repo-${key}`) ??
        document.getElementById(key);
      if (!el) return;
      const section = el.closest("details");
      if (section) section.open = true;
      if (el instanceof HTMLDetailsElement) el.open = true;
      el.scrollIntoView({ block: "center" });
      el.dataset.flash = "";
      setTimeout(() => delete el.dataset.flash, 1800);
    });
    return () => cancelAnimationFrame(frame);
  }, [key, ready]);
}

function MachineSection({ stateHome }: { stateHome?: string }) {
  const service = useService();
  const toggle = useServiceToggle();
  const on = toggle.isPending ? toggle.variables : service.data;
  return (
    <Section icon="machine" title={THIS_MACHINE}>
      <EffectsRow />
      <Row label="Background service" setting="service">
        <div className="flex flex-col gap-1">
          <div className="flex items-center gap-3">
            <Switch
              checked={!!on}
              disabled={service.isLoading || toggle.isPending}
              onCheckedChange={(v) => toggle.mutate(v)}
              aria-label="Background service"
            />
            <span className="text-[13px] text-muted-foreground">
              {on
                ? "Refreshes images on fetch, pull and every four hours. Remounts clones at login."
                : "Off. Golden images refresh only when a new clone finds them stale."}
            </span>
          </div>
          <details className="text-[12px] text-muted-foreground">
            <summary className="w-fit text-bottle hover:underline">Installation details</summary>
            {isMac ? "Two launchd agents" : "systemd user units"} run the clove CLI.
            <TerminalCommands commands={[{ command: "clove service install" }]} />
          </details>
        </div>
      </Row>

      <AgentsRow />
      <ShellRow />
      <Row label="State folder">{stateHome ? <PathCode path={stateHome} /> : "…"}</Row>
    </Section>
  );
}

function AppearanceRow() {
  const appearance = usePrefs().appearance;
  const options: [Prefs["appearance"], string, ReactNode][] = [
    ["system", "System", <Monitor key="s" />],
    ["light", "Light", <Sun key="l" />],
    ["dark", "Dark", <Moon key="d" />],
  ];
  return (
    <fieldset className="mb-8 min-w-0">
      <legend className="mb-4 flex w-full items-center justify-between text-[17px] font-semibold tracking-tight">
        Appearance <Shortcut keys="mod+shift+l" />
      </legend>
      <div className="grid grid-cols-3 gap-4">
        {options.map(([value, label, icon]) => (
          <button
            key={value}
            type="button"
            onClick={() => setPrefs({ appearance: value })}
            aria-pressed={appearance === value}
            className="group min-w-0 rounded-xl"
          >
            <span
              className={cn(
                "relative flex h-[96px] items-center justify-center overflow-hidden rounded-xl border transition-shadow group-hover:ring-2 group-hover:ring-bottle/40 group-aria-pressed:ring-2 group-aria-pressed:ring-bottle group-aria-pressed:ring-offset-2 group-aria-pressed:ring-offset-background",
                value === "system"
                  ? "bg-[linear-gradient(112deg,#e1f4df_49.7%,#1b231f_50%)]"
                  : value === "dark"
                    ? "bg-[radial-gradient(ellipse_at_center,#22372c,#101312)]"
                    : "bg-[linear-gradient(120deg,#dbefdf,#f9f6dc)]",
              )}
            >
              <Rosette
                className={cn(
                  "h-[84px] transition-transform group-hover:rotate-6",
                  value === "light" ? "text-[#216544]" : "text-[#83c796]",
                )}
              />
            </span>
            <span className="mt-3 flex items-center justify-center gap-2 text-[13px] font-medium text-muted-foreground group-aria-pressed:text-bottle [&_svg]:size-4">
              {icon}
              {label}
            </span>
          </button>
        ))}
      </div>
    </fieldset>
  );
}

function EffectsRow() {
  const { pref, effects, info, probe } = useEffects();
  const options: [EffectsPref, string][] = [
    ["auto", "Auto"],
    ["full", "Full"],
    ["reduced", "Reduced"],
  ];
  const why =
    pref !== "auto"
      ? null
      : info?.gpu === "software"
        ? (info.reasons[0] ?? "The webview paints on the CPU")
        : info?.gpu === "unknown" && probe === "slow"
          ? "Frames were slow with blur on"
          : null;
  return (
    <Row label="Effects">
      <div className="flex flex-col gap-1">
        <div className="flex">
          <Segmented
            label="Effects"
            value={pref}
            onChange={(v) => setPrefs({ effects: v })}
            options={options.map(([value, label]) => ({ value, label }))}
          />
        </div>
        <span className="text-[12px] text-faint">
          {pref === "auto" ? `Auto: ${effects === "reduced" ? "reduced" : "full"}${why ? `. ${why}.` : "."} ` : ""}
          Reduced uses solid surfaces to lower CPU usage.
        </span>
      </div>
    </Row>
  );
}

function AgentsRow() {
  const agents = useAgents();
  const toggle = useAgentsToggle();
  // Nothing to teach when no supported agent is installed.
  if (agents.data === null) return null;
  const state = agents.data;
  const on = toggle.isPending ? toggle.variables : state === "installed" || state === "symlink";
  return (
    <Row label="Coding agents">
      <div className="flex flex-col gap-1">
        <div className="flex items-center gap-3">
          <Switch
            checked={!!on}
            disabled={agents.isLoading || toggle.isPending}
            onCheckedChange={(v) => toggle.mutate(v)}
            aria-label="Coding agents"
          />
          <span className="text-[13px] text-muted-foreground">
            {state === "installed"
              ? "Installed coding agents use clove for worktrees."
              : state === "symlink"
                ? "Run this command and add the printed instructions to the symlinked file."
                : state === "outdated"
                  ? "Agent setup is outdated or needs attention. Switch on to update."
                  : "Turn on to have coding agents create worktrees with clove."}
          </span>
          {state === "outdated" && (
            <>
              <Button
                variant="outline"
                size="sm"
                className="h-7 text-[12.5px]"
                disabled={toggle.isPending}
                onClick={() => toggle.mutate(true)}
              >
                Update
              </Button>
              <Button
                variant="ghost"
                size="sm"
                className="h-7 text-[12.5px]"
                disabled={toggle.isPending}
                onClick={() => toggle.mutate(false)}
              >
                Remove
              </Button>
            </>
          )}
        </div>
        {state === "symlink" && <TerminalCommands commands={[{ command: "clove agents status" }]} />}
        <details className="text-[12px] text-muted-foreground">
          <summary className="w-fit text-bottle hover:underline">Installation details</summary>
          Configures installed coding agents (Claude Code, Codex, OpenCode, Pi) with skills, global instructions, and
          hooks where supported.
          <TerminalCommands commands={[{ command: "clove agents install" }]} />
        </details>
      </div>
    </Row>
  );
}

function ShellRow() {
  const { data: sh } = useShell();
  const install = useShellInstall();
  return (
    <Row label="Shell integration">
      <div className="flex flex-col gap-1">
        {!sh ? (
          <Plain>…</Plain>
        ) : sh.installed ? (
          <span className="flex items-center gap-1.5 text-[13px] text-sage">
            <CircleCheck className="size-3.5" />
            Installed in <PathCode compact path={sh.rc ?? ""} />
          </span>
        ) : !sh.shell ? (
          <>
            <Plain>Automatic setup supports zsh, bash and fish. Check the manual setup options for your shell.</Plain>
            <TerminalCommands commands={[{ command: "clove shell-init --help" }]} />
          </>
        ) : (
          <span className="flex items-center gap-3">
            <Plain>Off</Plain>
            <Button
              variant="outline"
              size="sm"
              className="h-7 text-[12.5px]"
              disabled={install.isPending}
              onClick={() => install.mutate()}
            >
              Install in {tildify(sh.rc ?? "")}
            </Button>
          </span>
        )}
        <span className="text-[12px] text-faint">
          Switches your terminal to a clone’s directory when you create or open it with clove.
        </span>
      </div>
    </Row>
  );
}

function RepoSections({ cfg, root, name }: { cfg: RepoConfig; root: string; name: string }) {
  const c = cfg.config;
  const f = cfg.freshness;
  const [target, setTarget] = useState<Layer>("you");
  const sections = [...new Set(cfg.fields.map((x) => x.section))];
  const labelOf = (l: Layer) => cfg.layers[LAYERS.indexOf(l)]?.label ?? l;
  return (
    <>
      <Section icon="files" title="Config files" subtitle="Files lower in the list take priority" group="repo">
        {cfg.layers.map((l) => (
          <div
            key={l.path}
            className="grid grid-cols-[132px_minmax(0,1fr)_auto] items-center gap-3 border-b px-5 py-4 last:border-b-0"
          >
            <span className="text-[13px] text-muted-foreground">{l.label}</span>
            <span className="flex min-w-0 items-center gap-2">
              <PathCode path={l.path} className={cn(!l.exists && "text-faint")} />
              {!l.exists && <span className="shrink-0 text-[11.5px] text-faint">not created</span>}
            </span>
            <Button
              variant="outline"
              size="sm"
              className="h-7 gap-1.5 text-[12.5px]"
              onClick={() => void editConfig(l.path)}
            >
              {l.exists ? <FilePen className="size-3.5" /> : <FilePlus className="size-3.5" />}
              {l.exists ? "Edit" : "Create"}
            </Button>
          </div>
        ))}
        <Row label="Save changes to">
          <div className="flex flex-wrap gap-1.5">
            {LAYERS.map((l) => (
              <button
                key={l}
                type="button"
                aria-pressed={l === target}
                onClick={() => setTarget(l)}
                className={cn(
                  "h-7 rounded-md border px-2.5 text-[12.5px] transition-colors",
                  l === target
                    ? "border-bottle/40 bg-bottle-soft font-medium text-foreground"
                    : "text-muted-foreground hover:bg-foreground/[0.045] hover:text-foreground",
                )}
              >
                {labelOf(l)}
              </button>
            ))}
          </div>
        </Row>
      </Section>

      {sections.map((sec) => (
        <Section
          key={sec}
          icon={sec}
          group="repo"
          title={sec[0].toUpperCase() + sec.slice(1)}
          subtitle={sec === "steps" ? (c.steps_detected ? "detected from the repo" : "from config") : undefined}
        >
          {cfg.fields
            .filter((x) => x.section === sec)
            .map((field) => (
              <FieldRow key={field.key} root={root} name={name} field={field} target={target} labelOf={labelOf} />
            ))}
          {sec === "clones" && !c.copy && cfg.copy.length > 0 && (
            <Row label="Detected files">
              <div className="flex flex-col gap-0.5">
                {cfg.copy.map((p) => (
                  <Mono key={p}>{p}</Mono>
                ))}
                <span className="text-[11.5px] text-faint">env files git ignores, copied into each clone</span>
              </div>
            </Row>
          )}
          {sec === "steps" && <StepList steps={c.steps} origins={c.step_origins} />}
          {sec === "steps" && c.step_overlaps.length > 0 && (
            <Row label="Run twice">
              <div className="flex flex-col gap-1 text-[12.5px] text-amber">
                {c.step_overlaps.map((o) => (
                  <span key={o.step}>
                    <Mono>{o.step}</Mono> runs in <Mono>{o.dir}</Mono> like the detected <Mono>{o.detected}</Mono>, so
                    both run: name it <Mono>{o.detected}</Mono> to replace it, or remove it.
                  </span>
                ))}
              </div>
            </Row>
          )}
          {sec === "steps" && c.nested.notes.length > 0 && (
            <Row label="Skipped">
              <div className="text-[12.5px]">
                <NestedNotes notes={c.nested.notes} />
              </div>
            </Row>
          )}
          {sec === "freshness" && f && (
            <Row label="Now">
              {f.stale ? (
                <span className="flex items-center gap-1.5 text-[13px] text-amber">
                  <TriangleAlert className="size-3.5" />
                  Stale: {f.reason}
                </span>
              ) : (
                <span className="flex items-center gap-1.5 text-[13px] text-sage">
                  <CircleCheck className="size-3.5" />
                  Fresh
                </span>
              )}
            </Row>
          )}
        </Section>
      ))}

      <Section icon="remove" title="Stop using clove" group="repo">
        <Row label="Remove from clove">
          <div className="flex items-center justify-between gap-4">
            <span className="text-[12.5px] text-muted-foreground">
              Deletes every clone, the trash and the golden image.{" "}
              <span className="block">
                The checkout, its branches and <code className="rounded border bg-muted px-1">.clove.toml</code> stay.
              </span>
            </span>
            <Button
              variant="outline"
              size="sm"
              className="h-7 shrink-0 gap-1.5 text-[12.5px] text-destructive hover:text-destructive"
              onClick={() => setUi({ removeRepo: { root, name } })}
            >
              <Unplug className="size-3.5" />
              Remove…
            </Button>
          </div>
        </Row>
      </Section>
    </>
  );
}

/** One setting: a control for its kind, where its value comes from, and reset. */
function FieldRow({
  root,
  name,
  field,
  target,
  labelOf,
}: {
  root: string;
  name: string;
  field: FieldState;
  target: Layer;
  labelOf: (l: Layer) => string;
}) {
  const save = useConfigSet(root);
  const mine = field.layers[LAYERS.indexOf(target)];
  const write = (value: string | null) =>
    save.mutate({ layer: target, key: field.key, value, layerLabel: labelOf(target) });
  const overridden = mine !== null && field.source !== target;
  // The team file can't set a personal setting; clove ignores it there.
  const locked = !!field.personal && target === "team";
  return (
    <div
      data-setting={field.key}
      className="grid scroll-mt-20 grid-cols-[132px_minmax(0,1fr)_auto] items-start gap-3 border-b px-5 py-4 transition-colors duration-700 last:border-b-0 data-[flash]:bg-bottle-soft data-[flash]:duration-150"
    >
      <span className="pt-1 text-[13px] text-muted-foreground">{field.label}</span>
      <div className="flex min-w-0 flex-col gap-1">
        <FieldControl field={field} mine={mine} disabled={save.isPending || locked} onSave={write} />
        <span className="text-[11.5px] text-faint">{field.help}</span>
        {locked && (
          <span className="text-[11.5px] text-amber">
            Personal: save it to {labelOf("you")} or {labelOf("all")}, not the team file
          </span>
        )}
        {overridden && field.source && !locked && (
          <span className="text-[11.5px] text-amber">
            {labelOf(target)} sets {mine || "an empty value"}, but {labelOf(field.source)} wins
          </span>
        )}
        {field.note && <span className="text-[11.5px] text-amber">{field.note}</span>}
        {field.note && field.key === "clone_root" && (
          <Button
            variant="outline"
            size="sm"
            className="mt-1 h-7 w-fit text-[12.5px]"
            onClick={() => setUi({ moveClones: { root, name } })}
          >
            Move clones…
          </Button>
        )}
      </div>
      <div className="flex items-center gap-1.5 pt-1">
        <span className="text-[11.5px] text-faint">{field.source ? labelOf(field.source) : "default"}</span>
        <Tip content={mine === null ? `Not set in ${labelOf(target)}` : `Remove from ${labelOf(target)}`}>
          <Button
            variant="ghost"
            size="icon"
            className="size-6"
            disabled={mine === null || save.isPending}
            aria-label={`Reset ${field.key}`}
            onClick={() => write(null)}
          >
            <RotateCcw className="size-3.5" />
          </Button>
        </Tip>
      </div>
    </div>
  );
}

/** The widget for a setting's kind. Text-like kinds save on Enter or blur. */
function FieldControl({
  field,
  mine,
  disabled,
  onSave,
}: {
  field: FieldState;
  mine: string | null;
  disabled: boolean;
  onSave: (v: string) => void;
}) {
  const k = field.kind;
  if (k.type === "bool") {
    return (
      <Switch
        checked={field.effective === "true"}
        disabled={disabled}
        onCheckedChange={(v) => onSave(String(v))}
        aria-label={field.label}
      />
    );
  }
  if (k.type === "choice") {
    return (
      <Select value={field.effective} disabled={disabled} onValueChange={onSave}>
        <SelectTrigger size="sm" className="h-7 w-40 text-[12.5px]" aria-label={field.label}>
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {k.options.map((o) => (
            <SelectItem key={o} value={o} className="text-[12.5px]">
              {o}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    );
  }
  // Start from what the target file holds, else the effective value.
  const start = mine ?? (k.type === "list" && field.source === null ? "" : field.effective);
  return <TextControl key={start} start={start} field={field} disabled={disabled} onSave={onSave} />;
}

function TextControl({
  start,
  field,
  disabled,
  onSave,
}: {
  start: string;
  field: FieldState;
  disabled: boolean;
  onSave: (v: string) => void;
}) {
  const [draft, setDraft] = useState(start);
  const commit = () => {
    if (draft.trim() !== start.trim()) onSave(draft);
  };
  return (
    <Input
      value={draft}
      disabled={disabled}
      aria-label={field.label}
      placeholder={field.kind.type === "map" ? "NAME=value, …" : field.kind.type === "list" ? "a, b, …" : undefined}
      className="h-7 max-w-[420px] font-mono text-[12px]"
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") commit();
        if (e.key === "Escape") setDraft(start);
      }}
    />
  );
}

function StepList({ steps, origins }: { steps: RepoConfig["config"]["steps"]; origins: StepOrigin[] }) {
  return (
    <>
      {steps.length === 0 && (
        <div className="px-4 py-3 text-[13px] text-muted-foreground">No steps: clones get the golden files as is.</div>
      )}
      {steps.map((s, i) => (
        <div key={s.name} className="border-b px-4 py-3 last:border-b-0">
          <div className="mb-1.5 flex items-baseline gap-2">
            <span className="text-[13px] font-medium">{s.name}</span>
            {origins[i] && <span className="text-[11.5px] text-faint">{origins[i]}</span>}
          </div>
          <dl className="grid grid-cols-[100px_minmax(0,1fr)] gap-x-3 gap-y-1 text-[12.5px]">
            {s.warm && (
              <>
                <dt className="text-muted-foreground">warm</dt>
                <dd>
                  <Mono>{s.warm}</Mono>
                </dd>
              </>
            )}
            {s.setup && (
              <>
                <dt className="text-muted-foreground">setup</dt>
                <dd>
                  <Mono>{s.setup}</Mono>
                </dd>
              </>
            )}
            <dt className="text-muted-foreground">reruns when</dt>
            <dd className="text-muted-foreground">
              {s.watch.length ? <Mono className="text-muted-foreground">{s.watch.join(", ")}</Mono> : "always"}
            </dd>
          </dl>
        </div>
      ))}
      <div className="px-4 py-2.5 text-[11.5px] text-faint">
        Steps are edited in a config file: [[step]] replaces the detected ones, [[add_step]] adds to them, and an
        [[add_step]] named like a step replaces that one.
      </div>
    </>
  );
}

/** Each section's icon, by key: the page's sections, then clove-core's config sections. */
const SECTION_ICONS: Record<string, ComponentType<{ className?: string }>> = {
  machine: Laptop,
  files: FileCog,
  clones: CloveMark,
  steps: ListChecks,
  freshness: Clock,
  cleanup: BrushCleaning,
  remove: Unplug,
};
const SectionIcon = ({ name, className }: { name: string; className?: string }) => {
  const Icon = SECTION_ICONS[name] ?? List;
  return <Icon className={className} />;
};

function Section({
  icon,
  title,
  subtitle,
  group,
  children,
}: {
  /** A key of SECTION_ICONS (unknown keys get a generic icon). */
  icon: string;
  title: string;
  subtitle?: string;
  /** "repo" for a repo's own sections, listed under its name in the side nav. */
  group?: string;
  children: ReactNode;
}) {
  const heading = (
    <span className="flex min-w-0 items-center gap-2.5">
      <SectionIcon name={icon} className="size-4 text-bottle" />
      <span className="text-[15px] font-semibold tracking-tight">{title}</span>
      {subtitle && <span className="text-[12px] text-muted-foreground">{subtitle}</span>}
    </span>
  );
  if (group === "repo" && icon !== "files")
    return (
      <details {...tocProps(title, group, icon)} className="group/section scroll-mt-5 rounded-xl border bg-card">
        <summary className="flex list-none items-center justify-between rounded-xl px-5 py-4 hover:bg-accent/50">
          {heading}
          <ChevronDown className="size-4 text-muted-foreground transition-transform group-open/section:rotate-180" />
        </summary>
        <div className="border-t">{children}</div>
      </details>
    );
  return (
    <section {...tocProps(title, group, icon)} className="mb-3 scroll-mt-5">
      <h2 className="mb-3">{heading}</h2>
      <Card>{children}</Card>
    </section>
  );
}

function Card({ children }: { children: ReactNode }) {
  return <div className="overflow-hidden rounded-xl border bg-card">{children}</div>;
}

/** `setting`: what the schedule page links to it by. */
function Row({ label, setting, children }: { label: string; setting?: string; children: ReactNode }) {
  return (
    <div
      data-setting={setting}
      className="grid grid-cols-[132px_minmax(0,1fr)] items-start gap-3 border-b px-5 py-4 transition-colors duration-700 last:border-b-0 data-[flash]:bg-bottle-soft data-[flash]:duration-150"
    >
      <span className="pt-px text-[13px] font-medium">{label}</span>
      <div className="min-w-0">{children}</div>
    </div>
  );
}

function Mono({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <code
      className={cn(
        "selectable rounded border bg-muted/60 px-1 text-[12px] text-foreground/85 [overflow-wrap:anywhere]",
        className,
      )}
    >
      {children}
    </code>
  );
}

function Plain({ children }: { children: ReactNode }) {
  return <span className="text-[13px] text-muted-foreground">{children}</span>;
}

import { useIsMutating } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { AlertTriangle, ArrowLeft, ChevronRight, FolderGit2, FolderOpen, Loader } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { PathCode } from "@/components/path-code";
import { Button } from "@/components/ui/button";
import { CommandEmpty, CommandGroup, CommandItem } from "@/components/ui/command";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { pickFolder } from "@/lib/api";
import { ms, since, tildify } from "@/lib/format";
import { startOp, useOps } from "@/lib/ops";
import { isMac } from "@/lib/platform";
import { useInitPreview, useLiveInSet, useRepoCandidates, useRepos } from "@/lib/queries";
import type { FstabPlan, InitPreview } from "@/lib/types";
import { setUi, useUi } from "@/lib/ui";
import { CommandPicker } from "./command-picker";
import { FstabStep } from "./fstab-step";
import { NestedNotes } from "./nested-notes";
import { OpCard, StatusIcon } from "./ops-panel";
import { Rosette } from "./rosette";
import { Shortcut } from "./shortcut";
import { Tip, truncated } from "./tip";

type Repo = { root: string; name: string };

type Stage =
  | { kind: "choose" }
  | { kind: "preview"; dir: string }
  /** Linux: offer the /etc/fstab line first, so clones live in clone_root. */
  | { kind: "fstab"; repo: Repo; plan: FstabPlan }
  | { kind: "building"; repo: Repo; opId: string };

export function AddRepoDialog() {
  const addRepo = useUi((s) => s.addRepo);
  const [stage, setStage] = useState<Stage>({ kind: "choose" });
  const build = async (repo: Repo) => {
    const opId = await startOp({ kind: "init", root: repo.root });
    setStage({ kind: "building", repo, opId });
  };

  useEffect(() => {
    if (addRepo) setStage({ kind: "choose" });
  }, [addRepo]);

  return (
    <Dialog open={addRepo} onOpenChange={(o) => !o && setUi({ addRepo: false })}>
      <DialogContent
        showCloseButton={stage.kind === "choose"}
        width="lg"
        className="top-[15%] flex max-h-[calc(85dvh-1rem)] translate-y-0 flex-col gap-0 bg-popover p-0"
      >
        <DialogTitle className={stage.kind === "choose" ? "px-5 pt-5 pb-3 text-[19px] tracking-tight" : "sr-only"}>
          Add repository
        </DialogTitle>
        <DialogDescription className="sr-only">
          Pick a git repository, see what clove will set up, then build its golden image.
        </DialogDescription>
        {stage.kind === "choose" && <ChooseStage choose={(dir) => setStage({ kind: "preview", dir })} />}
        {stage.kind === "preview" && (
          <PreviewStage
            dir={stage.dir}
            back={() => setStage({ kind: "choose" })}
            build={(p) =>
              p.fstab ? setStage({ kind: "fstab", repo: { root: p.root, name: p.name }, plan: p.fstab }) : void build(p)
            }
          />
        )}
        {stage.kind === "fstab" && (
          <>
            <Header repo={stage.repo} />
            <div className="px-5 pt-4 text-[16px] font-semibold tracking-tight">
              Let clones live in {tildify(stage.plan.folder)}?
            </div>
            <FstabStep
              root={stage.repo.root}
              plan={stage.plan}
              cancel={() => setUi({ addRepo: false })}
              next={() => void build(stage.repo)}
            />
          </>
        )}
        {stage.kind === "building" && <BuildingStage repo={stage.repo} opId={stage.opId} />}
      </DialogContent>
    </Dialog>
  );
}

const looksLikePath = (s: string) => /^[/~]/.test(s);

/** Repos found on disk, filtered as you type; a typed path or the folder picker work too. */
function ChooseStage({ choose }: { choose: (dir: string) => void }) {
  const { data: found, isLoading } = useRepoCandidates(true);
  const [query, setQuery] = useState("");
  const q = query.trim();
  const matches = useMemo(() => {
    const all = found ?? [];
    if (!q) return all;
    if (looksLikePath(q)) return all.filter((c) => tildify(c.root).startsWith(q) || c.root.startsWith(q));
    const l = q.toLowerCase();
    const first = all.filter((c) => c.name.toLowerCase().startsWith(l));
    const rest = all.filter(
      (c) => !first.includes(c) && (c.name.toLowerCase().includes(l) || tildify(c.root).toLowerCase().includes(l)),
    );
    return [...first, ...rest];
  }, [found, q]);

  const browse = async () => {
    const dir = await pickFolder();
    if (dir) choose(dir);
  };

  return (
    <>
      <CommandPicker
        shouldFilter={false}
        autoFocus
        value={query}
        onValueChange={setQuery}
        aria-label="Repository name or path"
        placeholder="Search repositories or enter a path like ~/code/app"
      >
        {!isLoading && !looksLikePath(q) && (
          <CommandEmpty className="py-8 text-center text-[13px] text-muted-foreground">
            {found?.length
              ? "No matches. Choose a folder or enter a path."
              : "Choose a Git repository on disk to get started."}
          </CommandEmpty>
        )}
        {looksLikePath(q) && (
          <CommandGroup heading="Path">
            <CommandItem value={`path:${q}`} onSelect={() => choose(q)}>
              <FolderGit2 />
              <span className="min-w-0 truncate font-mono">{q}</span>
              <span className="ml-auto shrink-0 text-[11.5px] text-faint">preview</span>
            </CommandItem>
          </CommandGroup>
        )}
        {isLoading && (
          <div className="flex items-center gap-2 px-4 py-6 text-[13px] text-muted-foreground">
            <Loader className="size-3.5 animate-spin" /> Looking for Git repositories…
          </div>
        )}
        {matches.length > 0 && (
          <CommandGroup heading="Found on disk">
            {matches.map((c) => (
              <CommandItem key={c.root} value={c.root} onSelect={() => choose(c.root)}>
                <FolderGit2 />
                <div className="min-w-0 flex-1">
                  <div className="truncate font-medium">{c.name}</div>
                  <Tip content={c.root} when={truncated}>
                    <div className="truncate text-[12px] text-muted-foreground">{tildify(c.root)}</div>
                  </Tip>
                </div>
                {c.branch && (
                  <Tip content={c.branch} when={truncated}>
                    <span className="max-w-[35%] truncate font-mono text-[11.5px] text-muted-foreground">
                      {c.branch}
                    </span>
                  </Tip>
                )}
                <span className="w-16 shrink-0 text-right text-[12px] text-muted-foreground tabular-nums">
                  {since(c.active)}
                </span>
              </CommandItem>
            ))}
          </CommandGroup>
        )}
      </CommandPicker>
      <div className="flex shrink-0 items-center gap-4 border-t px-5 py-3">
        <Button variant="outline" size="sm" className="gap-1.5" tabIndex={0} onClick={() => void browse()}>
          <FolderOpen className="size-3.5" /> Choose folder…
        </Button>
        <div className="flex-1" />
        <span className="flex items-center gap-1.5 text-[12px] text-muted-foreground">
          <Shortcut keys="enter" /> Preview
        </span>
      </div>
    </>
  );
}

function Header({ repo, children }: { repo: Repo; children?: React.ReactNode }) {
  return (
    <div className="flex items-start gap-3 border-b px-5 pt-5 pb-4">
      <Rosette className="-mx-1 h-12 shrink-0 text-bottle" />
      <div className="min-w-0 flex-1">
        <div className="truncate text-[18px] font-semibold tracking-tight">{repo.name}</div>
        <PathCode path={repo.root} className="mt-1" />
      </div>
      {children}
    </div>
  );
}

/** What `init` will do, before it does it. */
function PreviewStage({ dir, back, build }: { dir: string; back: () => void; build: (p: InitPreview) => void }) {
  const { data: p, error, isLoading, isFetching } = useInitPreview(dir);
  const navigate = useNavigate();
  const { data: repos } = useRepos();
  // Build with the folder just saved, and its /etc/fstab line on Linux.
  const settling = useIsMutating({ mutationKey: ["live-in"] }) > 0 || isFetching;
  if (isLoading)
    return (
      <div className="flex items-center gap-2 px-5 py-6 text-[13px] text-muted-foreground">
        <Loader className="size-3.5 animate-spin" /> Reading {tildify(dir)}…
      </div>
    );
  if (error || !p) return <ErrorStage message={String(error ?? "no answer")} back={back} />;
  const existing = repos?.find((r) => r.root === p.root);
  return (
    <>
      <Header repo={p} />
      <div className="overflow-y-auto px-5 py-4">
        {p.initialized ? (
          <p className="text-[13px] leading-relaxed text-muted-foreground">clove already manages this repository.</p>
        ) : (
          <PreviewDetails p={p} />
        )}
      </div>
      <div className="flex items-center justify-end gap-2 shrink-0 border-t px-5 py-3">
        <Button variant="ghost" size="sm" className="mr-auto gap-1.5" onClick={back}>
          <ArrowLeft className="size-3.5" /> Back
        </Button>
        <Button variant="ghost" size="sm" onClick={() => setUi({ addRepo: false })}>
          Cancel
        </Button>
        {p.initialized ? (
          <Button
            size="sm"
            autoFocus
            onClick={() => {
              setUi({ addRepo: false });
              if (existing) void navigate({ to: "/repo/$repoId", params: { repoId: existing.id } });
            }}
          >
            Open repository
          </Button>
        ) : (
          <Button size="sm" autoFocus disabled={settling} onClick={() => build(p)}>
            Build golden image
          </Button>
        )}
      </div>
    </>
  );
}

export function PreviewDetails({ p }: { p: InitPreview }) {
  const missing = new Set(p.missing_tools);
  return (
    <>
      {(p.missing_tools.length > 0 || p.machine.length > 0) && (
        <ul className="mb-4 space-y-1 rounded-md bg-amber/10 px-3 py-2 text-[12px]">
          {p.missing_tools.map((t) => (
            <li key={t} className="flex items-center gap-2">
              <AlertTriangle className="size-3.5 shrink-0 text-amber" />
              <span>
                <span className="font-mono">{t}</span> is missing from PATH. This step will fail.
              </span>
            </li>
          ))}
          {p.machine.map((m) => (
            <li key={m.name} className="flex items-center gap-2">
              <AlertTriangle
                className={`size-3.5 shrink-0 ${m.level === "fail" ? "text-destructive" : "text-amber"}`}
              />
              <span>
                {m.name}: {m.detail}
              </span>
            </li>
          ))}
        </ul>
      )}
      <p className="text-[13px] leading-relaxed text-muted-foreground">
        Clove runs these steps once to build a golden image. Each clone starts with a copy of that image.
      </p>
      <dl className="mt-4 grid grid-cols-[98px_minmax(0,1fr)] gap-x-2 gap-y-3 text-[12.5px]">
        <dt className="text-muted-foreground">Base</dt>
        <dd className="font-mono">
          {p.base}
          {!p.base_found && <span className="ml-2 font-sans text-amber">Clove will fetch this ref</span>}
        </dd>
        <dt className="text-muted-foreground">Warm steps</dt>
        <dd className="min-w-0">
          {p.steps.length ? (
            <ul className="space-y-1">
              {p.steps.map((s) => (
                <li key={s.name} className="flex min-w-0 items-baseline gap-2">
                  <span
                    className={`max-w-[40%] shrink-0 rounded-md border px-1.5 font-mono text-[11.5px] leading-5 ${
                      s.tool && missing.has(s.tool) ? "border-amber/60 text-amber" : ""
                    }`}
                  >
                    {s.name}
                  </span>
                  <span className="min-w-0 selectable font-mono text-[12px] [overflow-wrap:anywhere] text-muted-foreground">
                    {s.warm ?? "in clones only"}
                  </span>
                </li>
              ))}
            </ul>
          ) : (
            <span className="text-muted-foreground">none detected (checkout only)</span>
          )}
          <div className="mt-1 text-[11.5px] text-muted-foreground">
            {p.steps_detected ? "Detected from repository files" : "From .clove.toml"}
          </div>
        </dd>
        {p.nested_notes.length > 0 && (
          <>
            <dt className="text-muted-foreground">Skipped</dt>
            <dd className="text-muted-foreground">
              <NestedNotes notes={p.nested_notes} />
            </dd>
          </>
        )}
        {p.copy.length > 0 && (
          <>
            <dt className="text-muted-foreground">Local files</dt>
            <dd className="flex flex-wrap gap-1">
              {p.copy.map((path) => (
                <PathCode key={path} path={path} compact />
              ))}
            </dd>
          </>
        )}
        {p.exec !== "none" && (
          <>
            <dt className="text-muted-foreground">Environment</dt>
            <dd className="font-mono">{p.exec}</dd>
          </>
        )}
        <dt className="pt-1 text-muted-foreground">Live in</dt>
        <dd className="min-w-0">
          <LiveInField key={p.clone_root} p={p} />
        </dd>
      </dl>
      <details className="group mt-4 text-[12.5px]">
        <summary className="flex w-fit items-center gap-1 rounded text-muted-foreground hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring">
          <ChevronRight className="size-4 transition-transform group-open:rotate-90" /> Storage locations
        </summary>
        <dl className="mt-2 grid grid-cols-[98px_minmax(0,1fr)] gap-x-2 gap-y-2">
          <dt className="text-muted-foreground">{isMac ? "Disk image" : "Btrfs image"}</dt>
          <dd>
            <PathCode path={p.state} />
            <span className="mt-1 block text-muted-foreground">Sparse, up to {p.image_size}</span>
          </dd>
        </dl>
      </details>
    </>
  );
}

/**
 * Where clones live, set before the first build. On Linux the repo's volume
 * stays where it first mounted, so moving clones later rebuilds everything.
 */
function LiveInField({ p }: { p: InitPreview }) {
  const save = useLiveInSet(p.root);
  const start = tildify(p.clone_root);
  const [draft, setDraft] = useState(start);
  const commit = (value: string) => {
    const v = value.trim();
    if (tildify(v) !== start) save.mutate(v || null);
  };
  const browse = async () => {
    const dir = await pickFolder("Choose where clones live");
    if (!dir) return;
    setDraft(tildify(dir));
    commit(dir);
  };
  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-center gap-2">
        <Input
          value={draft}
          disabled={save.isPending}
          aria-label="Where clones live"
          aria-invalid={!!save.error}
          className="h-7 min-w-0 flex-1 font-mono text-[12px]"
          onChange={(e) => {
            setDraft(e.target.value);
            if (save.error) save.reset();
          }}
          onBlur={() => commit(draft)}
          onKeyDown={(e) => {
            if (e.key === "Enter") commit(draft);
          }}
        />
        <Button
          variant="outline"
          size="sm"
          className="h-7 shrink-0 gap-1.5 text-[12.5px]"
          disabled={save.isPending}
          onClick={() => void browse()}
        >
          <FolderOpen className="size-3.5" /> Choose…
        </Button>
      </div>
      {save.error ? (
        <span role="alert" className="selectable text-[11.5px] text-destructive">
          {String(save.error)}
        </span>
      ) : (
        <span className="text-[11.5px] text-muted-foreground">
          Each clone gets a folder in here. Saved to your settings for this repository
          {isMac ? "." : "; change it now, as moving clones after the build means building again."}
        </span>
      )}
    </div>
  );
}

function BuildingStage({ repo, opId }: { repo: Repo; opId: string }) {
  const navigate = useNavigate();
  const op = useOps().find((o) => o.id === opId);
  const { data: repos } = useRepos();
  const added = repos?.find((r) => r.root === repo.root);
  const done = op && op.status !== "running";
  return (
    <>
      <Header repo={repo}>
        {op && (
          <span className="flex items-center gap-2 pt-1 font-mono text-[12px] text-muted-foreground tabular-nums">
            <StatusIcon status={op.status} />
            {done && ms((op.finishedAt ?? 0) - op.startedAt)}
          </span>
        )}
      </Header>
      <div className="max-h-[50vh] overflow-y-auto px-5 py-4">
        {op ? (
          <OpCard op={op} embedded />
        ) : (
          <div className="flex items-center gap-2 text-[13px] text-muted-foreground">
            <Loader className="size-3.5 animate-spin" /> Starting…
          </div>
        )}
      </div>
      <div className="flex items-center justify-end gap-2 shrink-0 border-t px-5 py-3">
        {!done && (
          <span className="mr-auto text-[12px] text-muted-foreground">
            You can keep working while Clove builds the image.
          </span>
        )}
        <Button variant="ghost" size="sm" onClick={() => setUi({ addRepo: false })}>
          {done ? "Close" : "Run in background"}
        </Button>
        {op?.status === "ok" && added && (
          <Button
            size="sm"
            onClick={() => {
              setUi({ addRepo: false });
              void navigate({ to: "/repo/$repoId", params: { repoId: added.id } });
            }}
          >
            Open {repo.name}
          </Button>
        )}
      </div>
    </>
  );
}

function ErrorStage({ message, back }: { message: string; back: () => void }) {
  return (
    <div className="px-5 py-5">
      <div className="text-[16px] font-semibold tracking-tight">Couldn’t open this repository</div>
      <p className="selectable mt-2 rounded-md bg-muted px-3 py-2 font-mono text-[12px] leading-relaxed text-muted-foreground">
        {message}
      </p>
      <div className="mt-4 flex justify-end">
        <Button size="sm" variant="outline" onClick={back}>
          Back
        </Button>
      </div>
    </div>
  );
}

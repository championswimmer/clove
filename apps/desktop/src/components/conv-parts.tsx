// The pieces of a conversation's rows: markdown, tool calls, folded steps.

import { File as CodeFile, MultiFileDiff, PatchDiff } from "@pierre/diffs/react";
import {
  Bot,
  Brain,
  Check,
  ChevronRight,
  CircleCheck,
  CircleDashed,
  CircleDot,
  Copy,
  FilePen,
  FilePlus,
  SquareArrowOutUpRight,
  SquareTerminal,
  Wrench,
} from "lucide-react";
import { createContext, type ReactNode, useContext, useMemo, useState } from "react";
import Markdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useTheme } from "@/hooks/use-theme";
import { api } from "@/lib/api";
import { since } from "@/lib/format";
import { toast } from "@/lib/toast";
import type { AgentSession, ConvItem, ToolView } from "@/lib/types";
import { cn } from "@/lib/utils";

export type Tool = Extract<ConvItem, { kind: "tool" }>;
export type Step = Extract<ConvItem, { kind: "tool" | "thinking" }>;

/** What rows look up: paths that exist (as written -> full path), subagents by id. */
export type ConvLinks = {
  paths: ReadonlyMap<string, string>;
  openPath: (full: string) => void;
  agents: ReadonlyMap<string, AgentSession>;
};
export const ConvLinksContext = createContext<ConvLinks>({ paths: new Map(), openPath: () => {}, agents: new Map() });

// ---- paths -------------------------------------------------------------------

/** Looks like a file path: no spaces or scheme, a slash or a file extension. */
const PATHISH = /^(?![a-z]+:\/\/)[~./\w@-][\w@.+~/-]*(\.[A-Za-z0-9]{1,8}|\/[\w@.+-]+)(:\d+){0,2}$/;
const CODE_SPAN = /`([^`\n]{2,200})`/g;
const MD_LINK = /\]\(([^)\s]{1,300})\)/g;

export const looksLikePath = (s: string) => s.length <= 300 && PATHISH.test(s) && !/^\d/.test(s);

/** Paths an item names: inline code that looks like one, and a file tool's input. */
export function pathsOf(i: ConvItem, out: Set<string>) {
  if (i.kind === "user" || i.kind === "assistant") {
    for (const m of i.text.matchAll(CODE_SPAN)) if (looksLikePath(m[1])) out.add(m[1]);
    for (const m of i.text.matchAll(MD_LINK)) if (!/^[a-z]+:|^#/i.test(m[1])) out.add(m[1]);
  } else if (i.kind === "tool") {
    if (i.view && (i.view.view === "edit" || i.view.view === "write")) out.add(i.view.path);
    if (looksLikePath(i.input)) out.add(i.input);
  }
}

function PathCode({ text }: { text: string }) {
  const { paths, openPath } = useContext(ConvLinksContext);
  const full = paths.get(text);
  if (!full) return <code>{text}</code>;
  return (
    <button type="button" className="conv-path" title={`Open ${full}`} onClick={() => openPath(full)}>
      <code>{text}</code>
    </button>
  );
}

// ---- markdown ----------------------------------------------------------------

type HastNode = { type: string; value?: string; children?: HastNode[] };
const hastText = (n: HastNode | undefined): string =>
  !n ? "" : n.type === "text" ? (n.value ?? "") : (n.children ?? []).map(hastText).join("");

const MD: Components = {
  pre: ({ node, children }) => (
    <div className="group/code relative">
      <pre>{children}</pre>
      <CopyButton
        text={hastText(node as HastNode).replace(/\n$/, "")}
        label="Copy the code"
        className="absolute top-1 right-1 opacity-0 group-hover/code:opacity-100"
      />
    </div>
  ),
  code: ({ className, children }) => {
    const text = typeof children === "string" ? children : null;
    if (!className && text && !text.includes("\n") && looksLikePath(text)) return <PathCode text={text} />;
    return <code className={className}>{children}</code>;
  },
  a: ({ href, children }) => {
    const local = href && !/^[a-z]+:/i.test(href) && !href.startsWith("#") ? href : null;
    if (local) return <MdLocalLink href={local}>{children}</MdLocalLink>;
    return (
      <a
        href={href}
        target="_blank"
        rel="noreferrer"
        // The webview doesn't follow target=_blank: the system browser does.
        onClick={(e) => {
          if (!href || !/^https?:/i.test(href)) return;
          e.preventDefault();
          api.openUrl(href).catch((err) => toast.error("Couldn't open the link", { description: String(err) }));
        }}
      >
        {children}
      </a>
    );
  },
};

function MdLocalLink({ href, children }: { href: string; children: ReactNode }) {
  const { paths, openPath } = useContext(ConvLinksContext);
  const full = paths.get(href);
  if (!full) return <span>{children}</span>;
  return (
    <button type="button" className="conv-link" title={`Open ${full}`} onClick={() => openPath(full)}>
      {children}
    </button>
  );
}

export function Md({ text }: { text: string }) {
  return (
    <div className="conv-md">
      <Markdown remarkPlugins={[remarkGfm]} components={MD}>
        {text}
      </Markdown>
    </div>
  );
}

// ---- small pieces ------------------------------------------------------------

export function CopyButton({ text, label, className }: { text: string; label: string; className?: string }) {
  const [done, setDone] = useState(false);
  return (
    <Button
      variant="ghost"
      size="icon-xs"
      aria-label={label}
      title={label}
      className={cn("bg-background/80 text-muted-foreground backdrop-blur-sm", className)}
      onClick={(e) => {
        e.stopPropagation();
        void api.copy(text).then(() => {
          setDone(true);
          setTimeout(() => setDone(false), 1200);
        });
      }}
    >
      {done ? <Check className="text-bottle" /> : <Copy />}
    </Button>
  );
}

/** "4s", "3m 05s", "1h 12m". */
export function duration(secs: number): string {
  const s = Math.max(0, Math.round(secs));
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m ${String(s % 60).padStart(2, "0")}s`;
  return `${Math.floor(s / 3600)}h ${String(Math.floor((s % 3600) / 60)).padStart(2, "0")}m`;
}

/** Lines added and removed by an edit: lines of one side not matched on the other. */
export function diffStat(view: ToolView | undefined): { add: number; del: number } | null {
  if (!view) return null;
  const lines = (s: string) => (s ? s.replace(/\n$/, "").split("\n") : []);
  switch (view.view) {
    case "write":
      return { add: lines(view.content).length, del: 0 };
    case "patch": {
      let add = 0;
      let del = 0;
      for (const l of view.text.split("\n")) {
        if (l.startsWith("+") && !l.startsWith("+++")) add++;
        else if (l.startsWith("-") && !l.startsWith("---")) del++;
      }
      return { add, del };
    }
    case "edit": {
      const left = new Map<string, number>();
      for (const l of lines(view.old)) left.set(l, (left.get(l) ?? 0) + 1);
      let add = 0;
      for (const l of lines(view.new)) {
        const n = left.get(l) ?? 0;
        if (n) left.set(l, n - 1);
        else add++;
      }
      let del = 0;
      for (const n of left.values()) del += n;
      return { add, del };
    }
    default:
      return null;
  }
}

function DiffStat({ add, del }: { add: number; del: number }) {
  return (
    <span className="shrink-0 font-mono text-[11px] tabular-nums">
      <span className="text-bottle">+{add}</span> <span className="text-rose">−{del}</span>
    </span>
  );
}

// ---- shell -------------------------------------------------------------------

const SHELL_TOKEN = /("(?:[^"\\]|\\.)*"|'[^']*'|&&|\|\||[|;]|>>?|<|\s+|[^\s"'|;&<>]+|.)/g;

/** A command, coloured: programs, flags, strings, operators. */
function ShellLine({ command }: { command: string }) {
  const parts: ReactNode[] = [];
  let head = true;
  let k = 0;
  for (const m of command.matchAll(SHELL_TOKEN)) {
    const t = m[0];
    let cls = "";
    if (/^\s+$/.test(t)) {
      parts.push(t);
      continue;
    }
    if (/^(&&|\|\||[|;])$/.test(t)) {
      cls = "text-faint";
      head = true;
    } else if (/^[>|<]/.test(t)) cls = "text-faint";
    else if (/^["']/.test(t)) cls = "text-amber";
    else if (head && /^\w+=/.test(t)) cls = "text-muted-foreground";
    else if (head) {
      cls = "font-semibold text-bottle";
      head = false;
    } else if (/^-/.test(t)) cls = "text-muted-foreground";
    parts.push(
      <span key={k++} className={cls}>
        {t}
      </span>,
    );
  }
  return <>{parts}</>;
}

/** Output shown before "Show all": the first and last few lines. */
const OUTPUT_HEAD = 12;

/** A command as a block, its output under it, long output folded. */
function CommandBlock({ command, output, error }: { command: string; output: string | null; error: boolean }) {
  const [all, setAll] = useState(false);
  const lines = output?.split("\n") ?? [];
  const long = lines.length > OUTPUT_HEAD + 2;
  const shown = long && !all ? lines.slice(0, OUTPUT_HEAD).join("\n") : output;
  return (
    <div className="conv-cmd">
      <div className="group/code relative flex items-start gap-2 px-3 py-2">
        <span className="text-faint select-none">$</span>
        <code className="min-w-0 flex-1 break-all whitespace-pre-wrap">
          <ShellLine command={command} />
        </code>
        <CopyButton text={command} label="Copy the command" className="-my-1 opacity-0 group-hover/code:opacity-100" />
      </div>
      {output !== null && (
        <div className={cn("conv-cmd-out", error && "text-rose")}>
          <pre>{shown || "(no output)"}</pre>
          {long && (
            <button
              type="button"
              className="mt-1 text-[11.5px] text-faint hover:text-foreground"
              onClick={() => setAll(!all)}
            >
              {all ? "Show less" : `Show all ${lines.length} lines`}
            </button>
          )}
        </div>
      )}
    </div>
  );
}

// ---- tool calls --------------------------------------------------------------

const THEME = { dark: "vitesse-dark", light: "vitesse-light" } as const;

function useDiffOptions() {
  const theme = useTheme();
  return useMemo(
    () => ({
      theme: THEME,
      themeType: theme,
      diffStyle: "unified" as const,
      overflow: "wrap" as const,
      disableFileHeader: false,
    }),
    [theme],
  );
}

/** A tool call's input drawn by its shape: a diff, a file, todos. Shell is drawn by CommandBlock. */
function ToolBody({ view, detail }: { view?: ToolView; detail: string }) {
  const options = useDiffOptions();
  if (!view) return detail ? <pre className="conv-pre">{detail}</pre> : null;
  switch (view.view) {
    case "edit":
      return (
        <MultiFileDiff
          oldFile={{ name: view.path, contents: view.old }}
          newFile={{ name: view.path, contents: view.new }}
          options={options}
          disableWorkerPool
          className="conv-diff"
        />
      );
    case "write":
      return (
        <CodeFile
          file={{ name: view.path, contents: view.content }}
          options={options}
          disableWorkerPool
          className="conv-diff"
        />
      );
    case "patch":
      return view.text.startsWith("*** Begin Patch") ? (
        <pre className="conv-pre">{view.text}</pre>
      ) : (
        <PatchDiff patch={view.text} options={options} disableWorkerPool className="conv-diff" />
      );
    case "shell":
      return null;
    case "todos":
      return (
        <ul className="flex flex-col gap-0.5 py-1 text-[13.5px]">
          {view.items.map((t) => (
            <li key={t.text} className="flex items-start gap-2">
              {t.status === "completed" ? (
                <CircleCheck className="mt-0.5 size-3.5 shrink-0 text-bottle" />
              ) : t.status === "in_progress" ? (
                <CircleDot className="mt-0.5 size-3.5 shrink-0 text-amber" />
              ) : (
                <CircleDashed className="mt-0.5 size-3.5 shrink-0 text-faint" />
              )}
              <span className={cn(t.status === "completed" && "text-muted-foreground line-through")}>{t.text}</span>
            </li>
          ))}
        </ul>
      );
  }
}

const TOOL_ICONS: Record<string, typeof Wrench> = {
  edit: FilePen,
  write: FilePlus,
  patch: FilePen,
  shell: SquareTerminal,
  todos: CircleCheck,
};

/** What a subagent call's input says about it, when its session isn't linked. */
function agentInput(t: Tool): { description?: string; type?: string; prompt?: string } {
  try {
    const v = JSON.parse(t.detail) as Record<string, unknown>;
    const str = (k: string) => (typeof v[k] === "string" ? (v[k] as string) : undefined);
    return { description: str("description"), type: str("subagent_type"), prompt: str("prompt") };
  } catch {
    return { description: t.input };
  }
}

function SubagentTip({ t }: { t: Tool }) {
  const { agents } = useContext(ConvLinksContext);
  const s = t.agent ? agents.get(t.agent) : undefined;
  const input = agentInput(t);
  const type = s?.kind?.replace(/^subagent:?/, "") || input.type;
  return (
    <div className="flex max-w-[360px] flex-col gap-1 py-0.5">
      <div className="font-medium">{s?.description ?? s?.title ?? input.description ?? t.input}</div>
      <div className="text-[11px] opacity-70">
        {type ? `${type} subagent` : "Subagent"}
        {s ? ` · ${s.live ? "running" : `last active ${since(s.last_at)}`}` : ""}
      </div>
      {!s && input.prompt && <div className="line-clamp-4 text-[11.5px] opacity-80">{input.prompt}</div>}
    </div>
  );
}

export function ToolCall({ item: t, onAgent, force }: { item: Tool; onAgent: (id: string) => void; force?: boolean }) {
  const [open, setOpen] = useState(false);
  const { paths, openPath } = useContext(ConvLinksContext);
  const shown = open || !!force;
  const Icon = (t.view && TOOL_ICONS[t.view.view]) || (t.agent ? Bot : Wrench);
  const stat = diffStat(t.view);
  const shell = t.view?.view === "shell" ? t.view.command : null;
  const file = (t.view && "path" in t.view && paths.get(t.view.path)) || paths.get(t.input);
  const summary =
    t.result === null
      ? "no result"
      : t.error
        ? "failed"
        : t.result_lines > 1
          ? `${t.result_lines} lines`
          : t.result.slice(0, 60);
  const row = (
    <button
      type="button"
      className="flex min-w-0 flex-1 items-center gap-2 rounded-md px-2 py-1 text-left text-[13px] hover:bg-foreground/[0.04]"
      onClick={() => setOpen(!shown)}
      aria-expanded={shown}
    >
      <ChevronRight className={cn("size-3 shrink-0 text-faint transition-transform", shown && "rotate-90")} />
      <Icon className="size-3.5 shrink-0 text-muted-foreground" />
      <span className="shrink-0 font-medium">{t.name}</span>
      <span className="min-w-0 truncate font-mono text-[12.5px] text-muted-foreground">{t.input}</span>
      {stat && <DiffStat {...stat} />}
      <span className={cn("ml-auto shrink-0 pl-2 text-[12px]", t.error ? "text-rose" : "text-faint")}>{summary}</span>
    </button>
  );
  return (
    <div className="conv-tool">
      <div className="group/tool flex min-w-0 items-center gap-1">
        {t.agent || t.name === "Agent" || t.name === "Task" ? (
          <Tooltip>
            <TooltipTrigger asChild>{row}</TooltipTrigger>
            <TooltipContent side="top" align="start">
              <SubagentTip t={t} />
            </TooltipContent>
          </Tooltip>
        ) : (
          row
        )}
        {file && (
          <Button
            variant="ghost"
            size="icon-xs"
            aria-label="Open in the editor"
            title={`Open ${file}`}
            className="shrink-0 text-muted-foreground opacity-0 group-hover/tool:opacity-100 focus-visible:opacity-100"
            onClick={() => openPath(file)}
          >
            <SquareArrowOutUpRight />
          </Button>
        )}
      </div>
      {shown && (
        <div className="ml-7 flex flex-col gap-1.5 pt-1 pb-2">
          {shell !== null ? (
            <CommandBlock command={shell} output={t.result} error={t.error} />
          ) : (
            <ToolBody view={t.view} detail={t.detail} />
          )}
          {t.agent && (
            <div>
              <Button
                variant="outline"
                size="xs"
                className="h-6 text-[11.5px]"
                onClick={() => onAgent(t.agent as string)}
              >
                <Bot className="size-3" /> Open the subagent's conversation
              </Button>
            </div>
          )}
          {shell === null && t.result !== null && (
            <pre className={cn("conv-pre conv-result", t.error && "text-rose")}>{t.result || "(empty)"}</pre>
          )}
        </div>
      )}
    </div>
  );
}

export function Thinking({ text, force }: { text: string; force?: boolean }) {
  const [open, setOpen] = useState(false);
  const shown = open || !!force;
  return (
    <button
      type="button"
      className="flex w-full items-start gap-2 rounded-md px-2 py-0.5 text-left text-[13px] text-faint hover:bg-foreground/[0.03]"
      onClick={() => setOpen(!shown)}
      aria-expanded={shown}
    >
      <Brain className="mt-0.5 size-3.5 shrink-0" />
      {shown ? <span className="whitespace-pre-wrap">{text}</span> : <span>Thinking…</span>}
    </button>
  );
}

// ---- folded steps ------------------------------------------------------------

/** A tool call's kind, for the folded line: the verb and its noun. */
function stepKind(t: Tool): [string, string, string] {
  const n = t.name.toLowerCase();
  if (t.agent || n === "agent" || n === "task") return ["ran", "subagent", "subagents"];
  switch (t.view?.view) {
    case "shell":
      return ["ran", "command", "commands"];
    case "edit":
    case "patch":
      return ["edited", "file", "files"];
    case "write":
      return ["created", "file", "files"];
    case "todos":
      return ["updated", "todo list", "todo lists"];
  }
  if (/^(bash|shell|exec|exec_command|run_shell_command)$/.test(n)) return ["ran", "command", "commands"];
  if (/read|view|cat/.test(n)) return ["read", "file", "files"];
  if (/grep|glob|search|find|ls/.test(n)) return ["searched", "time", "times"];
  if (/fetch|web/.test(n)) return ["fetched", "page", "pages"];
  return ["used", "tool", "tools"];
}

/** "Ran 5 commands, edited 2 files (1 failed)", as Claude's apps fold steps. */
export function stepsSummary(steps: Step[]): string {
  const counts = new Map<string, { verb: string; one: string; many: string; n: number }>();
  let failed = 0;
  let thought = false;
  for (const s of steps) {
    if (s.kind === "thinking") {
      thought = true;
      continue;
    }
    if (s.error) failed++;
    const [verb, one, many] = stepKind(s);
    const k = `${verb} ${one}`;
    const c = counts.get(k) ?? { verb, one, many, n: 0 };
    c.n++;
    counts.set(k, c);
  }
  const parts = [...counts.values()].map((c) => `${c.verb} ${c.n} ${c.n === 1 ? c.one : c.many}`);
  if (!parts.length) return "Thought";
  if (thought) parts.unshift("thought");
  const text = parts.join(", ");
  return `${text[0].toUpperCase()}${text.slice(1)}${failed ? ` (${failed} failed)` : ""}`;
}

/** Lines added and removed across a group's edits, or null without any. */
function groupStat(steps: Step[]) {
  let add = 0;
  let del = 0;
  let any = false;
  for (const s of steps) {
    const st = s.kind === "tool" ? diffStat(s.view) : null;
    if (!st) continue;
    any = true;
    add += st.add;
    del += st.del;
  }
  return any ? { add, del } : null;
}

export function Steps({
  steps,
  open,
  onToggle,
  onAgent,
  force,
}: {
  steps: Step[];
  open: boolean;
  onToggle: () => void;
  onAgent: (id: string) => void;
  /** The step find's active match is in: drawn open. */
  force?: number;
}) {
  const stat = groupStat(steps);
  return (
    <div>
      <button
        type="button"
        className="flex items-center gap-1.5 py-0.5 text-[13.5px] text-muted-foreground hover:text-foreground"
        onClick={onToggle}
        aria-expanded={open}
      >
        {stepsSummary(steps)}
        {stat && <DiffStat {...stat} />}
        <ChevronRight className={cn("size-3.5 transition-transform", open && "rotate-90")} />
      </button>
      {open && (
        <div className="mt-1 flex flex-col gap-0.5 border-l pl-2">
          {steps.map((s, n) => (
            <div key={s.kind === "thinking" ? `t-${s.at}-${n}` : `${s.id}-${n}`} data-step={n}>
              {s.kind === "thinking" ? (
                <Thinking text={s.text} force={force === n} />
              ) : (
                <ToolCall item={s} onAgent={onAgent} force={force === n} />
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

// ---- messages ----------------------------------------------------------------

export function ItemView({
  item,
  worked,
  working,
}: {
  item: Exclude<ConvItem, Step>;
  /** For a user turn: how long the agent worked on it, in seconds. */
  worked?: number;
  /** The turn still runs (live session, last turn). */
  working?: boolean;
}) {
  switch (item.kind) {
    case "user":
      return (
        <div className="flex flex-col items-end gap-1">
          <div className="conv-user max-w-[85%]">
            <Md text={item.text} />
          </div>
          {worked !== undefined && worked > 0 && (
            <span className="pr-1 text-[11.5px] text-faint tabular-nums">
              {working ? `Working for ${duration(worked)}` : `Worked for ${duration(worked)}`}
            </span>
          )}
        </div>
      );
    case "assistant":
      return (
        <div className="conv-assistant group/msg relative">
          <Md text={item.text} />
          <CopyButton
            text={item.text}
            label="Copy the message"
            className="absolute -right-7 top-0 opacity-0 group-hover/msg:opacity-100"
          />
        </div>
      );
    case "note":
      return <div className="py-1 text-center text-[12px] text-faint">· {item.text} ·</div>;
  }
}

import { ChevronDown, Code, FolderOpen, SquareTerminal } from "lucide-react";
import { useRef } from "react";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useMachine } from "@/lib/machine";
import { FILE_MANAGER } from "@/lib/platform";
import { APP_LABELS, EDITORS, offeredApps, setPrefs, TERMINALS, usePrefs } from "@/lib/prefs";
import { openIn, useAppIcon, useInstalledApps } from "@/lib/queries";
import type { AppId } from "@/lib/types";
import { cn } from "@/lib/utils";
import { Tooltip, TooltipContent, TooltipTrigger } from "./ui/tooltip";

/** The app's own icon once loaded, its kind's glyph until then or without one. */
export function AppIcon({ id, kind, className }: { id: AppId; kind: "editor" | "terminal"; className?: string }) {
  const { data } = useAppIcon(id);
  const Glyph = KINDS[kind].icon;
  return data ? <img src={data} alt="" className={cn("size-4 shrink-0", className)} /> : <Glyph />;
}

export type OpenTarget = { path: string; name: string } | null;

const HALF =
  "flex h-[30px] items-center text-[12px] text-muted-foreground outline-none transition-colors hover:bg-foreground/[0.06] hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-45 [&_svg]:size-3.5";

const KINDS = {
  editor: { icon: Code, apps: EDITORS, heading: "Editor", none: "Open a repository or clone to open it in an editor" },
  terminal: {
    icon: SquareTerminal,
    apps: TERMINALS,
    heading: "Terminal",
    none: "Open a repository or clone to open it in a terminal",
  },
} as const;

/**
 * One title-bar picker: its icon opens `target` in the saved editor (or
 * terminal), its chevron picks which one, saved for every "Open in" in the app.
 */
export function AppPicker({ kind, target }: { kind: "editor" | "terminal"; target: OpenTarget }) {
  const prefs = usePrefs();
  const { data: installed } = useInstalledApps();
  const machine = useMachine();
  const k = KINDS[kind];
  const app = prefs[kind];
  const label = APP_LABELS[app];
  // Opened with the mouse, closing it must not focus the trigger: WebKit then rings it.
  const byPointer = useRef(false);
  return (
    <div className="flex shrink-0 items-center">
      <Tooltip>
        <TooltipTrigger asChild>
          {/* A disabled button gets no pointer events, so the wrapper carries the tooltip. */}
          <span className="flex">
            <button
              type="button"
              disabled={!target}
              aria-label={target ? `Open ${target.name} in ${label}` : `Open in ${label}`}
              onClick={() => target && void openIn(target.path, app)}
              className={cn(HALF, "rounded-l-md pr-1 pl-1 [&_svg]:size-[21px]")}
            >
              <AppIcon id={app} kind={kind} className="size-[25px]" />
            </button>
          </span>
        </TooltipTrigger>
        <TooltipContent side="bottom">{target ? `Open ${target.name} in ${label}` : k.none}</TooltipContent>
      </Tooltip>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <button
            type="button"
            aria-label={`Choose ${kind}`}
            onPointerDown={() => {
              byPointer.current = true;
            }}
            onKeyDown={() => {
              byPointer.current = false;
            }}
            className={cn(HALF, "rounded-r-md px-0.5 data-[state=open]:bg-foreground/[0.06] [&_svg]:size-3")}
          >
            <ChevronDown />
          </button>
        </DropdownMenuTrigger>
        <DropdownMenuContent
          align="end"
          className="w-48"
          onCloseAutoFocus={(e) => {
            if (byPointer.current) e.preventDefault();
          }}
        >
          <DropdownMenuLabel className="text-[11.5px] font-medium text-muted-foreground">{k.heading}</DropdownMenuLabel>
          <DropdownMenuRadioGroup value={app} onValueChange={(v) => setPrefs({ [kind]: v as AppId })}>
            {offeredApps(k.apps, installed, machine).map((a) => (
              <DropdownMenuRadioItem key={a} value={a}>
                <AppIcon id={a} kind={kind} />
                {APP_LABELS[a]}
              </DropdownMenuRadioItem>
            ))}
          </DropdownMenuRadioGroup>
          {kind === "editor" && (
            <>
              <DropdownMenuSeparator />
              <DropdownMenuItem disabled={!target} onSelect={() => target && void openIn(target.path, "finder")}>
                <FolderOpen /> Reveal in {FILE_MANAGER}
              </DropdownMenuItem>
            </>
          )}
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}

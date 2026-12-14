import { useQueryClient } from "@tanstack/react-query";
import { Check, FolderInput, FolderMinus, PencilLine, Plus, Sparkles, Ungroup } from "lucide-react";
import { type FormEvent, type ReactNode, useEffect, useRef, useState } from "react";
import { forksOf } from "@/components/map/lineage";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { api } from "@/lib/api";
import { groupHex, PALETTE, sharedGroup, suggestionFor } from "@/lib/groups";
import { changeGroups, useClones, useGroups } from "@/lib/queries";
import { setUi, useUi } from "@/lib/ui";
import { cn } from "@/lib/utils";

export function GroupDot({ color, className }: { color: string; className?: string }) {
  return (
    <span
      aria-hidden
      className={cn("inline-block size-2.5 shrink-0 rounded-[3px]", className)}
      style={{ background: color }}
    />
  );
}

const plural = (n: number, w: string) => `${n} ${w}${n === 1 ? "" : "s"}`;
const who = (clones: string[]) => (clones.length === 1 ? clones[0] : plural(clones.length, "clone"));

/** Files clones under a group (null: out of theirs), with a toast. */
export function useFileClones(root: string) {
  const qc = useQueryClient();
  return (clones: string[], group: string | null) =>
    changeGroups(
      qc,
      root,
      () => api.setGroup(root, clones, group),
      group ? `${who(clones)} → ${group}` : `${who(clones)} ungrouped`,
    );
}

/**
 * What "Move to group" offers for some clones: the repo's groups, the one
 * their branches suggest (and filing every clone it names), a new group, or
 * out of their group.
 */
function useGroupChoices(root: string, clones: string[]) {
  const groups = useGroups(root).data;
  const all = useClones(root).data ?? [];
  const mine = all.filter((c) => clones.includes(c.name));
  const current = sharedGroup(mine);
  const suggestion = clones.map((n) => suggestionFor(n, groups?.suggestions)).find(Boolean);
  const others = suggestion ? [...new Set([...suggestion.clones, ...clones])] : [];
  // Forks of these clones, at any depth, that aren't among them: offered to move along.
  const forks = [...new Set(clones.flatMap((n) => forksOf(all, n).map((c) => c.name)))].filter(
    (n) => !clones.includes(n),
  );
  return {
    groups: groups?.groups ?? [],
    forks,
    current,
    anyGrouped: mine.some((c) => c.group),
    suggestion: suggestion && !suggestion.existing ? suggestion.name : null,
    /** File every clone the suggestion names, when that's more than these. */
    together: suggestion && others.length > clones.length ? { name: suggestion.name, clones: others } : null,
  };
}

/** "Move to group" as a submenu of a clone's menu. */
export function MoveToGroupSub({ root, clones: picked }: { root: string; clones: string[] }) {
  const fileAll = useFileClones(root);
  const { groups, current, anyGrouped, suggestion, together, forks } = useGroupChoices(root, picked);
  const [withForks, setWithForks] = useState(true);
  const file = (cl: string[], g: string | null) => fileAll(withForks ? [...new Set([...cl, ...forks])] : cl, g);
  return (
    <DropdownMenuSub>
      <DropdownMenuSubTrigger>
        <FolderInput className="size-4 text-muted-foreground" /> Move to group
      </DropdownMenuSubTrigger>
      <DropdownMenuSubContent className="w-60">
        {suggestion && (
          <DropdownMenuItem onSelect={() => void file(picked, suggestion)}>
            <Sparkles className="size-4 text-muted-foreground" />
            <span className="truncate">{suggestion}</span>
            <span className="ml-auto text-[11.5px] text-muted-foreground">suggested</span>
          </DropdownMenuItem>
        )}
        {together && (
          <DropdownMenuItem onSelect={() => void file(together.clones, together.name)}>
            <Sparkles className="size-4 text-muted-foreground" />
            <span className="truncate">
              Group these {together.clones.length} as {together.name}
            </span>
          </DropdownMenuItem>
        )}
        {groups.map((g) => (
          <DropdownMenuItem key={g.name} disabled={g.name === current} onSelect={() => void file(picked, g.name)}>
            <GroupDot color={groupHex(g.color)} className="mx-[3px]" />
            <span className="truncate">{g.name}</span>
            {g.name === current ? (
              <Check className="ml-auto size-3.5" />
            ) : (
              <span className="ml-auto text-[11.5px] text-muted-foreground tabular-nums">{g.clones.length}</span>
            )}
          </DropdownMenuItem>
        ))}
        {(groups.length > 0 || suggestion || together) && <DropdownMenuSeparator />}
        <DropdownMenuItem onSelect={() => setUi({ groupPick: { root, clones: picked } })}>
          <Plus className="size-4 text-muted-foreground" /> New group…
        </DropdownMenuItem>
        {anyGrouped && (
          <DropdownMenuItem onSelect={() => void file(picked, null)}>
            <FolderMinus className="size-4 text-muted-foreground" /> Remove from group
          </DropdownMenuItem>
        )}
        {forks.length > 0 && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuCheckboxItem
              checked={withForks}
              onCheckedChange={(v) => setWithForks(!!v)}
              // Ticking it keeps the menu open, to pick the group next.
              onSelect={(e) => e.preventDefault()}
            >
              Also move its {plural(forks.length, "fork")}
            </DropdownMenuCheckboxItem>
          </>
        )}
      </DropdownMenuSubContent>
    </DropdownMenuSub>
  );
}

/** The palette as menu items: picking one recolours the group. */
export function ColorItems({ root, name, current }: { root: string; name: string; current?: string }) {
  const qc = useQueryClient();
  return (
    <div className="flex gap-1.5 px-2 py-1.5" role="none">
      {Object.entries(PALETTE).map(([id, hex]) => (
        <DropdownMenuItem
          key={id}
          aria-label={`${id}${current === id ? " (current)" : ""}`}
          className="size-5 justify-center rounded-full p-0 focus:ring-2 focus:ring-ring/50"
          style={{ background: hex }}
          onSelect={() => void changeGroups(qc, root, () => api.setGroupColor(root, name, id), `${name} is ${id} now`)}
        >
          {current === id && <Check className="size-3 text-white" strokeWidth={3} />}
        </DropdownMenuItem>
      ))}
    </div>
  );
}

/** A group's colour dot that opens the palette: in the list's headings and the picker's chips. */
export function ColorDotPicker({
  root,
  name,
  color,
  children,
}: {
  root: string;
  name: string;
  color: string;
  children?: ReactNode;
}) {
  const g = useGroups(root).data?.groups.find((x) => x.name === name);
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        {children ?? (
          <button
            type="button"
            aria-label={`${name}'s colour`}
            title="Change colour"
            className="flex size-5 items-center justify-center rounded hover:bg-foreground/[0.08]"
            onPointerDown={(e) => e.stopPropagation()}
          >
            <GroupDot color={color} className="ring-foreground/20 hover:ring-2" />
          </button>
        )}
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="w-auto">
        <DropdownMenuLabel className="text-[11.5px] text-muted-foreground">{name}'s colour</DropdownMenuLabel>
        <ColorItems root={root} name={name} current={g?.color} />
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** A group's own menu (its header in the list, its name on the map). */
export function GroupMenuItems({ root, name }: { root: string; name: string }) {
  const qc = useQueryClient();
  const g = useGroups(root).data?.groups.find((x) => x.name === name);
  return (
    <>
      <DropdownMenuItem onSelect={() => setUi({ groupEdit: { root, name } })}>
        <PencilLine className="size-4 text-muted-foreground" /> Rename…
      </DropdownMenuItem>
      <ColorItems root={root} name={name} current={g?.color} />
      <DropdownMenuSeparator />
      <DropdownMenuItem
        onSelect={() =>
          void changeGroups(qc, root, () => api.ungroup(root, name), `${name} is gone; its clones stay, ungrouped`)
        }
      >
        <Ungroup className="size-4 text-muted-foreground" /> Ungroup
      </DropdownMenuItem>
    </>
  );
}

/**
 * Picks a group for clones by name: the repo's groups, the suggestion, or a
 * new one typed in. Opened by "New group…", the `g` key and the map's menu.
 */
export function GroupPickDialog() {
  const { groupPick } = useUi();
  const root = groupPick?.root ?? "";
  const clones = groupPick?.clones ?? [];
  const fileAll = useFileClones(root);
  const { groups, current, anyGrouped, suggestion, together, forks } = useGroupChoices(root, clones);
  const [withForks, setWithForks] = useState(true);
  const file = (cl: string[], g: string | null) => fileAll(withForks ? [...new Set([...cl, ...forks])] : cl, g);
  const [name, setName] = useState("");
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (groupPick) {
      setName("");
      setWithForks(true);
      requestAnimationFrame(() => input.current?.focus());
    }
  }, [groupPick]);
  const close = () => setUi({ groupPick: null });
  const pick = (cl: string[], g: string | null) => {
    close();
    void file(cl, g);
  };
  const typed = name.trim();
  const onSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (typed) pick(clones, typed);
  };
  const chip = "flex h-7 items-center gap-1.5 rounded-md border px-2.5 text-[12.5px] transition-colors hover:bg-accent";
  return (
    <AlertDialog open={!!groupPick} onOpenChange={(o) => !o && close()}>
      <AlertDialogContent width="md" className="gap-5">
        <AlertDialogHeader>
          <AlertDialogTitle className="text-[15px]">
            Move <span className="font-mono">{who(clones)}</span> to a group
          </AlertDialogTitle>
          <AlertDialogDescription className="text-[13px] leading-relaxed">
            Groups are yours: clove keeps them on this computer, not in the repo. A clone is in one group at most.
          </AlertDialogDescription>
        </AlertDialogHeader>
        <form onSubmit={onSubmit}>
          <Input
            ref={input}
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder={suggestion ?? "New group name"}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            aria-label="Group name"
            className="text-[13px]"
          />
        </form>
        {(groups.length > 0 || suggestion || together) && (
          <div className="flex flex-wrap gap-1.5">
            {suggestion && (
              <button type="button" className={chip} onClick={() => pick(clones, suggestion)}>
                <Sparkles className="size-3.5 text-muted-foreground" /> {suggestion}
                <span className="text-muted-foreground">suggested</span>
              </button>
            )}
            {together && (
              <button type="button" className={chip} onClick={() => pick(together.clones, together.name)}>
                <Sparkles className="size-3.5 text-muted-foreground" /> Group these {together.clones.length} as{" "}
                {together.name}
              </button>
            )}
            {groups
              .filter((g) => g.name !== current)
              .map((g) => (
                // The dot recolours the group; the name moves the clones there.
                <span key={g.name} className={cn(chip, "gap-0.5 p-0 pl-1 hover:bg-transparent")}>
                  <ColorDotPicker root={root} name={g.name} color={groupHex(g.color)} />
                  <button
                    type="button"
                    className="flex h-full items-center rounded-r-md pr-2.5 pl-1 hover:bg-accent"
                    onClick={() => pick(clones, g.name)}
                  >
                    {g.name}
                  </button>
                </span>
              ))}
          </div>
        )}
        {forks.length > 0 && (
          <label className="flex min-w-0 items-center justify-between gap-4 rounded-lg border px-3 py-2.5 text-[13px]">
            <span className="min-w-0 flex-1">
              Also move its {plural(forks.length, "fork")}
              <span className="block text-[12px] text-muted-foreground [overflow-wrap:anywhere]">
                {forks.length > 3 ? `${forks.slice(0, 3).join(", ")} and ${forks.length - 3} more` : forks.join(", ")}
              </span>
            </span>
            <Switch checked={withForks} onCheckedChange={setWithForks} aria-label="Also move its forks" />
          </label>
        )}
        <AlertDialogFooter>
          {anyGrouped && (
            <Button variant="ghost" className="mr-auto h-8 text-[13px]" onClick={() => pick(clones, null)}>
              Remove from group
            </Button>
          )}
          <AlertDialogCancel className="h-8 text-[13px]">Cancel</AlertDialogCancel>
          <Button className="h-8 text-[13px]" disabled={!typed} onClick={() => typed && pick(clones, typed)}>
            {groups.some((g) => g.name === typed) ? `Move to ${typed}` : "Create group"}
          </Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

/** Renames a group and picks its colour (`clove group --rename`, `--color`). */
export function GroupEditDialog() {
  const { groupEdit } = useUi();
  const qc = useQueryClient();
  const root = groupEdit?.root ?? "";
  const g = useGroups(groupEdit ? root : undefined).data?.groups.find((x) => x.name === groupEdit?.name);
  const [name, setName] = useState("");
  const [color, setColor] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (groupEdit) {
      setName(groupEdit.name);
      setColor(null);
      requestAnimationFrame(() => input.current?.select());
    }
  }, [groupEdit]);
  const close = () => setUi({ groupEdit: null });
  const save = async () => {
    if (!groupEdit) return;
    const to = name.trim();
    close();
    await changeGroups(
      qc,
      root,
      async () => {
        let at = groupEdit.name;
        if (to && to !== at) at = (await api.renameGroup(root, at, to)).name;
        if (color && color !== g?.color) await api.setGroupColor(root, at, color);
      },
      to && to !== groupEdit.name
        ? `Renamed ${groupEdit.name} to ${to}`
        : color && color !== g?.color
          ? `${groupEdit.name} is ${color} now`
          : undefined,
    );
  };
  const shown = color ?? g?.color;
  return (
    <AlertDialog open={!!groupEdit} onOpenChange={(o) => !o && close()}>
      <AlertDialogContent width="sm" className="gap-5">
        <AlertDialogHeader>
          <AlertDialogTitle className="text-[15px]">Edit group {groupEdit?.name}</AlertDialogTitle>
          <AlertDialogDescription className="text-[13px] leading-relaxed">
            Its {plural(g?.clones.length ?? 0, "clone")} move with it. Renaming to an existing group merges them.
          </AlertDialogDescription>
        </AlertDialogHeader>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void save();
          }}
          className="flex flex-col gap-3"
        >
          <Input
            ref={input}
            value={name}
            onChange={(e) => setName(e.target.value)}
            spellCheck={false}
            aria-label="Group name"
            className="text-[13px]"
          />
          <div className="flex gap-2">
            {Object.entries(PALETTE).map(([id, hex]) => (
              <button
                key={id}
                type="button"
                aria-pressed={shown === id}
                aria-label={id}
                onClick={() => setColor(id)}
                className={cn(
                  "flex size-6 items-center justify-center rounded-full transition-transform hover:scale-110",
                  shown === id && "ring-2 ring-ring/60 ring-offset-2 ring-offset-background",
                )}
                style={{ background: hex }}
              >
                {shown === id && <Check className="size-3.5 text-white" strokeWidth={3} />}
              </button>
            ))}
          </div>
        </form>
        <AlertDialogFooter>
          <AlertDialogCancel className="h-8 text-[13px]">Cancel</AlertDialogCancel>
          <Button className="h-8 text-[13px]" disabled={!name.trim()} onClick={() => void save()}>
            Save
          </Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

import { Fragment, type ReactNode } from "react";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useCloneActions } from "@/hooks/use-clone-actions";
import { shortcutText } from "@/lib/clone-actions";
import type { CloneInfo } from "@/lib/types";
import { MoveToGroupSub } from "./groups";

export function CloneMenu({ clone: c, root, children }: { clone: CloneInfo; root: string; children: ReactNode }) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>{children}</DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-60">
        <CloneMenuItems clone={c} root={root} />
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** A clone's menu items, shared by its ••• button and its right-click menu: the actions that can run now. */
export function CloneMenuItems({ clone: c, root }: { clone: CloneInfo; root: string }) {
  // In a menu, "Move to group" opens its choices as a submenu.
  const actions = useCloneActions(root, c).filter((a) => a.enabled && a.id !== "group");
  return (
    <>
      {actions.map((a, i) => {
        const Icon = a.icon;
        const shortcut = a.hint ?? shortcutText(a.keys);
        return (
          <Fragment key={a.id}>
            {i > 0 && actions[i - 1].group !== a.group && <DropdownMenuSeparator />}
            {a.id === "rename" && <MoveToGroupSub root={root} clones={[c.name]} />}
            <DropdownMenuItem variant={a.destructive ? "destructive" : "default"} onSelect={a.run}>
              <Icon /> {a.label}
              {shortcut && <DropdownMenuShortcut>{shortcut}</DropdownMenuShortcut>}
            </DropdownMenuItem>
          </Fragment>
        );
      })}
    </>
  );
}

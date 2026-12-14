// Clone groups in the mock: kept on the mock clones, with picked colours per
// repo, and suggestions worked out the way clove-core does.

import type { CommandHandlers } from "@/lib/commands";
import type { CloneGroup, CloneInfo, GroupColor, GroupSuggestion, Groups } from "@/lib/types";

const COLORS: GroupColor[] = ["bottle", "sage", "teal", "blue", "plum", "red", "amber", "slate"];
const TYPES = new Set([
  "feat",
  "feature",
  "fix",
  "bugfix",
  "chore",
  "docs",
  "doc",
  "refactor",
  "ci",
  "test",
  "tests",
  "perf",
  "build",
  "release",
  "hotfix",
  "style",
  "wip",
]);

/** The order new groups take colours in, as clove-core: neighbours in it look apart. */
const ASSIGN_ORDER: GroupColor[] = ["blue", "amber", "plum", "teal", "red", "sage", "bottle", "slate"];

/** Picked colours by repo root, then group. The rest derive from the name. */
const picked = new Map<string, Map<string, GroupColor>>([
  [
    "/Users/ada/src/mono",
    new Map<string, GroupColor>([
      ["onboarding", "plum"],
      ["cache", "teal"],
    ]),
  ],
]);

function defaultColor(name: string): GroupColor {
  let h = 0x811c9dc5;
  for (const b of new TextEncoder().encode(name)) h = Math.imul(h ^ b, 0x01000193) >>> 0;
  return COLORS[h % COLORS.length];
}

export function branchTopic(branch: string): string | null {
  const w = branch
    .split(/[/\-_.]/)
    .map((x) => x.toLowerCase())
    .find((x) => x && !TYPES.has(x));
  return w && w.length >= 3 && /[a-z]/.test(w) ? w : null;
}

function checkName(name: string) {
  const n = name.trim();
  if (!n) throw new Error("a group needs a name");
  if (n.length > 40) throw new Error("group names are 40 characters at most");
  if (n.includes("/")) throw new Error("group names can't hold `/` or control characters");
  return n;
}

function groupsOf(root: string, clones: CloneInfo[]): Groups {
  const colors = picked.get(root);
  const by = new Map<string, string[]>();
  for (const c of clones) if (c.group) by.set(c.group, [...(by.get(c.group) ?? []), c.name]);
  // As clove-core: a picked colour, else the first one no other group has.
  const used = new Set([...by.keys()].map((n) => colors?.get(n)).filter(Boolean));
  const groups: CloneGroup[] = [...by.keys()].sort().map((name) => {
    let color = colors?.get(name);
    if (!color) {
      color = ASSIGN_ORDER.find((c) => !used.has(c)) ?? defaultColor(name);
      used.add(color);
    }
    return { name, color, clones: by.get(name) ?? [] };
  });
  const topics = new Map<string, CloneInfo[]>();
  for (const c of clones) {
    const t = !c.group && c.branch ? branchTopic(c.branch) : null;
    if (t) topics.set(t, [...(topics.get(t) ?? []), c]);
  }
  const suggestions: GroupSuggestion[] = [...topics.entries()]
    .sort(([a], [b]) => a.localeCompare(b))
    .flatMap(([topic, members]) => {
      const hit = groups.find((g) => g.name.toLowerCase() === topic);
      // Forks of one clone count once.
      const roots = members.filter((c) => !members.some((m) => m.name === c.forked_from)).length;
      const names = members.map((c) => c.name);
      return roots >= 2 || hit ? [{ name: hit?.name ?? topic, clones: names, existing: !!hit }] : [];
    });
  return { groups, suggestions };
}

type GroupHandlers = Pick<
  CommandHandlers,
  "clone_groups" | "set_group" | "rename_group" | "set_group_color" | "ungroup"
>;

export function mockGroupCommands(clonesOf: (root: string) => CloneInfo[]): GroupHandlers {
  const find = (root: string, name: string) => {
    const g = groupsOf(root, clonesOf(root)).groups.find((x) => x.name === name);
    if (!g) throw new Error(`no group named \`${name}\``);
    return g;
  };
  return {
    clone_groups: (a) => groupsOf(a.root, clonesOf(a.root)),
    set_group: (a) => {
      const group = a.group === null ? null : checkName(a.group);
      const all = clonesOf(a.root);
      for (const n of a.clones) {
        const c = all.find((x) => x.name === n);
        if (!c) throw new Error(`no clone named \`${n}\``);
        if (group) c.group = group;
        else delete c.group;
      }
      if (group) {
        // Keep the colours shown now, as clove-core does: the next group takes a free one.
        let colors = picked.get(a.root);
        if (!colors) {
          colors = new Map();
          picked.set(a.root, colors);
        }
        for (const g of groupsOf(a.root, all).groups) if (!colors.has(g.name)) colors.set(g.name, g.color);
      }
      return a.clones;
    },
    rename_group: (a) => {
      const to = checkName(a.newName);
      find(a.root, a.name);
      for (const c of clonesOf(a.root)) if (c.group === a.name) c.group = to;
      const colors = picked.get(a.root);
      const was = colors?.get(a.name);
      if (colors && was) {
        colors.delete(a.name);
        if (!colors.has(to)) colors.set(to, was);
      }
      return find(a.root, to);
    },
    set_group_color: (a) => {
      if (!COLORS.includes(a.color as GroupColor)) throw new Error(`unknown colour \`${a.color}\``);
      let colors = picked.get(a.root);
      if (!colors) {
        colors = new Map();
        picked.set(a.root, colors);
      }
      colors.set(a.name, a.color as GroupColor);
      return find(a.root, a.name);
    },
    ungroup: (a) => {
      find(a.root, a.name);
      const out: string[] = [];
      for (const c of clonesOf(a.root))
        if (c.group === a.name) {
          delete c.group;
          out.push(c.name);
        }
      picked.get(a.root)?.delete(a.name);
      return out;
    },
  };
}

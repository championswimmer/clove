// Setup suggestions for the demo repos: what agents ran by hand in clones.

import type { SetupSuggestion, SetupSuggestions } from "@/lib/types";

const toml = (name: string, line: string, watch: string[]) =>
  `[[add_step]]\nname = "${name}"\nwarm = "${line}"\nsetup = "${line}"\nwatch = [${watch.map((w) => `"${w}"`).join(", ")}]\n`;

function suggestion(
  name: string,
  kind: SetupSuggestion["kind"],
  dir: string,
  line: string,
  watch: string[],
  confidence: SetupSuggestion["confidence"],
  evidence: Partial<SetupSuggestion["evidence"]> & { clones: string[] },
): SetupSuggestion {
  return {
    name,
    kind,
    dir,
    step: { name, warm: line, setup: line, watch },
    toml: toml(name, line, watch),
    confidence,
    score: 0,
    scope: "team",
    evidence: {
      sessions: evidence.clones.map((c, i) => ({ source: i % 2 ? "codex" : "claude", id: `s-${c}` })),
      runs: evidence.clones.length,
      early: 0,
      fixes: 0,
      confirmed: 0,
      commands: [],
      errors: [],
      ...evidence,
    },
  };
}

export function mockSuggestions(root: string, repo: string, clones: string[]): SetupSuggestions {
  const some = (n: number) => clones.slice(0, Math.max(2, Math.min(n, clones.length)));
  const suggestions =
    repo === "mono" && clones.length >= 2
      ? [
          suggestion(
            "prisma-generate-packages-api",
            "codegen",
            "packages/api",
            "cd packages/api && npx prisma generate",
            ["packages/api/prisma"],
            "high",
            {
              clones: some(4),
              fixes: 2,
              confirmed: 2,
              early: 1,
              commands: [{ text: "npx prisma generate", count: 5 }],
              errors: [{ text: "Error: Cannot find module '.prisma/client/default'", count: 2 }],
            },
          ),
          suggestion(
            "build-api-deps",
            "build",
            "",
            "pnpm --filter '@acme/api^...' build",
            ["packages/shared", "pnpm-lock.yaml"],
            "medium",
            {
              clones: some(3),
              fixes: 1,
              commands: [
                { text: "pnpm --filter '@acme/api^...' build", count: 3 },
                {
                  text: "cd /Users/me/dev/mono.clove/feature-billing-retry/mono/packages/api && pnpm exec tsc -p tsconfig.build.json --noEmit",
                  count: 2,
                },
              ],
              errors: [
                {
                  text: 'Error: Failed to resolve import "@acme/shared" from "src/routes.ts". Does the file exist?',
                  count: 1,
                },
              ],
            },
          ),
        ]
      : [];
  return {
    repo,
    sessions: suggestions.length ? 7 : 0,
    clones: suggestions.length ? clones.length : 0,
    suggestions: root ? suggestions : [],
    covered: [],
    partial: false,
  };
}

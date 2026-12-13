import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import type { RefreshProgress, RefreshStep, RepoStatus } from "@/lib/types";
import { EmptyMapBuild } from "./empty-build";

const step = (name: string, state: RefreshStep["state"], more: Partial<RefreshStep> = {}): RefreshStep => ({
  name,
  state,
  started_at: null,
  ms: null,
  since_gen: null,
  detail: null,
  ...more,
});

const now = Math.floor(Date.now() / 1000);
const steps = [
  step("create image", "done", { ms: 1100 }),
  step("warm pnpm", "running", { started_at: now - 12 }),
  step("index", "pending"),
];
const init: RefreshProgress = {
  pid: 51907,
  command: "clove init",
  since: now - 30,
  step: "warm pnpm",
  step_since: now - 12,
  cancelling: false,
  steps,
};
const status = { root: "/code/api", name: "api", golden: null, refresh: init } as unknown as RepoStatus;

const html = (node: ReactNode) =>
  renderToStaticMarkup(
    <QueryClientProvider client={new QueryClient()}>
      <TooltipProvider>{node}</TooltipProvider>
    </QueryClientProvider>,
  );

describe("EmptyMapBuild", () => {
  it("says a terminal builds the first image, and lists its steps", () => {
    const out = html(<EmptyMapBuild status={status} build={init} steps={steps} />);
    expect(out).toContain("Building the golden image");
    expect(out).toContain("started by a terminal");
    expect(out).toContain("Building in the background");
    expect(out).toMatch(/>2<\/span> of <span[^>]*>3</);
    expect(out).toContain("warm pnpm");
  });

  it("shows the app's own build without an owner", () => {
    const out = html(<EmptyMapBuild status={status} build={null} steps={steps} />);
    expect(out).toContain("Building the golden image");
    expect(out).not.toContain("started by");
    expect(out).toContain('data-state="running"');
  });
});

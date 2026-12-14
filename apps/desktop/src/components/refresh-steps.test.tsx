import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { RefreshStep } from "@/lib/types";
import { RefreshSteps } from "./refresh-steps";

const step = (name: string, state: RefreshStep["state"], more: Partial<RefreshStep> = {}): RefreshStep => ({
  name,
  state,
  started_at: null,
  ms: null,
  since_gen: null,
  detail: null,
  ...more,
});

describe("RefreshSteps", () => {
  it("lists every step with its state, under the running step's position", () => {
    const now = Math.floor(Date.now() / 1000);
    const html = renderToStaticMarkup(
      <RefreshSteps
        root="/code/mono"
        steps={[
          step("clone golden", "done", { ms: 1400 }),
          step("warm pnpm", "unchanged", { since_gen: 41 }),
          step("warm generate", "running", { started_at: now - 42 }),
          step("index", "pending"),
        ]}
      />,
    );
    expect(html).toContain("Step <span");
    expect(html).toMatch(/>3<\/span> of <span[^>]*>4</);
    expect(html).toContain('data-state="done"');
    expect(html).toContain("1.40s");
    expect(html).toContain("unchanged since gen 41");
    expect(html).toMatch(/data-running="" data-state="running"/);
    expect(html).toMatch(/4[23]s/);
    expect(html).toContain('data-state="pending"');
    expect(html).toContain("Show log");
  });

  it("shows nothing without steps", () => {
    expect(renderToStaticMarkup(<RefreshSteps root="/code/mono" steps={[]} />)).toBe("");
  });
});

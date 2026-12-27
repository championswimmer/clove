import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import type { InitPreview } from "@/lib/types";
import { mockBackend } from "@/mock/backend";
import { PreviewDetails } from "./add-repo-dialog";

const preview: InitPreview = {
  root: "/code/api",
  name: "api",
  initialized: false,
  base: "origin/main",
  base_found: true,
  steps: [{ name: "cargo", tool: "cargo", warm: "cargo build", setup: null }],
  steps_detected: true,
  nested_notes: [],
  copy: [".env.local"],
  exec: "mise",
  image_size: "300G",
  clone_root: "/code/api.clove",
  state: "/code/.clove/repos/api",
  missing_tools: ["cargo"],
  machine: [{ name: "Storage", level: "warn", detail: "Low disk space", fix: null }],
};

describe("Repository setup preview", () => {
  it("keeps build risks and local files visible with storage locations collapsed", () => {
    const html = renderToStaticMarkup(
      <QueryClientProvider client={new QueryClient()}>
        <TooltipProvider>
          <PreviewDetails p={preview} />
        </TooltipProvider>
      </QueryClientProvider>,
    );
    const [visible, storage] = html.split("<details");
    expect(visible).toContain("missing from PATH");
    expect(visible).toContain("Low disk space");
    expect(visible).toContain("cargo build");
    expect(visible).toContain(".env.local");
    expect(visible).toContain("mise");
    expect(storage).not.toContain('open=""');
    expect(storage).toContain(preview.state);
    expect(storage).toContain(preview.image_size);
  });

  it("lets the folder clones live in change before the build", () => {
    const html = renderToStaticMarkup(
      <QueryClientProvider client={new QueryClient()}>
        <TooltipProvider>
          <PreviewDetails p={preview} />
        </TooltipProvider>
      </QueryClientProvider>,
    );
    const [visible, storage] = html.split("<details");
    expect(visible).toContain("Live in");
    expect(visible).toMatch(/<input[^>]*aria-label="Where clones live"[^>]*value="\/code\/api.clove"/);
    expect(visible).toContain("Choose…");
    expect(storage).not.toContain(preview.clone_root);
  });

  it("previews a repo clove doesn't manage yet with the folder saved for it", async () => {
    const root = "/Users/ada/projects/notes";
    const before = await mockBackend.invoke<InitPreview>("init_preview", { dir: root });
    expect(before.clone_root).toBe(`${root}.clove`);
    await mockBackend.invoke("config_set", { root, layer: "you", key: "clone_root", value: "~/clones" });
    const after = await mockBackend.invoke<InitPreview>("init_preview", { dir: root });
    expect(after.clone_root).toBe("/Users/ada/clones");
    await mockBackend.invoke("config_set", { root, layer: "you", key: "clone_root", value: null });
    expect((await mockBackend.invoke<InitPreview>("init_preview", { dir: root })).clone_root).toBe(`${root}.clove`);
  });
});

import { renderToStaticMarkup } from "react-dom/server";
import { App } from "./App";
import { Benchmarks } from "./Benchmarks";
import { Docs } from "./Docs";
import { pageFor, pages } from "./pages";

/** Every path the build writes, with its <title>. */
export const routes: { path: string; title: string }[] = [
  { path: "/", title: "clove: git worktrees ready in a second, for parallel coding agents" },
  { path: "/benchmarks/", title: "Benchmarks · clove" },
  ...pages.map((p) => ({
    path: p.slug ? `/docs/${p.slug}/` : "/docs/",
    title: `${p.title} · clove docs`,
  })),
];

export function render(path: string): string {
  if (path === "/benchmarks/") return renderToStaticMarkup(<Benchmarks />);
  const page = pageFor(path);
  return renderToStaticMarkup(page ? <Docs page={page} /> : <App />);
}

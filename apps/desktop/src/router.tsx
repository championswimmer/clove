import {
  createHashHistory,
  createRootRoute,
  createRoute,
  createRouter,
  lazyRouteComponent,
  Outlet,
} from "@tanstack/react-router";
import { AppShell } from "@/components/app-shell";
import { Crash } from "@/components/crash";
import { CleanupPage } from "@/routes/cleanup";
import { DiskPage } from "@/routes/disk";
import { DoctorPage } from "@/routes/doctor";
import { HistoryPage } from "@/routes/history";
import { HomePage } from "@/routes/home";
import { PopoverPage } from "@/routes/popover";
import { RepoPage, type RepoView } from "@/routes/repo";
import { SettingsPage } from "@/routes/settings";
import { TrashPage } from "@/routes/trash";

const rootRoute = createRootRoute({ component: Outlet });

const shellRoute = createRoute({ getParentRoute: () => rootRoute, id: "shell", component: AppShell });

const routeTree = rootRoute.addChildren([
  shellRoute.addChildren([
    createRoute({ getParentRoute: () => shellRoute, path: "/", component: HomePage }),
    createRoute({
      getParentRoute: () => shellRoute,
      path: "/repo/$repoId",
      component: RepoPage,
      validateSearch: (s: Record<string, unknown>): { view?: RepoView; groups?: string } => ({
        ...(s.view === "list" || s.view === "map" || s.view === "disk" ? { view: s.view } : {}),
        // A link can open the repo filtered: `groups=billing,~` (`~`: the ungrouped).
        ...(typeof s.groups === "string" && s.groups ? { groups: s.groups } : {}),
      }),
    }),
    createRoute({
      getParentRoute: () => shellRoute,
      path: "/repo/$repoId/diff/$clone",
      component: lazyRouteComponent(() => import("@/routes/diff"), "DiffPage"),
    }),
    createRoute({
      getParentRoute: () => shellRoute,
      path: "/repo/$repoId/sessions/$clone",
      component: lazyRouteComponent(() => import("@/routes/sessions"), "SessionsPage"),
      validateSearch: (s: Record<string, unknown>): { id?: string } => ({
        id: typeof s.id === "string" ? s.id : undefined,
      }),
    }),
    createRoute({ getParentRoute: () => shellRoute, path: "/doctor", component: DoctorPage }),
    createRoute({ getParentRoute: () => shellRoute, path: "/cleanup", component: CleanupPage }),
    createRoute({ getParentRoute: () => shellRoute, path: "/history", component: HistoryPage }),
    createRoute({ getParentRoute: () => shellRoute, path: "/trash", component: TrashPage }),
    createRoute({ getParentRoute: () => shellRoute, path: "/disk", component: DiskPage }),
    createRoute({
      getParentRoute: () => shellRoute,
      path: "/settings",
      component: SettingsPage,
      validateSearch: (s: Record<string, unknown>): { repo?: string } => ({
        repo: typeof s.repo === "string" ? s.repo : undefined,
      }),
    }),
  ]),
  createRoute({ getParentRoute: () => rootRoute, path: "/popover", component: PopoverPage }),
]);

// Hash history: the bundled app is one index.html, so deep links must not hit the asset server.
export const router = createRouter({
  routeTree,
  history: createHashHistory(),
  defaultPreload: false,
  defaultErrorComponent: Crash,
  // The diff slides over its repo and back; other screen changes crossfade.
  // Only the main pane animates (see .route-view in styles.css).
  defaultViewTransition: {
    types: ({ fromLocation, toLocation, pathChanged }) => {
      if (!fromLocation || !pathChanged || toLocation.pathname.startsWith("/popover")) return false;
      const diff = (path: string) => path.includes("/diff/") || path.includes("/sessions/");
      if (diff(toLocation.pathname) && !diff(fromLocation.pathname)) return ["push"];
      if (diff(fromLocation.pathname) && !diff(toLocation.pathname)) return ["pop"];
      return ["fade"];
    },
  },
});

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router;
  }
}

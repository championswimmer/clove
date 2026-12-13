import { BackgroundBuild } from "@/components/golden-card";
import { RefreshSteps } from "@/components/refresh-steps";
import { buildOwner } from "@/lib/refresh";
import type { RefreshProgress, RefreshStep, RepoStatus } from "@/lib/types";

/** The empty map while the first image builds: who builds it, and its steps as they pass. */
export function EmptyMapBuild({
  status,
  build,
  steps,
}: {
  status: RepoStatus;
  /** Another process's build (a terminal, the service); null for the app's own. */
  build: RefreshProgress | null;
  steps: RefreshStep[];
}) {
  return (
    <section
      aria-label="Golden image build"
      className="w-[380px] overflow-hidden rounded-xl border bg-card text-left text-foreground shadow-[0_1px_2px_0_rgb(0_0_0/0.03)]"
    >
      <div className="px-4 py-2.5 text-[13px]">
        <span className="font-medium">Building the golden image</span>
        {build && <span className="text-muted-foreground"> · started by {buildOwner(build)}</span>}
      </div>
      {build && <BackgroundBuild build={build} status={status} className="border-t" />}
      {steps.length > 0 && (
        <div className="border-t px-4 py-3">
          <RefreshSteps root={status.root} steps={steps} listClassName="max-h-[264px]" />
        </div>
      )}
    </section>
  );
}

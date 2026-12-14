import type { Pr } from "./types";

/** What `clove close` will do, from the last PR check; the close asks GitHub again. */
export function closeSteps(name: string, branch: string | null, pr: Pr | null, keepRemote: boolean, remote = "origin") {
  const steps = [
    !pr
      ? "Close its PR on GitHub, if it has one open"
      : pr.state === "open"
        ? `Close PR #${pr.number} on GitHub`
        : `PR #${pr.number} is ${pr.state} already: leave it`,
    `Move ${name} to the trash (restorable from the Trash page)`,
  ];
  if (branch)
    steps.push(
      keepRemote
        ? `Delete branch ${branch}; keep ${remote}/${branch}`
        : `Delete branch ${branch}, and ${remote}/${branch} unless someone pushed to it since`,
    );
  return steps;
}

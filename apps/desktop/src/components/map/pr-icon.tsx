import { GitMerge, GitPullRequest, GitPullRequestClosed, type LucideProps } from "lucide-react";
import type { PrState } from "@/lib/types";

/** A PR's state as GitHub draws it: open, merged or closed. */
export function PrIcon({ state, ...props }: LucideProps & { state: PrState }) {
  const Icon = state === "merged" ? GitMerge : state === "closed" ? GitPullRequestClosed : GitPullRequest;
  return <Icon {...props} />;
}

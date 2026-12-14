import type { DeinitClone, DeinitPlan } from "./types";

/** Why a clone needs force to go, short; empty when it doesn't (clove_core::DeinitClone::risk). */
export function risks(c: DeinitClone): string[] {
  const out: string[] = [];
  if (c.dirty === true) out.push("uncommitted changes");
  if (c.dirty === null) out.push("unchecked changes");
  if (c.unpushed === null) out.push("unchecked commits");
  else if (c.unpushed > 0) out.push(`${c.unpushed} unpushed commit${c.unpushed === 1 ? "" : "s"}`);
  if (c.users.length) out.push(`in use by ${c.users.join(", ")}`);
  return out;
}

/** The clones `clove deinit --all` refuses without force. */
export function needsForce(plan: DeinitPlan): DeinitClone[] {
  return plan.clones.filter((c) => risks(c).length > 0);
}

/** What goes, as one sentence. */
export function deinitSummary(plan: DeinitPlan, freed: string): string {
  const n = plan.clones.length;
  const parts = [`the golden image`];
  if (n) parts.unshift(`${n} clone${n === 1 ? "" : "s"}`);
  if (plan.trash) parts.push(`${plan.trash} trash entr${plan.trash === 1 ? "y" : "ies"}`);
  const list = parts.length > 1 ? `${parts.slice(0, -1).join(", ")} and ${parts[parts.length - 1]}` : parts[0];
  return `Deletes ${list}, freeing ${freed}.`;
}

---
name: clove-tune
description: Use when asked to tune clove for a repo, improve its clove setup or golden image, or why fresh clones keep needing installs, builds or codegen by hand. Turns what agents ran by hand in the repo's clones into tested [[add_step]] entries.
---

# Tune clove for a repo

1. Run `clove suggest --json` in the repo (or `clove suggest --repo <name> --json`). Each suggestion has a `step` (name, warm, setup, watch), its `evidence` (clones, sessions, commands, errors), a `confidence` and a `scope`. No suggestions: say so and stop.
2. Review each one against the repo:
   - Merge suggestions that are one job; drop one that only fixed one branch's problem.
   - Read the files the command reads and fix `watch`: lockfiles, schema files, the package folders a filtered build compiles. Empty `watch` reruns the step in every new clone.
   - `setup` runs in each new clone whose watch paths changed: keep it incremental.
   - Steps run in order, configured ones after detected ones: codegen before a build that needs it.
   - `clove config` lists the current steps. Don't duplicate one.
3. Test each step in a clone you make for it, never in another clone:
   - `clove new tune-<step> --json` and note the `path`.
   - Rerun the command that failed in the evidence there, and see it fail.
   - Run the step's `warm` there: `clove run tune-<step> -- sh -c '<warm>'`.
   - Rerun the failing command and check it passes.
   - `clove rm tune-<step>`.
   If it no longer fails without the step (the golden image changed since), say so and keep the step only on strong evidence.
4. Show the user the diff and ask before writing. `scope: team` steps (repo files only) go in `.clove.toml`. Steps that name this machine's paths go in `~/.config/clove/repos/<repo>.toml`. `clove suggest --apply <name> --yes` adds an unedited suggestion to the personal file.
5. Say what you added, what you dropped and why. `clove refresh` builds the new steps into the golden image. It is slow, so ask first.

import type { ReactNode } from "react";
import { Casts } from "./casts";
import { CopyCommand, INSTALL, InstallOptions } from "./components";
import { Backdrop, FooterLinks, Nav } from "./layout";
import { VideoDialog, WatchButton } from "./video";
import {
  Clash,
  Cost,
  Detect,
  Empty,
  Fresh,
  Golden,
  Hacks,
  Internals,
  Kicker,
  L,
  Mark,
  Prompt,
  Race,
  Term,
  Window,
  Worktrees,
} from "./visuals";

function Beat({
  id,
  kicker,
  title,
  children,
  copy,
  kickerColor,
}: {
  id: string;
  kicker: string;
  title: ReactNode;
  copy?: ReactNode;
  children: ReactNode;
  kickerColor?: string;
}) {
  return (
    <section id={id} className="mx-auto max-w-[76rem] px-5 py-20 sm:px-8 sm:py-28">
      <div data-reveal>
        <Kicker color={kickerColor}>{kicker}</Kicker>
      </div>
      <h2
        data-reveal
        style={{ "--d": "80ms" } as React.CSSProperties}
        className="mt-4 max-w-[22ch] text-[2.3rem] leading-[1.05] font-normal tracking-[-0.02em] text-balance sm:text-[3.4rem]"
      >
        {title}
      </h2>
      {copy && (
        <p
          data-reveal
          style={{ "--d": "160ms" } as React.CSSProperties}
          className="mt-5 max-w-[40rem] text-[1.2rem] leading-[1.55] text-ink-2"
        >
          {copy}
        </p>
      )}
      <div className="mt-12">{children}</div>
    </section>
  );
}

const em = (s: string) => <i className="text-bottle">{s}</i>;

function Hero() {
  return (
    <header className="mx-auto max-w-[76rem] px-5 pt-14 pb-10 sm:px-8 sm:pt-24">
      <div data-reveal>
        <Kicker>copy-on-write git worktrees · macOS and Linux</Kicker>
      </div>
      <h1
        data-reveal
        style={{ "--d": "80ms" } as React.CSSProperties}
        className="mt-6 max-w-[14ch] text-[3.4rem] leading-[0.98] font-normal tracking-[-0.03em] sm:text-[5.6rem]"
      >
        Worktrees, {em("ready in a second.")}
      </h1>
      <p
        data-reveal
        style={{ "--d": "160ms" } as React.CSSProperties}
        className="mt-7 max-w-[38rem] text-[1.3rem] leading-[1.5] text-ink-2"
      >
        Dependencies installed, build caches warm, .env in place. In every new git worktree, for you
        and every agent you run.
      </p>
      <div
        data-reveal
        style={{ "--d": "240ms" } as React.CSSProperties}
        className="mt-9 flex max-w-[50rem] flex-wrap items-center gap-3"
      >
        <div className="min-w-[20rem] flex-1">
          <CopyCommand cmd={INSTALL} />
        </div>
        <WatchButton />
      </div>
      <div data-reveal style={{ "--d": "270ms" } as React.CSSProperties} className="mt-4">
        <InstallOptions />
      </div>
      <div data-reveal style={{ "--d": "300ms" } as React.CSSProperties} className="mt-14">
        <Race />
      </div>
    </header>
  );
}

function Surfaces() {
  return (
    <Beat
      id="surfaces"
      kicker="three ways in"
      title={<>Command line, terminal UI, {em("desktop app.")}</>}
      copy={
        <>
          The same features everywhere, on macOS and Linux. Every command also speaks{" "}
          <span className="whitespace-nowrap">--json</span>, for scripts and agents.
        </>
      }
    >
      <div className="grid gap-6">
        <Window
          title="clove · full-screen terminal UI"
          src="/shots/tui-main.png"
          alt="The clove terminal UI listing clones with their branch, changes, age and size"
        />
        <div className="grid gap-6 lg:grid-cols-[1.4fr_1fr]">
          <Window
            title="clove · desktop app"
            src="/shots/app-repo.png"
            alt="The clove desktop app showing a repository's golden image and clones"
          />
          <Term title="~/src/mono">
            <L>
              <Prompt cmd="clove" args="ls" />
            </L>
            <L at={200} c="var(--muted)">
              {"NAME          CHANGES   OWN"}
            </L>
            <L at={300}>{"feat-login    modified   48M"}</L>
            <L at={400}>{"fix-race      clean      96M"}</L>
            <L at={500}>{"pr-1432       clean      12M"}</L>
            <L at={800}>
              <Prompt cmd="clove" args="new pr:1441 -x claude" />
            </L>
            <L at={1100} c="var(--bottle)">
              ● pr-1441 ready in 0.9s · starting claude
            </L>
          </Term>
        </div>
        <Casts />
      </div>
    </Beat>
  );
}

function Feature({
  kicker,
  title,
  copy,
  children,
  flip = false,
}: {
  kicker: string;
  title: ReactNode;
  copy: string;
  children: ReactNode;
  flip?: boolean;
}) {
  return (
    <div
      className={`grid items-center gap-10 py-10 ${flip ? "lg:grid-cols-[1.4fr_1fr]" : "lg:grid-cols-[1fr_1.4fr]"}`}
    >
      <div className={`min-w-0 ${flip ? "lg:order-2" : ""}`}>
        <div data-reveal>
          <Kicker>{kicker}</Kicker>
        </div>
        <h3
          data-reveal
          style={{ "--d": "80ms" } as React.CSSProperties}
          className="mt-4 text-[2.1rem] leading-[1.1] font-normal tracking-[-0.015em]"
        >
          {title}
        </h3>
        <p
          data-reveal
          style={{ "--d": "160ms" } as React.CSSProperties}
          className="mt-4 text-[1.1rem] leading-[1.55] text-ink-2"
        >
          {copy}
        </p>
      </div>
      <div className={`min-w-0 ${flip ? "lg:order-1" : ""}`}>{children}</div>
    </div>
  );
}

function Features() {
  return (
    <section id="features" className="mx-auto max-w-[76rem] px-5 py-16 sm:px-8">
      <Feature
        kicker="clove update"
        title={<>Up to date, with {em("your agent")} resolving the conflicts.</>}
        copy="Rebases a clone onto the latest base and reruns only the setup steps that changed. When the rebase stops on conflicts, your coding agent resolves them in the clone, from the CLI, the TUI or the app. Claude by default; Codex, or any command, through update.resolver."
      >
        <Window
          title="clove · update"
          src="/shots/tui-conflict.png"
          alt="The clove TUI offering to resolve rebase conflicts with Claude"
        />
      </Feature>
      <Feature
        flip
        kicker="clove prune · clove restore"
        title={<>Merged pull requests, {em("cleaned up.")}</>}
        copy="Clones whose pull request merged, squash merges included, are pruned by hand or automatically. A removed clone waits in the trash for a day, and clove restore brings it back with its uncommitted and ignored files and its checkpoints. A history keeps every removal, with the command to get the branch back."
      >
        <Window
          title="clove · trash"
          src="/shots/app-trash.png"
          alt="The clove app's trash: an auto-pruned clone and one an agent removed, each with a Restore button"
        />
      </Feature>
      <Feature
        kicker="clove prs"
        title={<>Pull requests that need you, {em("and your agents.")}</>}
        copy="Failing checks, requested changes, open review threads and conflicts show on the clone in the TUI and the app. clove prs lists them with the agent session that owns each clone. Claude Code and Pi are told on their next prompt or tool call, and once more when the PR is merged or closed."
      >
        <Term title="~/src/mono">
          <L>
            <Prompt cmd="clove" args="prs" />
          </L>
          <L at={250} c="var(--muted)">
            {"CLONE                      PR     NEEDS                    AGENT"}
          </L>
          <L at={350}>
            {"fix-cache-stampede         #1441  "}
            <span style={{ color: "var(--red)" }}>● CI failing in rust-linux</span>
            {"  ✻ claude 3c1f9a02"}
          </L>
          <L at={450}>
            {"feat-onboarding-checklist  #1450  "}
            <span style={{ color: "var(--muted)" }}>-</span>
            {"                        ✻ claude 7be04d11 "}
            <span style={{ color: "var(--bottle)" }}>●</span>
          </L>
          <L at={550}>
            {"chore-bump-vite            #1428  "}
            <span style={{ color: "var(--bottle)" }}>merged</span>
            {"                   -"}
          </L>
        </Term>
      </Feature>
      <Feature
        flip
        kicker="clove checkpoint · rewind · fork"
        title={<>Save a clone mid-work, {em("rewind or fork it.")}</>}
        copy="A checkpoint freezes a clone, uncommitted and ignored files included, in about 0.05s. clove rewind puts it back in about 1.5s, and clove fork starts new clones from it, so two agents can try two ideas from the same point."
      >
        <Term title="~/src/mono">
          <L>
            <Prompt cmd="clove" args="checkpoint feat-login before-refactor" />
          </L>
          <L at={250} c="var(--bottle)">
            ● feat-login@before-refactor saved in 0.05s
          </L>
          <L at={600}>
            <Prompt cmd="clove" args="fork feat-login feat-login-hooks" />
          </L>
          <L at={850} c="var(--bottle)">
            ● feat-login-hooks feat/login-hooks ready in 0.8s
          </L>
          <L at={1200}>
            <Prompt cmd="clove" args="rewind feat-login before-refactor" />
          </L>
          <L at={1450} c="var(--bottle)">
            ● feat-login@before-refactor restored in 1.4s
          </L>
          <L at={1550} c="var(--muted)">
            {"  · undo with `clove rewind feat-login before-rewind`"}
          </L>
        </Term>
      </Feature>
      <Feature
        kicker="clove agents install"
        title={<>Your {em("agents")} reach for clove on their own.</>}
        copy="One command teaches Claude Code, Codex, OpenCode and Pi to use clones. In repos clove manages, Claude Code and OpenCode use clones for their own worktrees, and OpenCode and Pi get clove_new, clove_list and clove_remove tools. After a clove upgrade, what it installed is brought up to date on the next run. Tools that create worktrees themselves, like T3 Code, make clones with clove new --path (macOS only for now)."
      >
        <Term title="~/src/mono">
          <L>
            <Prompt cmd="clove" args="agents install" />
          </L>
          <L at={250} c="var(--bottle)">
            ✓ Claude Code worktree hooks
          </L>
          <L at={400} c="var(--bottle)">
            ✓ Codex instructions
          </L>
          <L at={550} c="var(--bottle)">
            ✓ OpenCode plugin
          </L>
          <L at={700} c="var(--bottle)">
            ✓ Pi extension
          </L>
        </Term>
      </Feature>
      <Feature
        flip
        kicker="clove sessions"
        title={<>Every agent session, {em("linked to its clone.")}</>}
        copy="clove reads Claude Code, Codex, pi and Antigravity logs on your machine, and shows which sessions made or worked in each clone. Read one as a conversation, follow a live one as the agent writes, or resume it in a terminal. Nothing leaves your machine."
      >
        <Window
          title="clove · agent sessions"
          src="/shots/app-sessions.png"
          alt="The clove app's sessions page: a clone's agent sessions on the left, a conversation on the right"
        />
      </Feature>
      <Feature
        kicker="clove suggest"
        title={<>Setup steps, {em("learned from your agents.")}</>}
        copy="Agents in fresh clones keep building workspace packages, generating clients and installing stray projects by hand. clove reads their sessions, finds the fixes that showed up in more than one clone, and turns each into an [[add_step]] with its evidence. Ask an agent to tune clove and it tests them in a throwaway clone first."
      >
        <Term title="~/src/mono">
          <L>
            <Prompt cmd="clove" args="suggest" />
          </L>
          <L at={250} c="var(--muted)">
            mono: read 41 agent sessions that ran in 23 clones
          </L>
          <L at={450}>1. prisma-generate-packages-api high</L>
          <L at={550} c="var(--muted)">
            {"   ran ×6 npx prisma generate"}
          </L>
          <L at={650} c="var(--muted)">
            {"   after ×3 Error: Cannot find module '.prisma/client/default'"}
          </L>
          <L at={850}>2. build-api-deps high</L>
          <L at={950} c="var(--muted)">
            {"   ran ×4 pnpm --filter '@acme/api^...' build"}
          </L>
          <L at={1150} c="var(--bottle)">
            {'   [[add_step]] name = "build-api-deps" ...'}
          </L>
        </Term>
      </Feature>
      <Feature
        flip
        kicker="clove ps"
        title={<>What runs in a clone, {em("stopped before it goes.")}</>}
        copy="Shells, dev servers, editors and agents working in a clone, with the app they run under and their ports. Removing a clone stops them first; helpers like git's fsmonitor are stopped on their own."
      >
        <Term title="~/src/mono">
          <L>
            <Prompt cmd="clove" args="ps feat-login" />
          </L>
          <L at={250}>feat-login</L>
          <L at={350} c="var(--muted)">
            {"  PID    PROGRAM                 RUNS IN   PORTS  AGE"}
          </L>
          <L at={450}>{"  41208  zsh                     Ghostty          2h"}</L>
          <L at={550}>{"  41377  node (vite)             Ghostty   5173   2h"}</L>
          <L at={650}>{"  52110  claude                  Ghostty          40m"}</L>
          <L at={750} c="var(--muted)">
            {"  38841  git fsmonitor (helper)  no app           3d"}
          </L>
        </Term>
      </Feature>
      <Feature
        kicker="clove env · teardown"
        title={<>Every clone {em("on its own ports.")}</>}
        copy="Setup steps, clove run and your shell know which clone they're in: CLOVE_CLONE, CLOVE_BRANCH, a port offset no other clone has, and a CLOVE_ID that survives renames. A step's teardown stops what its setup started before the clone goes."
      >
        <Term title="~/src/mono.clove/feat-login/mono">
          <L>
            <Prompt cmd="clove" args="env" />
          </L>
          <L at={250}>{"export CLOVE_CLONE='feat-login'"}</L>
          <L at={300}>{"export CLOVE_ID='3fa2c91b'"}</L>
          <L at={350}>{"export CLOVE_PORT_OFFSET='20'"}</L>
          <L at={600}>
            <Prompt cmd="clove" args="rm feat-login" />
          </L>
          <L at={850} c="var(--muted)">
            {"  teardown services  docker compose -p clove-3fa2c91b down -v"}
          </L>
          <L at={1050} c="var(--bottle)">
            ✓ removed feat-login
          </L>
        </Term>
      </Feature>
      <Feature
        flip
        kicker="clove machines · clove on"
        title={<>Clones on {em("another computer.")}</>}
        copy="Keep the app on your laptop and the clones on a Linux box or another Mac. The app and the terminal UI switch machines from their sidebar; clove on lab runs any command there. It all goes over ssh with your own keys, and clove machines install sets clove up on the other side."
      >
        <Window
          title="clove · machines"
          src="/shots/app-machines.png"
          alt="The clove app showing a homelab machine in its sidebar, with the dialog to change its icon and colour"
        />
      </Feature>
      <Feature
        kicker="clove du"
        title={<>Disk usage, {em("shared blocks counted once.")}</>}
        copy="Clones share most of their blocks with the golden image, so their sizes add up to far more than the disk they take. clove du maps each image's blocks and counts each one once: the golden image, what each clone wrote, its checkpoints, the spare and the trash, with what removing each frees. Then it shows what a clone holds, node_modules and target included."
      >
        <Window
          title="clove · disk usage"
          src="/shots/disk-usage.png"
          alt="The clove app's Disk tab: a repo's total on disk, a chart of the golden image and each clone's own bytes, and what removing each frees"
        />
      </Feature>
    </section>
  );
}

/** Prior art, short: the full list lives in the README. */
const BUILT_ON: [string, string, string][] = [
  ["git worktree", "every clone is a regular one", "https://git-scm.com/docs/git-worktree"],
  [
    "APFS clonefile",
    "copies the image on macOS",
    "https://keith.github.io/xcode-man-pages/clonefile.2.html",
  ],
  [
    "btrfs snapshots",
    "make the clones on Linux",
    "https://btrfs.readthedocs.io/en/latest/Subvolumes.html",
  ],
];
const ALONGSIDE: [string, string, string][] = [
  [
    "worktrunk",
    "Worktrees for agents, copies ignored files file by file. Any file system.",
    "https://github.com/max-sixty/worktrunk",
  ],
  [
    "Grove",
    "The closest idea: a warm golden copy, cloned per workspace. macOS for now.",
    "https://github.com/chrisbanes/grove",
  ],
  [
    "rift",
    "Copy-on-write workspaces of your live working state, uncommitted changes included.",
    "https://github.com/anomalyco/rift",
  ],
  [
    "Conductor",
    "A worktree per agent, with a review UI clove doesn't have.",
    "https://www.conductor.build",
  ],
  [
    "container-use",
    "A container per agent, so processes and ports are isolated too.",
    "https://github.com/dagger/container-use",
  ],
];

function PriorArt() {
  return (
    <Beat
      id="prior-art"
      kicker="built on, and alongside"
      title={<>Built on git and {em("your file system.")}</>}
      copy="git and the file system do the heavy lifting. Other tools cover parts of this too, and some do them better."
    >
      <div className="grid gap-8 lg:grid-cols-[1fr_2fr]">
        <div>
          <p className="mb-3 font-mono text-[0.75rem] text-muted">built on</p>
          <div className="grid gap-3">
            {BUILT_ON.map(([name, what, href]) => (
              <a key={name} href={href} className="glass block px-5 py-3 no-underline">
                <div className="font-mono text-[1rem] text-ink">
                  <span className="text-bottle">✓</span> {name}
                </div>
                <div className="text-[0.85rem] text-muted">{what}</div>
              </a>
            ))}
          </div>
        </div>
        <div>
          <p className="mb-3 font-mono text-[0.75rem] text-muted">alongside</p>
          <div className="grid gap-3 sm:grid-cols-2">
            {ALONGSIDE.map(([name, what, href]) => (
              <a key={name} href={href} className="glass block px-5 py-3 no-underline">
                <div className="font-mono text-[1rem] text-ink">{name}</div>
                <div className="text-[0.85rem] leading-[1.45] text-ink-2">{what}</div>
              </a>
            ))}
            <a
              href="/docs/#prior-art"
              className="flex items-center px-5 py-3 font-mono text-[0.85rem] text-bottle"
            >
              the full list, with what each does better →
            </a>
          </div>
        </div>
      </div>
    </Beat>
  );
}

function Outro() {
  return (
    <footer className="mx-auto max-w-[76rem] px-5 pt-24 pb-16 text-center sm:px-8">
      <div
        data-reveal
        className="flex items-center justify-center gap-4 text-[4rem] tracking-[-0.03em] sm:text-[6rem]"
      >
        <Mark size={90} /> clove
      </div>
      <p
        data-reveal
        style={{ "--d": "100ms" } as React.CSSProperties}
        className="mt-2 text-[1.6rem] text-muted"
      >
        Worktrees, {em("ready in a second.")}
      </p>
      <div
        data-reveal
        style={{ "--d": "200ms" } as React.CSSProperties}
        className="mx-auto mt-10 max-w-[34rem] text-left"
      >
        <CopyCommand cmd={INSTALL} />
        <div className="mt-3">
          <InstallOptions />
        </div>
      </div>
      <div
        data-reveal
        style={{ "--d": "260ms" } as React.CSSProperties}
        className="mt-5 flex justify-center gap-2 font-mono text-[0.8rem] text-muted"
      >
        <span className="rounded-full border border-rule px-3 py-1">macOS</span>
        <span className="rounded-full border border-rule px-3 py-1">Linux</span>
      </div>
      <div className="mt-16">
        <FooterLinks />
      </div>
    </footer>
  );
}

/** The landing page's sections, for the rail on the right. */
const RAIL: [string, string][] = [
  ["clash", "the problem"],
  ["worktrees", "worktrees"],
  ["empty", "but empty"],
  ["hacks", "the hacks"],
  ["cost", "the cost"],
  ["golden", "golden image"],
  ["detect", "detection"],
  ["fresh", "always warm"],
  ["internals", "under the hood"],
  ["surfaces", "three ways in"],
  ["features", "features"],
  ["prior-art", "prior art"],
];

/** A quiet rail of dots: where you are on the page. Labels show on hover. */
function Rail() {
  return (
    <nav className="rail" aria-label="Sections">
      {RAIL.map(([id, label]) => (
        <a key={id} href={`#${id}`} data-toc={id} className="rail-dot">
          <span className="rail-label">{label}</span>
        </a>
      ))}
    </nav>
  );
}

export function App() {
  return (
    <>
      <Backdrop />
      <Nav />
      <Hero />
      <Rail />
      <VideoDialog />
      <main>
        <Beat
          id="clash"
          kicker="the problem"
          kickerColor="var(--red)"
          title={<>A few agents, {em("one checkout.")}</>}
          copy="Every agent works on its own branch. In one checkout, one switches branches under another, and your login fix lands on another agent's branch."
        >
          <Clash />
        </Beat>
        <Beat
          id="worktrees"
          kicker="the fix git already has"
          title={<>One worktree per branch, {em("one folder each.")}</>}
          copy="git worktree add gives every branch its own folder, all sharing one repository. Each agent works in its own, and nobody switches branches under anyone. A new one takes about a second."
        >
          <Worktrees />
        </Beat>
        <Beat
          id="empty"
          kicker="but"
          kickerColor="var(--red)"
          title="git worktree add starts empty."
          copy="A fresh worktree has the tracked files and nothing else: no dependencies, no dev shell, and none of your local files."
        >
          <Empty />
        </Beat>
        <Beat
          id="hacks"
          kicker="so your agent improvises"
          kickerColor="var(--peel)"
          title={<>Reinstall everything, or {em("hack around it.")}</>}
          copy="It reinstalls in every worktree, or gives up and reaches back into your main checkout. And the next agent rediscovers all of it, from scratch."
        >
          <Hacks />
        </Beat>
        <Beat
          id="cost"
          kicker="every new worktree"
          kickerColor="var(--peel)"
          title="Over a minute and gigabytes of disk, each time."
          copy="Measured on a monorepo with ~35k files, ~4.5k npm packages and a nix flake dev shell. Your laptop fan has opinions."
        >
          <Cost />
        </Beat>
        <Beat
          id="golden"
          kicker="how it works"
          title={<>One golden image. {em("Copy‑on‑write")} clones of it.</>}
          copy="The golden image is one worktree of your base branch, with everything installed and warmed, and kept fresh as the base moves. Each new worktree is a clone of it that shares every block until it changes, registered as a regular git worktree."
        >
          <Golden />
        </Beat>
        <Beat
          id="detect"
          kicker="detected, then configurable"
          title={<>Your toolchain, {em("found on its own.")}</>}
          copy="mise, direnv and nix, pnpm, bun, yarn, npm, deno, uv, Poetry, PDM, Bundler, Composer, Go, Gradle, Maven, .NET, Dart and Flutter, Mix, SwiftPM, CocoaPods, Zig and cargo, plus your local files like .env. Anything else is a step in .clove.toml, shared with your team."
        >
          <Detect />
        </Beat>
        <Beat
          id="fresh"
          kicker="always warm"
          title={<>Stays warm {em("on its own.")}</>}
          copy="Each time you fetch or pull, a background service checks the golden image. If a step's inputs changed on the base, it builds the next generation, rerunning only those steps. Existing clones keep working, untouched."
        >
          <Fresh />
        </Beat>
        <Beat
          id="internals"
          kicker="under the hood"
          title={<>What your file system {em("already does well.")}</>}
          copy="On macOS, each clone is an APFS disk image copied whole by a single clonefile call. On Linux, it's a btrfs snapshot, taken in a few milliseconds."
        >
          <Internals />
        </Beat>
        <Surfaces />
        <Features />
        <PriorArt />
      </main>
      <Outro />
    </>
  );
}

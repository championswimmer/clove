"""The repos the suite benchmarks, at pinned commits.

Each repo's setup starts from the steps `clove init` detects at that commit.
`drop` removes detected steps that fail or that contributors don't run, with
the reason. `override` changes fields of a detected step. `add` appends the
build and codegen steps the contributing guide runs before work, as clove
steps (`warm` in the golden image, `setup` in clones when a `watch` path
changed). Every contender runs the same list of commands; see harness.py.

`after_new` is for builds clove leaves to the developer (cargo, dotnet, mix,
gradle): `clove new` doesn't run them, so they run after it, timed with it.
Other contenders run them as part of the step list.

`check` is a quick command that proves the worktree is usable; it runs after
the timed part, and a failure marks the run failed.
"""

# A Python check: the package imports from this worktree. A venv copied from
# the main checkout can still point its editable install there.
IMPORTS_HERE = ("'import {mod} as m, os, sys; f = os.path.realpath(m.__file__);"
                " sys.exit(0 if f.startswith(os.path.realpath(os.getcwd())) else f\"imports from {{f}}\")'")

REPOS = {
    "next.js": {
        "url": "https://github.com/vercel/next.js",
        "commit": "7225f6786c09b75a375b15c3d26fb9afc970e86e",
        "why": "The largest JS monorepo here: pnpm workspaces and turbo, 35k tracked files.",
        "toolchains": ["pnpm", "turbo", "node"],
        # Local installs fetch the prebuilt SWC binary that `pnpm build` uses; CI=true skips it.
        "env": {"NEXT_SKIP_NATIVE_POSTINSTALL": "0"},
        "drop": {
            "cargo": "Turbopack's Rust workspace: its guide has contributors use the prebuilt SWC binary",
            "cargo-rspack": "same, for rspack",
            "cargo-scripts-send-trace-to-jaeger": "a tracing helper, not part of the setup",
        },
        "add": [{
            "name": "build",
            "warm": "pnpm build",
            "setup": "pnpm build",
            "watch": ["packages/", "turbo.json", "pnpm-lock.yaml"],
            "tool": "pnpm",
        }],
        "check": "pnpm exec tsc --version && test -d packages/next/dist",
    },
    "cal.com": {
        "url": "https://github.com/calcom/cal.com",
        "commit": "ae027bb70e694e2d2c44569f398d6cbcee0389b1",
        "why": "A yarn (Berry) monorepo whose install writes 5 GB: Prisma client, app-store CLI, platform types.",
        "toolchains": ["yarn", "prisma", "node"],
        "drop": {
            "bun-packages-embeds-embed-core": "a member of the yarn workspace with a stray bun.lock;"
            " bun install there reruns the root postinstall, which fails",
        },
        # Once, in the main checkout, as its README says. clove copies .env into
        # clones; the other contenders copy it too (see tools.py).
        "prepare": "cp .env.example .env"
                   " && sed -i.bak \"s|^NEXTAUTH_SECRET=.*|NEXTAUTH_SECRET=$(openssl rand -hex 32)|\" .env"
                   " && sed -i.bak \"s|^CALENDSO_ENCRYPTION_KEY=.*|CALENDSO_ENCRYPTION_KEY=$(openssl rand -hex 16)|\" .env"
                   " && rm .env.bak",
        "check": "test -d node_modules/.prisma/client && yarn tsc --version",
    },
    "typescript": {
        "url": "https://github.com/microsoft/TypeScript",
        "commit": "6327ae16673fe527482c24c37814a5b55162395d",
        "why": "npm, and its build of the compiler, which is now Go (TypeScript 7): 70k tracked files.",
        "toolchains": ["npm", "node", "go"],
        "add": [{
            "name": "build",
            "warm": "npx hereby local",
            "setup": "npx hereby local",
            "watch": ["src/", "Herebyfile.mjs", "scripts/", "package-lock.json"],
            "tool": "npm",
        }],
        "check": "built/local/tsc --version",
    },
    "monica": {
        "url": "https://github.com/monicahq/monica",
        "commit": "f88e53b46024e80eb7eb1ef1ac9470e530d5a7f0",
        "why": "A Laravel app: Composer for PHP, bun for the front end and a Vite build.",
        "toolchains": ["composer", "php", "bun"],
        "add": [{
            "name": "assets",
            "warm": "bun run build",
            "setup": "bun run build",
            "watch": ["resources/", "vite.config.js", "bun.lock", "package.json"],
            "tool": "bun",
        }],
        # Its README: copy .env.example and generate APP_KEY. The database steps need a server and are out.
        "prepare": "cp .env.example .env"
                   " && sed -i.bak \"s|^APP_KEY=.*|APP_KEY=base64:$(openssl rand -base64 32)|\" .env"
                   " && rm .env.bak",
        "check": "php artisan --version && test -f public/build/manifest.json",
    },
    "airflow": {
        "url": "https://github.com/apache/airflow",
        "commit": "d900cf21c2ca8bbba5da9b061d3fb12475d6f115",
        "why": "A Python monorepo on uv workspaces, with two React UIs, Go and Java SDKs: twelve steps over five tools.",
        "toolchains": ["uv", "pnpm", "npm", "go", "gradle"],
        # uv's own Python 3.12 on every machine: it ships headers (pykerberos
        # builds against them), and the newest system Python may be outside airflow's range.
        "env": {"UV_PYTHON": "3.12", "UV_PYTHON_PREFERENCE": "only-managed"},
        "add": [{
            "name": "ui-assets",
            "warm": "python3 scripts/ci/prek/compile_ui_assets.py",
            "setup": "python3 scripts/ci/prek/compile_ui_assets.py",
            "watch": ["airflow-core/src/airflow/ui/", "airflow-core/src/airflow/api_fastapi/auth/managers/simple/ui/"],
            "tool": "pnpm",
        }],
        # Imports airflow from this worktree, not the main checkout a copied venv may point to.
        "check": "uv run --no-sync python -c " + IMPORTS_HERE.format(mod="airflow")
                 + " && test -d airflow-core/src/airflow/ui/dist",
    },
    "poetry": {
        "url": "https://github.com/python-poetry/poetry",
        "commit": "3cc663a738522c90dc2b50fcadc74e39ada4b73a",
        "why": "Poetry's own repo: one `poetry install`, the small Python case.",
        "toolchains": ["poetry"],
        # clove sets this for Poetry steps; set for everyone so each worktree
        # gets its own .venv instead of one per path in ~/.cache/pypoetry.
        "env": {"POETRY_VIRTUALENVS_IN_PROJECT": "true"},
        "check": "poetry run python -c " + IMPORTS_HERE.format(mod="poetry.console"),
    },
    "mastodon": {
        "url": "https://github.com/mastodon/mastodon",
        "commit": "b883ea22f980049fbcde03bd4e4e82a7bc22470f",
        "why": "A Rails app: Bundler for 400 gems with native extensions, yarn for the front end.",
        "toolchains": ["bundler", "ruby", "yarn"],
        "check": "bundle check && test -d node_modules/vite",
    },
    "gitea": {
        "url": "https://github.com/go-gitea/gitea",
        "commit": "439598a5d2ee12ef4da4dad45f237343cee434c3",
        "why": "A Go server with a pnpm front end; `make build` compiles both.",
        "toolchains": ["go", "pnpm", "uv", "make"],
        "drop": {
            "direnv": "its .envrc loads a nix flake; the contributing guide doesn't need nix",
            "direnv-allow": "same",
            "direnv-exec": "same",
            "nix": "same",
        },
        "add": [{
            "name": "build",
            "warm": "make build",
            "setup": "make build",
            "watch": ["go.mod", "go.sum", "web_src/", "package.json", "pnpm-lock.yaml", "Makefile"],
            "tool": "go",
        }],
        "check": "./gitea --version",
    },
    "mockito": {
        "url": "https://github.com/mockito/mockito",
        "commit": "32938e6e79f1a650fff2ffe099a10b2c5cd7aee8",
        "why": "Java on Gradle, with its build cache on: a library most JVM projects test with.",
        "toolchains": ["gradle", "java"],
        # No Gradle or Kotlin daemons left between runs (see jellyfin).
        "env": {"ORG_GRADLE_PROJECT_kotlin.compiler.execution.strategy": "in-process"},
        "add": [{
            "name": "assemble",
            "warm": "./gradlew --no-daemon --quiet assemble",
            "watch": [],
            "tool": "gradle",
        }],
        "after_new": ["./gradlew --no-daemon --quiet assemble"],
        "check": "ls mockito-core/build/libs/*.jar >/dev/null",
    },
    "jellyfin": {
        "url": "https://github.com/jellyfin/jellyfin",
        "commit": "ce2884c0efbe3e973d757504a418900fc83671b5",
        "why": ".NET 10: `dotnet restore` and `dotnet build` of a 40-project solution.",
        "toolchains": ["dotnet"],
        # No packages.lock.json, so clove detects nothing. These are the guide's
        # two commands, as clove's dotnet toolchain would run them: restore in
        # every clone (obj/ holds absolute paths), build left to the developer.
        "add": [
            {"name": "dotnet-restore", "warm": "dotnet restore Jellyfin.slnx", "setup": "dotnet restore Jellyfin.slnx",
             "watch": [], "tool": "dotnet"},
            {"name": "dotnet-build", "warm": "dotnet build Jellyfin.slnx --no-restore", "watch": [], "tool": "dotnet"},
        ],
        "after_new": ["dotnet build Jellyfin.slnx --no-restore"],
        # No build servers: they outlive the build, keep compiling in the
        # background during the next contender's run, and warm up later runs.
        "env": {"DOTNET_CLI_TELEMETRY_OPTOUT": "1", "DOTNET_NOLOGO": "1", "DOTNET_CLI_USE_MSBUILD_SERVER": "0",
                "MSBUILDDISABLENODEREUSE": "1", "UseSharedCompilation": "false"},
        "check": "test -f Jellyfin.Server/bin/Debug/net10.0/jellyfin.dll",
    },
    "livebook": {
        "url": "https://github.com/livebook-dev/livebook",
        "commit": "a1cef4e603f71bcd2493928fc52630cabd818cc7",
        "why": "An Elixir/Phoenix app: Mix deps and compile, and assets built with a bun Mix fetches itself.",
        "toolchains": ["mix", "elixir", "bun"],
        "drop": {
            "mix-iframe": "a separate app for the iframe server; `mix setup` doesn't touch it",
            "mix-proto": "protobuf definitions; `mix setup` doesn't touch them",
            "cargo-rel-app-src-tauri": "the desktop app's Rust build, which its guide doesn't ask for",
            "bun-assets": "runs before `mix deps.get` and fails: assets/package.json points into deps/."
            " `mix assets.setup` (added below) runs the same bun install after the deps",
        },
        "add": [{
            "name": "assets",
            "warm": "mix assets.setup",
            "setup": "mix assets.setup",
            "watch": ["assets/"],
            "tool": "mix",
        }],
        "after_new": ["mix compile"],
        "check": "test -d _build/dev/lib/livebook",
    },
    "zed": {
        "url": "https://github.com/zed-industries/zed",
        "commit": "fff0e178b4936f6753de84bff4213ad768ba6f22",
        "why": "A large Rust workspace: a 20 GB target/ that cargo rebuilds incrementally.",
        "toolchains": ["cargo", "rust"],
        # Detected: `cargo build --workspace --all-targets`. Its docs build with
        # `cargo run`, i.e. the default member, crates/zed.
        "override": {"cargo": {"warm": "cargo build"}},
        "drop": {
            "pnpm-script-danger": "Danger, run in CI only; pnpm stops on its unapproved build scripts",
            "uv-script-update_top_ranking_issues": "a maintainer script, not part of the setup",
        },
        "after_new": ["cargo build"],
        "check": "test -x target/debug/zed",
        # One build is 10 to 20 min; see docs/benchmarks.md.
        "runs": 3,
        "warmup": 0,
        "diagnose_cargo": True,
    },
}

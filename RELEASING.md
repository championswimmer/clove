# Releasing

Tag a commit on `main` that passed CI, and push the tag:

```sh
git fetch origin
git tag -m v0.2.0 v0.2.0 origin/main
git push origin v0.2.0
```

The tag sets the version. Each build job stamps it into `Cargo.toml` and the clove crates' lockfile entries first (`scripts/ci/set-version.sh`), so a release needs no version-bump PR. Tags are signed here, so `-m` is required. A tag that isn't a version (`v1.2`) fails the release.

The `version` in `Cargo.toml` on `main` is only what builds from source report. Bump it when convenient; nothing waits on it.

`.github/workflows/release.yml` then builds the CLI for macOS (arm64, Intel) and Linux (arm64, x86_64), publishes a GitHub release with `checksums.txt`, and renders `packaging/homebrew/clove.rb.in` into `Formula/clove.rb` in [pierre-borckmans/homebrew-tap](https://github.com/pierre-borckmans/homebrew-tap). It pushes with the `TAP_DEPLOY_KEY` secret, a write deploy key on the tap.

The `app-linux` job builds the desktop app for Linux (`.deb` and `.AppImage`, x86_64 and aarch64, unsigned) and uploads its artifacts to the GitHub release. It needs no secrets.

## npm

The `npm` job publishes `@pborck/clove`, a small launcher, and one package per platform (`@pborck/clove-darwin-arm64`, `-darwin-x64`, `-linux-arm64`, `-linux-x64`) that it pulls in as an optional dependency. `scripts/npm/assemble.mjs` builds them from the release tarballs, so the macOS binaries keep their signature. A prerelease tag publishes under the `next` dist-tag.

It publishes with npm trusted publishing: no token, and provenance comes from the workflow. Trusted publishing only works for packages that exist, so the first publish is by hand:

1. `npm login` as `pborck`.
2. `scripts/npm/assemble.mjs <tag> <assets-dir> <out-dir>` on a release's assets (`gh release download <tag> -p 'clove-v*.tar.gz' -p checksums.txt -D <assets-dir>`), then `npm publish <out-dir>/<pkg> --access public` for each `clove-*` package, then `clove`.
3. On npmjs.com, for each of the five packages: Settings, Trusted publisher, GitHub Actions, repository `pierre-borckmans/clove`, workflow `release.yml`.
4. Set the repo variable: `gh variable set NPM_PUBLISH -b true -R pierre-borckmans/clove`.

`scripts/npm/dry-run.sh v0.1.32` assembles and packs a published release, installs it into a temp prefix and runs `clove --version`. It publishes nothing.

## Signing (macOS)

With these repository secrets set, the release signs the macOS CLI with Developer ID and sends it to Apple's notary service, and the `app` job builds the Mac app (universal, signed, notarized, stapled `.dmg`) and uploads it to the GitHub release. Without them, the CLI keeps its ad-hoc signature and the `app` and `cask` jobs are skipped.

Apple's queue never holds the release. The CLI and formula go out as soon as the binaries are signed: a bare binary can't carry a stapled ticket, so macOS looks it up online on first run. The `notarized` job then waits for Apple's verdicts and fails if one is a rejection; it asks Apple's web API from Linux, so it doesn't queue for a macOS runner. The `app` job starts after the release, waits for Apple as long as it takes (first submissions from a new team took over an hour), then attaches the `.dmg` to the release.

The `cask` job waits for both `app` and `app-linux`, renders `packaging/homebrew/clove-app.rb.in` with the `.dmg` and both AppImages into `Casks/clove-app.rb` in the tap, and marks the release latest. If `app-linux` failed, it still publishes the cask, with Linux left on the AppImages of the cask it replaces (`scripts/ci/render-cask.sh`), so a Linux build can't hold up the Mac release and Linux installs don't see an update they can't download. If `app` failed, nothing is published and the previous cask stays.

| Secret | What |
|---|---|
| `APPLE_CERTIFICATE` | Developer ID Application certificate and key, `.p12`, base64 |
| `APPLE_CERTIFICATE_PASSWORD` | the `.p12` password |
| `APPLE_TEAM_ID` | team ID from Membership details |
| `APPLE_API_KEY_ID` | App Store Connect API key ID (Developer role) |
| `APPLE_API_ISSUER` | its issuer ID |
| `APPLE_API_KEY` | the `.p8` file's contents |

Helpers: `scripts/ci/import-cert.sh` (temporary keychain, exports `SIGN_ID`) `scripts/ci/notarize.sh` (submits, waits, prints Apple's log on rejection) and `scripts/ci/notary-wait.py` (waits through the web API, from any OS; needs `openssl`).

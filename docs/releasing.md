# Releasing

People install the engine with one command:

```sh
curl -fsSL https://github.com/Rffsilva/Cubiq-Engine/releases/latest/download/install.sh | sh
```

That script downloads a prebuilt binary from this repo's GitHub releases.
This page is for whoever makes those releases.

## Cut a release

From an up-to-date `main` with nothing uncommitted:

```sh
scripts/release.sh 0.1.0
```

It sets `version` in `[workspace.package]` of `Cargo.toml`, refreshes
`Cargo.lock`, checks that nothing games rely on is gone and writes
`compat/contract.json` for this release (it builds the engine for that; see
[compatibility.md](compatibility.md)), commits "Release v0.1.0" and creates the tag `v0.1.0`. It
does not push. It prints the push command; run it:

```sh
git push origin HEAD v0.1.0
```

Pushing the tag starts the Release workflow. Watch it under the repo's
Actions tab, or with `gh run watch`.

## What the workflow does

`.github/workflows/release.yml`, on any pushed tag starting with `v`:

1. Builds `cubiq` on macOS 15 (Apple Silicon), Windows Server 2025
   (x86_64, MSVC, C runtime linked in statically by `.cargo/config.toml`)
   and Ubuntu 24.04 (x86_64) with `cargo build --release -p voxel-app
   --locked`, strips it (not on Windows), signs and notarizes the Mac
   build if the secrets are there (below), and runs `cubiq --version`.
2. Runs `cubiq selftest`. Linux uses lavapipe, a software GPU, and must
   pass. Hosted Macs and Windows runners may have no GPU (Windows usually
   offers WARP, its software Direct3D 12); exit code 2 (no adapter) is a
   warning there, not a failure.
3. Packs `voxel-<tag>-macos-arm64.tar.gz`,
   `voxel-<tag>-windows-x86_64.zip` and
   `voxel-<tag>-linux-x86_64.tar.gz` with `scripts/make-archive.sh`. Each
   holds `bin/cubiq` (`bin/cubiq.exe` on Windows), `README.md`, `VERSION`
   and `docs/` (START_HERE.md, the docs folder, the agent guide and the
   scripting reference).
4. Plays the games of every older release and the studio's games with the
   new Linux build (`scripts/old-games.sh`). A game that worked with its
   old engine and fails with this one stops the release; the run's summary
   names it.
5. Writes `SHA256SUMS` and creates the GitHub release with generated
   notes, attaching the three archives, `SHA256SUMS`, `install.sh` and
   `install.ps1` (the Windows installer). `cubiq package --platform
   windows` on a Mac downloads the Windows archive of its own version, so
   every release needs the Windows build.

If a build fails or an older game breaks, nothing is published. Fix it, then delete the tag and
tag again (see Rollback).

## Prerelease or latest

A tag with a dash, like `v0.2.0-rc.1`, becomes a prerelease. Anything else
becomes a normal release and GitHub marks it "latest". The workflow creates
the release as a draft and makes it public (and "latest") only once every
file is attached, so the install command never meets an empty release.

The installer takes the newest release of either kind that already has the
files for its platform, so a prerelease reaches everyone who installs after
it. To hold one back, tell people to
pin a version:

```sh
curl -fsSL https://github.com/Rffsilva/Cubiq-Engine/releases/latest/download/install.sh | sh -s -- --version v0.1.0
```

## Test the installer without publishing

Build an archive from a local binary and serve it:

```sh
cargo build --release -p voxel-app
mkdir -p /tmp/rel/v0.0.0-test
scripts/make-archive.sh v0.0.0-test linux-x86_64 target/release/cubiq /tmp/rel/v0.0.0-test
(cd /tmp/rel/v0.0.0-test && sha256sum -- *.tar.gz > SHA256SUMS)   # shasum -a 256 on a Mac
(cd /tmp/rel && python3 -m http.server 8765) &

mkdir -p /tmp/fakehome
HOME=/tmp/fakehome VOXEL_HOME=/tmp/fakehome/.voxel \
VOXEL_RELEASE_BASE=http://127.0.0.1:8765 VOXEL_VERSION=v0.0.0-test \
  sh scripts/install.sh
```

Use `macos-arm64` for the platform on a Mac. Add `--uninstall` to undo.
`HOME` points at a scratch folder so your own shell files are not changed.
Run `shellcheck scripts/install.sh scripts/make-archive.sh scripts/release.sh`
after editing them.

## Rollback

To withdraw a bad release, delete the release and its tag:

```sh
gh release delete v0.1.0 --yes --cleanup-tag
git tag -d v0.1.0
```

Installs then fall back to the next newest release. Anyone who already
installed keeps the bad one until they run the installer again. Prefer
releasing a fixed `v0.1.1` over reusing a version number. To reuse one
anyway, delete as above, then tag and push again.

## Signing the macOS binary

The workflow signs the Mac build with an Apple Developer ID and has Apple
notarize it (`scripts/sign-macos.sh`) when the repository has these five
secrets. Set them yourself on GitHub, under Settings > Secrets and
variables > Actions > New repository secret. Never put them in the repo or
in a chat.

| Secret | What it is |
|---|---|
| `MACOS_CERTIFICATE` | The certificate with its private key. In Keychain Access > My Certificates, right-click "Developer ID Application: ..." > Export, save it as a `.p12` with a password, then copy it as text: `base64 -i cert.p12 \| pbcopy`. Delete the file afterwards |
| `MACOS_CERTIFICATE_PASSWORD` | The password chosen for the `.p12` |
| `APPLE_ID` | The Apple account's email |
| `APPLE_TEAM_ID` | The 10-character Team ID from developer.apple.com/account |
| `APPLE_APP_PASSWORD` | An app-specific password from account.apple.com |

With none of them set, the release is made with an unsigned Mac build and
a warning. With only some, or if Apple refuses the program, the release
stops. Renew the certificate secret when the certificate expires.

To test the secrets without publishing, run the "Check Mac signing" workflow
(`.github/workflows/check-signing.yml`) from the Actions page. It signs a tiny
program with the same script. Do this after changing a secret.

Only apps can carry Apple's approval inside them; for a bare program like
`cubiq`, the Mac asks Apple online the first time it runs.

An unsigned build is fine for the curl install: curl does not mark
downloads with the quarantine flag, and the installer also clears it. An
unsigned `.tar.gz` downloaded with a browser is refused by macOS; run
`xattr -dr com.apple.quarantine <folder>`, or use the installer.

## Release from GitHub's website instead

No terminal needed: on the repo's Releases page choose "Draft a new release",
type a new tag such as `v0.1.0`, pick the branch to release, set the label to
"Pre-release", and publish. That creates the tag, which starts the same
workflow; it adds the downloads to the release you made (about 40 minutes)
and then makes it the latest release. Published as "Latest" straight away,
`releases/latest/download/install.sh` answers 404 until the files are up. Bump the version in `Cargo.toml` first so
`cubiq --version` matches.

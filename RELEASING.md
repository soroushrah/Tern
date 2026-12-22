# Releasing Tern

Tern (the native app in `native/`) updates itself from this repo's GitHub Releases.
A release is made by creating a version tag. Pushing code never releases anything.

## How it works

1. Work is pushed to a branch as usual. Nothing is built or released on push.
2. A maintainer creates a tag that starts with `v` and a number, such as `v0.1.2`.
3. The tag starts the **Release Tern** workflow (`.github/workflows/release-native.yml`) on a GitHub macOS runner. It:
   - takes the version from the tag (`v0.1.2` builds version 0.1.2; nobody edits `Cargo.toml` by hand),
   - builds `Tern.app` and the installer (`native/scripts/make-installer.sh`),
   - packages `Tern-<version>.zip`, `.pkg`, `.dmg` and `latest.json` (`native/scripts/package-release.sh`), plus `Tern.dmg` and
     `Tern.pkg` under fixed names, so `releases/latest/download/Tern.dmg` (the website's button) is always the newest,
   - attaches them to the release for that tag.
4. Every installed Tern checks `releases/latest/download/latest.json` at launch and every 4 hours.
   When the version there is newer, a card offers it with the release notes. The update waits until Claude
   has finished its turn, checks the download (checksum, bundle id, version, signature), replaces the app and restarts it.
   Users can also check at once: Tern menu → Check for Updates…, Settings → Updates, or Search Everywhere → "updates".

Tests run on every pull request, and a release build on every pull request and every push to `main` (`.github/workflows/ci.yml`), so a tag
ships tested code that builds for release. On `main` that release build also saves the build cache, so a release only
compiles Tern itself (a few minutes).

Only tags matching `v*` start a build. Only maintainers can create them (see "Repository rules" below).

## The automatic way (a pull request releases itself)

Once set up (below), a builder's work ends at "push and open the pull request"; the rest happens on GitHub:

1. The pull request carries the new version: `version` in `native/Cargo.toml` (and `Cargo.lock`) and the same version
   in `native/manual/CHECKED`. Its description may have a `## Release notes` section: its lines starting with `- `
   become the release notes (else the commit messages since the last version do).
2. CI runs (`ci.yml`: tests on Mac, Linux Intel and Linux ARM, and the release build).
3. **Merge the owner's pull requests** (`.github/workflows/auto-merge.yml`) merges it when CI is green, only if the
   owner opened it from a branch of this repository, it is not a draft, it targets `main` and its last commit is the
   one CI tested. Anyone else's pull request waits for the owner's approval; a draft waits until it is marked ready.
4. **Release a new version** (`.github/workflows/auto-release.yml`) sees on `main` a version newer than every `v*`
   tag, checks it as `release.sh` does (a version, `CHECKED` matches) and pushes `v<version>`.
5. That tag starts **Release Tern** (`release-native.yml`), as before.

A merge without a new version releases nothing. Without the setup both workflows do nothing and say so.

### Setting it up (the owner, once)

Why a token: GitHub's own auto-merge waits for a required review even when the person who turned it on may bypass it,
and a merge or tag pushed with a workflow's own token starts no other workflow. The owner's fine-grained token is
already the repository admin on both rulesets' bypass lists, so no bypass list changes.

1. Settings → Rules → Rulesets → **Protect main** → "Require a pull request before merging" → Required approvals **1**
   → Save changes. (Bypass list stays: Repository admin, Always allow.)
2. Settings → Rules → Rulesets → New ruleset → **New branch ruleset**: name **CI must pass**, Enforcement **Active**,
   Bypass list **empty**, Target branches → Add target → **Include default branch**; rule **Require status checks to
   pass** → Add checks: `test`, `test-linux (ubuntu-24.04)`, `test-linux (ubuntu-24.04-arm)`, `release-build` (leave
   "Require branches to be up to date" off) → Create.
3. Profile picture → Settings → Developer settings → Personal access tokens → **Fine-grained tokens** → Generate new
   token: name **Tern release**, expiration of your choice, Repository access **Only select repositories → Tern**,
   Permissions → Repository: **Contents: Read and write**, **Pull requests: Read and write** → Generate → copy it.
4. Tern → Settings → Environments → **release** (New environment if it is not there; GitHub makes an empty one the
   first time a workflow names it) → Deployment branches and tags → **Selected branches and tags** → Add rule **main**
   → Environment secrets → Add secret **RELEASE_TOKEN** = the token.
5. Nothing else: "Release tags" stays as it is; Actions → Fork pull request workflows stay at their defaults (a fork's
   pull request runs with a read-only token and no secrets).

After step 1 a merge by hand needs `gh pr merge --admin` (a plain merge is refused while the review is missing).

### Renewing the token

When it expires, the two workflows fail with a 401 ("Bad credentials") and nothing merges or releases by itself
(releasing by hand still works). Profile picture → Settings → Developer settings → Personal access tokens →
Fine-grained tokens → **Tern release** → **Regenerate token** (choose the new expiration) → copy it → Tern → Settings →
Environments → **release** → RELEASE_TOKEN → **Update** → paste. A pull request whose CI already ran green can be merged
by re-running its CI, or by hand; a merged version that was not tagged: Actions → Release a new version → Run workflow.

## Making a release by hand

**First, always:**
- Check every new or changed feature against [REGRESSIONS.md](REGRESSIONS.md).
- Update Claude's manual, `native/manual/*.md`, which Claude in Tern reads with `tern_help`. Every new or changed feature
  goes in its topic: what the user sees, how to reach it, limits, remote behaviour, and what Claude can do. Then write the
  new version in `native/manual/CHECKED`. The release script and the release build stop if `CHECKED` is not the version
  being released.

Pick one way.

**On github.com**
1. Open **Releases → Draft a new release**.
2. In **Choose a tag**, type the new version (for example `v0.1.2`) and choose **Create new tag on publish**.
3. Set **Target** to the branch with the code to ship.
4. Write what's new, one change per line starting with `- `. Tern shows these lines in its update card.
   Leave it empty to use the commit messages since the previous version.
5. Click **Publish release**. The build starts within seconds; follow it in the **Actions** tab.

**With the GitHub CLI**
```sh
gh release create v0.1.2 --target feature/native --title "Tern 0.1.2" --notes "- What changed"
```

**With git**
```sh
git tag v0.1.2
git push origin v0.1.2
```
The release notes are then the commit messages since the previous tag.

**With the helper script**
`native/scripts/release.sh` picks the next version (`patch`, `minor`, `major` or a number), asks for the notes,
commits the version in `Cargo.toml` (unless it is already that version), and pushes an annotated tag. `--local` builds
and publishes from your own Mac instead.

## Rules for versions

- Use [semantic versions](https://semver.org): `v1.2.3`. A tag like `v0.2.0-beta.1` builds a pre-release,
  which Tern does not offer as an update.
- Each version is published once. If a build fails, fix the problem and release the next number,
  or re-run the failed workflow from the Actions tab.
- The release notes come from, in order: the release description on GitHub, the tag message, the commit messages.
  Write commit messages that read as a change a user would notice.

## Installing on a new Mac

Download `Tern-<version>.pkg` from the [latest release](https://github.com/tern-ide/Tern/releases/latest) and open it.
The app is not notarized, so the first launch may need right-click → **Open**. After that, Tern updates itself.

The builds are for Apple silicon Macs (M1 and newer).

## Repository rules

Set in **Settings → Rules → Rulesets**:

- **Protect main:** changes arrive through pull requests (with the automatic way: one approving review); it cannot be
  deleted or force-pushed. Repository admins can bypass.
- **CI must pass** (with the automatic way): `main` takes only pull requests whose CI is green, for everyone, with no
  bypass.
- **Release tags (`v*`):** only repository admins can create, move or delete them, so only maintainers (and the
  owner's token in the `release` environment) can ship a release.

## Testing a release without GitHub

`native/src/core/update.rs` has a test that builds a release zip and `latest.json`, then checks, downloads and verifies it.
To try the whole update in a running app, point it at a local feed:
```sh
TERN_UPDATE_FEED=file:///path/to/latest.json TERN_AUTO_UPDATE=1 /path/to/Tern.app/Contents/MacOS/Tern
```
Use a copy of the app in a scratch folder, plus `TERN_NATIVE_STATE=/tmp/state.json` so your real sessions are not used.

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

Tests run on every pull request and every push to `main` (`.github/workflows/ci.yml`), so a tag ships tested code.
That workflow also keeps the build cache warm, so a release build only compiles Tern itself (a few minutes).

Only tags matching `v*` start a build. Only maintainers can create them (see "Repository rules" below).

## Making a release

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
commits the version in `Cargo.toml`, and pushes an annotated tag. `--local` builds and publishes from your own Mac instead.

## Rules for versions

- Use [semantic versions](https://semver.org): `v1.2.3`. A tag like `v0.2.0-beta.1` builds a pre-release,
  which Tern does not offer as an update.
- Each version is published once. If a build fails, fix the problem and release the next number,
  or re-run the failed workflow from the Actions tab.
- The release notes come from, in order: the release description on GitHub, the tag message, the commit messages.
  Write commit messages that read as a change a user would notice.

## Installing on a new Mac

Download `Tern-<version>.pkg` from the [latest release](https://github.com/soroushrah/Tern/releases/latest) and open it.
The app is not notarized, so the first launch may need right-click → **Open**. After that, Tern updates itself.

The builds are for Apple silicon Macs (M1 and newer).

## Repository rules

Set in **Settings → Rules → Rulesets**:

- **main:** changes arrive through pull requests; it cannot be deleted or force-pushed. Repository admins can bypass.
- **Release tags (`v*`):** only repository admins can create, move or delete them, so only maintainers can ship a release.

## Testing a release without GitHub

`native/src/core/update.rs` has a test that builds a release zip and `latest.json`, then checks, downloads and verifies it.
To try the whole update in a running app, point it at a local feed:
```sh
TERN_UPDATE_FEED=file:///path/to/latest.json TERN_AUTO_UPDATE=1 /path/to/Tern.app/Contents/MacOS/Tern
```
Use a copy of the app in a scratch folder, plus `TERN_NATIVE_STATE=/tmp/state.json` so your real sessions are not used.

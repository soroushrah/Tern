#!/usr/bin/env python3
"""Merges the owner's tested pull request and publishes the files its CI run built. Compiles nothing, runs no code of the
pull request (it only reads files), and is itself always main's copy (.github/workflows/publish.yml).

  publish.py <commit CI tested | pull request number>

1. The pull request: the owner's, from a branch of this repository, ready, into main, still at the tested commit.
2. A version newer than every v* tag: the run's files are fetched and checked, and the merge must give the tested tree.
3. It merges; the merged tree is compared again; the tag, latest.json, checksums, notes; the release.
Run again for a pull request that is merged already, it only publishes what is missing. A published version is never
touched. Needs GH_TOKEN (the owner's), RUNS_TOKEN (reads runs and artifacts), REPO, OWNER, and a full clone as the folder.
"""
import datetime, hashlib, json, os, pathlib, re, subprocess, sys, time

REPO, OWNER = os.environ["REPO"], os.environ["OWNER"]
VERSION = re.compile(r"\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?")
DIST = pathlib.Path(os.environ.get("DIST", "dist"))


def run(*a, check=True, token=None):
    env = {**os.environ, **({"GH_TOKEN": token} if token else {})}
    r = subprocess.run(a, capture_output=True, text=True, env=env)
    if check and r.returncode:
        stop(f"{' '.join(a[:3])}: {(r.stderr or r.stdout).strip()}")
    return r.stdout.strip() if r.returncode == 0 else None


def api(path, token=None):
    return json.loads(run("gh", "api", f"repos/{REPO}/{path}", token=token))


def nothing(why):
    print(f"::notice::{why}")
    sys.exit(0)


def stop(why):
    print(f"::error::{why}")
    sys.exit(1)


def order(v):
    """1.2.3-beta.1 comes before 1.2.3."""
    core, _, pre = v.partition("-")
    return [int(x) for x in core.split(".")], not pre, [(x.isdigit(), int(x) if x.isdigit() else 0, x) for x in pre.split(".")]


def show(commit, path):
    return run("git", "show", f"{commit}:{path}")


def tree(commit):
    return run("git", "rev-parse", f"{commit}^{{tree}}")


def find_pull(arg):
    if re.fullmatch(r"\d{1,9}", arg):
        return api(f"pulls/{arg}")
    if not re.fullmatch(r"[0-9a-f]{40}", arg):
        stop(f"{arg} is neither a commit nor a pull request's number")
    hits = [p for p in api(f"commits/{arg}/pulls") if p["head"]["sha"] == arg]
    hits.sort(key=lambda p: p["state"] != "open")
    return api(f"pulls/{hits[0]['number']}") if hits else nothing(f"No pull request has {arg} as its last commit")


def the_run(sha):
    """The green CI run of exactly this commit, started by the owner on a branch of this repository."""
    runs = api(f"actions/workflows/ci.yml/runs?head_sha={sha}&event=pull_request&status=success", os.environ["RUNS_TOKEN"])["workflow_runs"]
    ours = [r for r in runs if r["head_sha"] == sha and r["conclusion"] == "success" and r["event"] == "pull_request"
            and (r["head_repository"] or {}).get("full_name") == REPO and r["actor"]["login"] == OWNER and r["triggering_actor"]["login"] == OWNER]
    return max(ours, key=lambda r: r["id"])["id"] if ours else None


def new_version(commit, merged):
    """The version this commit would release, or None. A tag on the merged commit itself: publishing had only begun."""
    v = re.search(r'^version = "(.*)"', show(commit, "native/Cargo.toml"), re.M).group(1)
    tags = [t[1:] for t in run("git", "tag", "-l", "v*").split() if VERSION.fullmatch(t[1:])]
    if v in tags:
        return v if merged and run("git", "rev-parse", f"v{v}^{{commit}}") == merged else None
    if not VERSION.fullmatch(v):
        stop(f"native/Cargo.toml's version {v} is not a version like 1.2.3")
    if tags and order(v) <= max(map(order, tags)):
        return None
    if "".join(show(commit, "native/manual/CHECKED").split()) != v:
        stop(f"native/manual/CHECKED is not {v}: check every topic of native/manual against this release, then write {v} there")
    return v


def fetch_files(run_id, v):
    """The run's artifacts in DIST, each file there and whole. Returns the tree the run tested."""
    trees = set()
    DIST.mkdir(parents=True)
    for name in ("app", "servers"):
        run("gh", "run", "download", str(run_id), "-R", REPO, "-n", name, "-D", str(DIST), token=os.environ["RUNS_TOKEN"])
        trees.add((DIST / "tree").read_text().strip())
        (DIST / "tree").unlink()
    if len(trees) != 1:
        stop("The Mac and the Linux files come from different trees: nothing published")
    want = {f"Tern-{v}.zip", f"Tern-{v}.pkg", f"Tern-{v}.dmg", "latest.json", "install-server.sh",
            "tern-server-linux-x86_64.tar.gz", "tern-server-linux-aarch64.tar.gz"}
    have = {p.name for p in DIST.iterdir()}
    if have != want:
        stop(f"The run's files are not those of {v}: missing {sorted(want - have)}, not expected {sorted(have - want)}")
    j = json.loads((DIST / "latest.json").read_text())
    if j["version"] != v or j["sha256"] != sha256(DIST / f"Tern-{v}.zip"):
        stop(f"latest.json does not fit Tern-{v}.zip: nothing published")
    return trees.pop()


def sha256(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()


def notes_for(pull, merged, v):
    """The pull request's "## Release notes" lines, else the commit messages since the last version."""
    on, lines = False, []
    for line in (pull["body"] or "").replace("\r", "").split("\n"):
        if line.startswith("## "):
            on = line.startswith("## Release notes")
        elif on and line.startswith("- "):
            lines.append(line)
    if not lines:
        last = run("git", "describe", "--tags", "--abbrev=0", "--match", "v*", f"{merged}^", check=False)
        log = run("git", "log", "--no-merges", "--format=- %s", f"{last}..{merged}" if last else merged, "--", "native")
        lines = log.split("\n")[:30] if log else [f"Tern {v}"]
    return "\n".join(lines) + "\n"


def finish_files(v, notes):
    """latest.json with the notes and the servers, the checksums, and the files under their fixed names."""
    for ext in ("dmg", "pkg"):
        (DIST / f"Tern.{ext}").write_bytes((DIST / f"Tern-{v}.{ext}").read_bytes())
    j = json.loads((DIST / "latest.json").read_text())
    j["notes"], j["date"], j["server"] = notes.strip(), datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d"), {}
    for arch in ("aarch64", "x86_64"):
        f = DIST / f"tern-server-linux-{arch}.tar.gz"
        j["server"][f"linux-{arch}"] = {"url": f"https://github.com/{REPO}/releases/download/v{v}/{f.name}", "sha256": sha256(f)}
        (DIST / f"{f.name}.sha256").write_text(sha256(f) + "\n")
    (DIST / "latest.json").write_text(json.dumps(j, indent=2))


def release_of(tag):
    r = subprocess.run(["gh", "release", "view", tag, "-R", REPO, "--json", "isDraft"], capture_output=True, text=True)
    if r.returncode and "release not found" not in r.stderr:
        stop(f"Could not ask for {tag}'s release: {r.stderr.strip()}")   # never taken for "not published yet"
    return json.loads(r.stdout) if r.returncode == 0 else None


def main():
    pull = find_pull(sys.argv[1])
    n, sha, merged = pull["number"], pull["head"]["sha"], pull["merge_commit_sha"] if pull["merged"] else None
    print(f"#{n} by {pull['user']['login']}, {pull['state']}, draft {pull['draft']}, into {pull['base']['ref']}, head {sha}")
    if pull["user"]["login"] != OWNER:
        nothing(f"#{n} is not the owner's: it waits for the owner")
    if (pull["head"]["repo"] or {}).get("full_name") != REPO:
        nothing(f"#{n} comes from a fork: it waits for the owner")
    if pull["base"]["ref"] != "main":
        nothing(f"#{n} does not go into main: left alone")
    if not merged and pull["state"] != "open":
        nothing(f"#{n} was closed without a merge")
    if not merged and pull["draft"]:
        nothing(f"#{n} is a draft: not merged until it is marked ready")
    if len(sys.argv[1]) == 40 and sys.argv[1] != sha:
        nothing(f"#{n} has a newer commit than the one tested: its own CI run decides")
    run_id = the_run(sha) or nothing(f"The owner has no green CI run for {sha}: nothing merged or published")

    run("git", "fetch", "--force", "--tags", "origin", "+refs/heads/main:refs/remotes/origin/main", f"+refs/pull/{n}/head:refs/pull/{n}/head")
    if run("git", "rev-parse", f"refs/pull/{n}/head") != sha:
        nothing(f"#{n} has a newer commit than the one tested: its own CI run decides")
    v = new_version(merged or sha, merged)
    if v and (r := release_of(f"v{v}")) and not r["isDraft"]:
        nothing(f"Tern {v} is published already: left as it is")
    if v:
        tested = fetch_files(run_id, v)
        result = tree(merged) if merged else (run("git", "merge-tree", "--write-tree", "refs/remotes/origin/main", sha, check=False) or "").split("\n")[0]
        if result != tested:
            stop(f"Nothing published: the merge of #{n} gives tree {result or '(a conflict)'}, CI tested {tested}. "
                 + (f"Tern {v} needs a new pull request with its own CI run" if merged else "main moved on: press Update branch on the pull request, its new CI run goes on by itself"))
    if not merged:
        run("gh", "pr", "merge", str(n), "-R", REPO, "--merge", "--admin", "--match-head-commit", sha)
        for _ in range(10):
            pull = api(f"pulls/{n}")
            if pull["merged"]:
                break
            time.sleep(3)
        else:
            stop(f"#{n} was sent to merge but does not say merged: run this again with {n}")
        merged = pull["merge_commit_sha"]
        run("git", "fetch", "origin", "+refs/heads/main:refs/remotes/origin/main")
        print(f"Merged #{n}: {merged}")
    if not v:
        nothing(f"#{n} is merged. It carries no new version: nothing to publish")
    if tree(merged) != tested:
        stop(f"Nothing published: #{n} is merged with tree {tree(merged)}, CI tested {tested} (something else reached main in between). Tern {v} needs a new pull request with its own CI run")

    tag, notes = f"v{v}", notes_for(pull, merged, v)
    finish_files(v, notes)
    pathlib.Path("notes.md").write_text(notes)
    print(notes)
    if not run("git", "tag", "-l", tag):
        run("git", "-c", "user.name=github-actions[bot]", "-c", "user.email=41898282+github-actions[bot]@users.noreply.github.com",
            "tag", "-a", tag, merged, "-F", "notes.md")
        run("git", "push", "origin", f"refs/tags/{tag}")
    files, pre = sorted(str(p) for p in DIST.iterdir()), ["--prerelease"] if "-" in v else []
    # a draft first: nobody is offered a release whose files are still on their way
    if not release_of(tag):
        run("gh", "release", "create", tag, "-R", REPO, "--draft", "--verify-tag", "--title", f"Tern {v}", "--notes-file", "notes.md", *pre)
    run("gh", "release", "upload", tag, *files, "-R", REPO, "--clobber")
    run("gh", "release", "edit", tag, "-R", REPO, "--draft=false", *pre)
    print(f"::notice::Tern {v} is published")


main()

"""Build a local Apple silicon DMG or inspect a reviewed candidate without mounting it."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import subprocess
import tempfile
import time

MIN_OS = "15.0"
BUNDLE_ID = "games.luxo.LuXoGit"
TARGET = "aarch64-apple-darwin"
ROOT = Path(__file__).resolve().parents[1]
GUIDE = ROOT / "tools/tester-guide-macos.txt"


def output(*args, **kwargs):
    return subprocess.check_output(args, text=True, **kwargs).strip()


def run(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def version(tag):
    number = r"(?:0|[1-9][0-9]*)"
    part = rf"(?:{number}|[0-9A-Za-z-]*[A-Za-z-][0-9A-Za-z-]*)"
    match = re.fullmatch(rf"v({number}\.{number}\.{number})(?:-{part}(?:\.{part})*)?", tag)
    require(match and len(tag) <= 80, "Expected a v-prefixed release tag")
    return match[1]


def name(tag):
    version(tag)
    return f"LuXoGit-{tag}-macos-arm64.dmg"


def info(tag, revision, candidate=False):
    require(re.fullmatch("[0-9a-f]{40}", revision), "Expected a full revision")
    # Keep the marketing version numeric and distinguish successive alpha builds.
    # A rerun of one workflow has the same run number but a higher attempt.
    build_number = version(tag)
    if candidate:
        run_number = os.environ.get("GITHUB_RUN_NUMBER", "")
        attempt = os.environ.get("GITHUB_RUN_ATTEMPT", "")
        require(all(re.fullmatch("[1-9][0-9]*", part) for part in (run_number, attempt)),
                "Missing candidate run number or attempt")
        build_number = f"{run_number}.{attempt}.0"
    return {
        "CFBundleExecutable": "luxogit",
        "CFBundleName": "LuXoGit",
        "CFBundleDisplayName": "LuXoGit",
        "CFBundleIdentifier": BUNDLE_ID,
        "CFBundlePackageType": "APPL",
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleShortVersionString": version(tag),
        "CFBundleVersion": build_number,
        "CFBundleIconFile": "LuXoGit.icns",
        "LSMinimumSystemVersion": MIN_OS,
        "NSHighResolutionCapable": True,
        "LuXoGitVersion": tag[1:],
        "LuXoGitRevision": revision,
    }


def build(tag, revision):
    # Take the binary and icon set from the same Cargo invocation, even after a
    # cached build or when multiple build-script hashes exist in target/.
    env = dict(os.environ, MACOSX_DEPLOYMENT_TARGET=MIN_OS,
               LUXOGIT_RELEASE_TAG=tag, LUXOGIT_RELEASE_CHANNEL="preview",
               LUXOGIT_REVISION=revision)
    messages = output("cargo", "build", "--release", "--locked", "-p", "luxogit",
                      "--target", TARGET, "--message-format=json-render-diagnostics", env=env)
    events = [json.loads(line) for line in messages.splitlines()]
    binary, = [e for e in events if e["reason"] == "compiler-artifact"
               and e["target"]["name"] == "luxogit" and e["executable"]]
    script, = [e for e in events if e["reason"] == "build-script-executed"
               and e["package_id"] == binary["package_id"]]
    values = dict(script["env"])
    require(values.get("LUXOGIT_VERSION") == tag[1:]
            and values.get("LUXOGIT_BUILD") == revision
            and values.get("LUXOGIT_DEFAULT_CHANNEL") == "preview"
            and values.get("LUXOGIT_FEED", "") == env.get("LUXOGIT_UPDATE_BASE", "")
            and values.get("LUXOGIT_VERIFY_KEY", "") == env.get("LUXOGIT_UPDATE_KEY", ""),
            "The executable differs from the intended build or public update configuration")
    return Path(binary["executable"]), Path(script["out_dir"]) / "LuXoGit.iconset"


def check_binary(exe):
    require(os.access(exe, os.X_OK) and output("lipo", "-archs", exe) == "arm64",
            "Expected an executable for Apple silicon only")
    commands = output("xcrun", "vtool", "-show-build", exe)
    require(re.search(r"^\s*minos\s+15\.0(?:\.0)?\s*$", commands, re.M),
            "Unexpected macOS deployment target")
    libraries = output("otool", "-L", exe).splitlines()[1:]
    require(libraries and all(line.strip().startswith(("/System/Library/", "/usr/lib/"))
                              for line in libraries), "Unexpected dynamic library dependency")


def check_app(app, expected):
    contents = app / "Contents"
    require(plistlib.loads((contents / "Info.plist").read_bytes()) == expected,
            "Unexpected bundle metadata")
    require((contents / "Resources/LuXoGit.icns").stat().st_size > 0, "Empty icon")
    check_binary(contents / "MacOS/luxogit")
    run("codesign", "--verify", "--deep", "--strict", "--verbose=2", app)
    seal = output("codesign", "--display", "--verbose=4", app,
                  stderr=subprocess.STDOUT).splitlines()
    require("Signature=adhoc" in seal and f"Identifier={BUNDLE_ID}" in seal,
            "Expected the LuXoGit ad-hoc signature")


def assemble(app, binary, icons, expected):
    contents = app / "Contents"
    (contents / "MacOS").mkdir(parents=True)
    (contents / "Resources").mkdir()
    shutil.copy(binary, contents / "MacOS/luxogit")
    plist = contents / "Info.plist"
    plist.write_bytes(plistlib.dumps(expected))
    run("plutil", "-lint", plist)
    run("iconutil", "-c", "icns", icons, "-o", contents / "Resources/LuXoGit.icns")
    # Only one executable. Re-sign the linked Mach-O with the final bundle seal.
    run("codesign", "--force", "--sign", "-", "--timestamp=none", app)
    check_app(app, expected)


def sample_environment():
    # Keep Git identity, config, hooks and the user's checkout out of the public fixture.
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    return dict(env, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1", GIT_TERMINAL_PROMPT="0")


def sample(repo):
    """Create only the four public Folio commits, with no inherited templates or hooks."""
    repo.mkdir()

    def git(*args):
        run("git", "-C", repo, *args, env=sample_environment())

    git("init", "--quiet", "--template=", "--initial-branch=main")
    git("config", "user.name", "Folio Tester")
    git("config", "user.email", "folio@example.org")
    git("config", "core.autocrlf", "false")
    (repo / "src").mkdir()
    (repo / "config").mkdir()

    def commit(subject, path, text):
        (repo / path).write_text(text + "\n", encoding="utf-8", newline="\n")
        git("add", path)
        git("commit", "-q", "--no-gpg-sign", "-m", subject)

    toolbar = "config/toolbar.toml"
    base = '[toolbar]\nitems = ["Open", "Save"]\ncompact = false'
    commit("Add the editor toolbar", toolbar, base)
    git("switch", "-q", "-c", "feature/share")
    commit("Add share targets", "src/targets.rs", 'pub const TARGETS: &[&str] = &["Email", "Link"];')
    (repo / "src/share.rs").write_text('pub fn share() { println!("Share document"); }\n',
                                       encoding="utf-8", newline="\n")
    git("add", "src")
    commit("Show Share in the toolbar", toolbar, base.replace('"]', '", "Share"]'))
    git("switch", "-q", "main")
    commit("Add Print to the toolbar", toolbar, base.replace('"]', '", "Print"]'))


def check_sample(repo):
    require((repo / ".git/HEAD").is_file(), "Missing sample history")

    def git(*args):
        return output("git", "-C", repo, *args, env=sample_environment())

    git("fsck", "--strict")
    require(not git("remote") and not git("status", "--porcelain"), "Unexpected sample changes or remote")
    require(git("rev-list", "--left-right", "--count", "HEAD...feature/share") == "1\t2",
            "Unexpected sample history")
    result = subprocess.run(["git", "-C", repo, "merge", "--no-edit", "feature/share"],
                            env=sample_environment())
    require(result.returncode == 1 and git("diff", "--name-only", "--diff-filter=U")
            == "config/toolbar.toml", "Expected one Folio conflict")
    (repo / "config/toolbar.toml").write_text(
        '[toolbar]\nitems = ["Open", "Save", "Print", "Share"]\ncompact = false\n',
        encoding="utf-8", newline="\n")
    git("add", "config/toolbar.toml")
    parents = [git("rev-parse", ref) for ref in ("HEAD", "feature/share")]
    git("commit", "-q", "--no-gpg-sign", "--no-edit")
    require(git("show", "-s", "--format=%P").split() == parents and not git("status", "--porcelain"),
            "Incorrect Folio merge parents or dirty checkout")


def check_volume(root, changelog):
    payload = {"Applications", "LuXoGit.app", "SampleRepository", "README.txt", "CHANGELOG.txt"}
    # hdiutil can add filesystem metadata. Never accept extra user files or
    # a link in place of a bundle, sample or document.
    metadata = {".fseventsd", ".Trashes", ".Spotlight-V100", ".DS_Store"}
    require({item.name for item in root.iterdir()} - metadata == payload,
            "Unexpected disk image contents")
    require(all(not (root / item).is_symlink() for item in payload - {"Applications"}),
            "Unexpected link in disk image")
    require(os.readlink(root / "Applications") == "/Applications", "Missing Applications link")
    require((root / "README.txt").read_bytes() == GUIDE.read_bytes(), "Unexpected tester guide")
    require((root / "CHANGELOG.txt").read_bytes() == changelog, "Unexpected version or release notes")


def validate_image(image, work, expected, changelog, smoke):
    mount = work / "mount"
    mount.mkdir()
    run("hdiutil", "verify", image)
    run("hdiutil", "attach", "-readonly", "-nobrowse", "-mountpoint", mount, image)
    try:
        check_volume(mount, changelog)
        check_app(mount / "LuXoGit.app", expected)
        installed = work / "Installed copy/LuXoGit.app"
        installed.parent.mkdir()
        run("ditto", mount / "LuXoGit.app", installed)
        repo = work / "Folio café"
        run("ditto", mount / "SampleRepository", repo)
    finally:
        run("hdiutil", "detach", mount)
    check_app(installed, expected)
    if smoke:
        launch(installed / "Contents/MacOS/luxogit", repo, work)
    check_sample(repo)
    # This is a throwaway copy. The staged app and final DMG never change.
    icon = installed / "Contents/Resources/LuXoGit.icns"
    icon.write_bytes(b"modified")
    result = subprocess.run(["codesign", "--verify", "--strict", installed], capture_output=True)
    require(result.returncode != 0, "A modified app passed signature verification")


def image_digest(image, tag):
    require(image.name == name(tag) and image.is_file() and not image.is_symlink(),
            "Missing Mac package or unexpected filename")
    require(image.stat().st_size > 0, "Empty Mac package")
    with image.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def receipt(image, tag, revision):
    info(tag, revision)
    digest = image_digest(image, tag)
    return {"tag": tag, "revision": revision, "bytes": image.stat().st_size, "sha256": digest,
            "filename": image.name, "target": TARGET, "bundle": BUNDLE_ID, "minimum_os": MIN_OS,
            "feed": os.environ.get("LUXOGIT_UPDATE_BASE", ""),
            "key": os.environ.get("LUXOGIT_UPDATE_KEY", "")}


def verify(directory, tag, revision, approved):
    # This also runs on Linux. Only inspect bytes, never execute a downloaded candidate.
    image = directory / name(tag)
    actual = receipt(image, tag, revision)
    require(actual["feed"] and actual["key"], "Missing public update configuration")
    require(actual["sha256"] == approved, "The DMG differs from the approved digest")
    require(list(directory.glob("*.dmg")) == [image], "Expected exactly one candidate DMG")
    manifest = directory / "candidate.json"
    checksum = directory / (image.name + ".sha256")
    require(manifest.is_file() and not manifest.is_symlink() and manifest.stat().st_size <= 16384
            and json.loads(manifest.read_bytes()) == actual,
            "Mac candidate and release settings differ")
    expected = f"{approved}  {image.name}\n".encode()
    require(checksum.is_file() and not checksum.is_symlink()
            and checksum.stat().st_size == len(expected) and checksum.read_bytes() == expected,
            "The Mac rehearsal checksum must match the approved file and digest")
    print(f"Verified {image.name} at {revision} ({approved})")


def selection(directory, tag, approval, digest):
    """Require agreement between repository opt-in, job output and downloaded artifacts."""
    images = list(directory.glob("*.dmg"))
    if not approval:
        require(not digest and not images, "Unexpected Mac package without approval")
        return
    require(re.fullmatch(r"[0-9]+:[0-9a-f]{64}", approval)
            and approval.split(":")[1] == digest, "Missing or inconsistent Mac approval")
    require(len(images) == 1 and image_digest(images[0], tag) == digest,
            "Expected exactly the approved Mac package")


def package(tag, candidate, smoke):
    require(platform.system() == "Darwin" and platform.machine() == "arm64", "Use an Apple silicon Mac")
    revision = output("git", "rev-parse", "HEAD")
    expected = info(tag, revision, candidate)
    if candidate:
        require(smoke and os.environ.get("LUXOGIT_UPDATE_BASE") and os.environ.get("LUXOGIT_UPDATE_KEY"),
                "Candidates require a smoke test and public feed settings")
        require(not output("git", "status", "--porcelain") and os.environ.get("GITHUB_SHA") == revision,
                "Candidates require a clean checkout of the workflow revision")
    else:
        for key in ("LUXOGIT_UPDATE_BASE", "LUXOGIT_UPDATE_KEY"):
            os.environ.pop(key, None)
    binary, icons = build(tag, revision)
    directory = ROOT / "target" / ("macos-candidate" if candidate else "macos-local")
    directory.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=directory) as tmp:
        work = Path(tmp).resolve()
        source = work / "volume"
        assemble(source / "LuXoGit.app", binary, icons, expected)
        (source / "Applications").symlink_to("/Applications", target_is_directory=True)
        shutil.copyfile(GUIDE, source / "README.txt")
        notes = os.environ.get("LUXOGIT_UPDATE_NOTES", "").strip() if candidate else "Local test only"
        require(notes and len(notes.encode()) <= 8192, "Missing or oversized public notes")
        changelog = f"LuXoGit {tag} ({revision[:8]})\n\n{notes}\n".encode()
        (source / "CHANGELOG.txt").write_bytes(changelog)
        sample(source / "SampleRepository")
        image = work / name(tag)
        run("hdiutil", "create", "-volname", "LuXoGit", "-fs", "HFS+", "-format", "UDZO",
            "-srcfolder", source, image)
        validate_image(image, work, expected, changelog, smoke)
        record = receipt(image, tag, revision)
        image.replace(directory / image.name)
        checksum = f"{record['sha256']}  {image.name}\n"
        (directory / (image.name + ".sha256")).write_text(checksum, encoding="utf-8")
        if candidate:
            (directory / "candidate.json").write_text(json.dumps(record) + "\n", encoding="utf-8")
        print(f"{directory}\n{checksum}", end="")


def session_matches(session, roots, active):
    if not session.exists():
        return False
    state = json.loads(session.read_bytes())
    tabs = state["tabs"]
    return (len(tabs) == len(roots) and state["active"] == active
            and all(root.samefile(tab["root"]) for root, tab in zip(roots, tabs)))


def open_and_quit(exe, home, env, session, roots, active):
    # Each launch changes the expected tabs or focus. A stale snapshot must
    # never pass as evidence that the new process opened the requested root.
    require(not session_matches(session, roots, active), "Already in expected session")
    proc = subprocess.Popen([exe, roots[active]], cwd=home, env=env)
    try:
        until = time.monotonic() + 45
        while time.monotonic() < until and proc.poll() is None:
            if session_matches(session, roots, active):
                # The initial tab save happens before Quit. The close handler
                # atomically replaces it, even when the JSON is identical.
                before = session.stat()
                # Ask AppKit to quit only this child, never a user's open
                # LuXoGit window. SIGTERM would skip the application's review.
                run("/usr/bin/osascript", "-l", "JavaScript", "-e",
                    "ObjC.import('AppKit');"
                    f"const app = $.NSRunningApplication.runningApplicationWithProcessIdentifier({proc.pid});"
                    "if (!app || !app.terminate) throw Error('AppKit rejected Quit');",
                    timeout=15)
                require(proc.wait(timeout=20) == 0, "Installed app failed to quit normally")
                require(not os.path.samestat(before, session.stat()), "Quit skipped the session save")
                require(session_matches(session, roots, active), "Quit lost tabs or focus")
                return
            time.sleep(.2)
        raise RuntimeError(f"No session from installed app (exit {proc.poll()})")
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait(timeout=10)


def launch(exe, repo, work):
    home = work / "test home"
    profile = home / "Library/Application Support/LuXoGit"
    profile.mkdir(parents=True)
    (profile / "setup.json").write_text("true")
    (profile / "updates.json").write_text('{"disabled":true}')
    env = dict(sample_environment(), HOME=str(home), CFFIXED_USER_HOME=str(home),
               PATH="/usr/bin:/bin:/usr/sbin:/sbin")
    session = profile / "session.json"
    linked = work / "Édition liée"

    def git(*args):
        return output("git", "-C", linked, *args, env=sample_environment())

    run("git", "-C", repo, "worktree", "add", "--detach", "-q", linked,
        "feature/share", env=sample_environment())
    toolbar = linked / "config/toolbar.toml"
    toolbar.write_bytes(toolbar.read_bytes() + b"# staged\n")
    git("add", "config/toolbar.toml")
    toolbar.write_bytes(toolbar.read_bytes() + b"# working\n")
    before = git("rev-parse", "HEAD"), git("write-tree"), toolbar.read_bytes()
    open_and_quit(exe, home, env, session, [repo], 0)
    open_and_quit(exe, home, env, session, [repo, linked], 1)
    open_and_quit(exe, home, env, session, [repo, linked], 0)
    require((git("rev-parse", "HEAD"), git("write-tree"), toolbar.read_bytes()) == before,
            "Reopening changed the linked checkout")
    require(not (profile / "versions").exists(), "Unexpected portable updater on Mac")
    print("Installed app passed AppKit Quit and linked worktree relaunch with a minimal PATH")


if __name__ == "__main__":
    os.chdir(ROOT)
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    create = commands.add_parser("build")
    create.add_argument("tag")
    create.add_argument("--candidate", action="store_true")
    create.add_argument("--smoke", action="store_true")
    review = commands.add_parser("verify")
    review.add_argument("directory", type=Path)
    review.add_argument("tag")
    review.add_argument("revision")
    review.add_argument("sha256")
    select = commands.add_parser("selection")
    select.add_argument("directory", type=Path)
    select.add_argument("tag")
    select.add_argument("approval")
    select.add_argument("sha256")
    args = parser.parse_args()
    if args.action == "build":
        package(args.tag, args.candidate, args.smoke)
    elif args.action == "verify":
        verify(args.directory, args.tag, args.revision, args.sha256)
    else:
        selection(args.directory, args.tag, args.approval, args.sha256)

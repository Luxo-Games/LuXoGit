#!/bin/sh
# Run under xvfb-run against a trusted archive produced by package-portable.ps1.
set -eu

archive=${1:?Supply the Linux .tar.gz path}
work=$(mktemp -d)
app=
cleanup() {
    if [ -n "$app" ]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
    fi
    rm -rf -- "$work"
}
trap cleanup EXIT

tar -xzf "$archive" -C "$work"
cd "$work/$(basename "$archive" .tar.gz)"
test -x ./luxogit
test -x ./setup.sh
test -s README.txt
test -s CHANGELOG.txt
export XDG_DATA_HOME="$work/data"
./setup.sh --check
test ! -e "$XDG_DATA_HOME/applications/luxogit.desktop"
./setup.sh --shortcut
entry="$XDG_DATA_HOME/applications/luxogit.desktop"
grep -Fx "Exec=\"$PWD/luxogit\"" "$entry"
grep -Fx 'Icon=luxogit' "$entry"
test -s "$XDG_DATA_HOME/icons/hicolor/scalable/apps/luxogit.svg"
git -C SampleRepository fsck --strict
test -z "$(git -C SampleRepository remote)"
test -z "$(git -C SampleRepository status --porcelain)"

unset WAYLAND_DISPLAY WAYLAND_SOCKET
export XDG_CONFIG_HOME="$work/config" LIBGL_ALWAYS_SOFTWARE=1
mkdir -p "$XDG_CONFIG_HOME/LuXoGit"
printf '%s\n' '{"disabled":true}' > "$XDG_CONFIG_HOME/LuXoGit/updates.json"

# Test the shipped GUI and its native libraries without a system GCM, a
# keyring or a real login. Never let a credential response reach the log.
gcm=./libexec/gcm
test -x "$gcm/git-credential-manager"
test -s "$gcm/LICENSE"
test -s "$gcm/NOTICE"
version=$("$gcm/git-credential-manager" --version)
test "${version%%+*}" = "$(cat "$gcm/VERSION")"
printf 'protocol=https\nhost=team.example.invalid\nusername=tester\n\n' > "$work/request"
GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GCM_CREDENTIAL_STORE=none \
    GCM_GUI_PROMPT=1 GCM_INTERACTIVE=1 GCM_PROVIDER=gitlab GCM_GITLAB_AUTHMODES=pat \
    "$gcm/git-credential-manager" get < "$work/request" > /dev/null &
app=$!
timeout 30 xdotool search --sync --onlyvisible --all --pid "$app" --name '.+'
kill "$app"
wait "$app" || [ $? -eq 143 ]
app=

check_tab() {
    timeout 30 xdotool search --sync --onlyvisible --all --pid "$app" --name '^LuXoGit$'
    timeout 30 sh -c 'until grep -Fq -- "$1" "$2" 2>/dev/null; do sleep 0.1; done' \
        sh "$PWD/SampleRepository" "$1"
    kill -HUP "$app"
    wait "$app" || [ $? -eq 129 ]
    app=
}

# A terminal hangup skips the window close handler. Check the saved tab,
# then check that Git actually reads that worktree on a no-argument restart.
./luxogit SampleRepository &
app=$!
check_tab "$XDG_CONFIG_HOME/LuXoGit/session.json"
GIT_TRACE_SETUP="$work/restart.log" ./luxogit &
app=$!
check_tab "$work/restart.log"

cd SampleRepository
main=$(git rev-parse main)
share=$(git rev-parse feature/share)
if git merge --no-edit feature/share; then
    echo "Expected a toolbar conflict" >&2
    exit 1
fi
test "$(git diff --name-only --diff-filter=U)" = config/toolbar.toml
printf '%s\n' '[toolbar]' 'items = ["Open", "Save", "Print", "Share"]' 'compact = false' > config/toolbar.toml
git add config/toolbar.toml
git commit --no-gpg-sign --no-edit
test "$(git show -s --format=%P HEAD)" = "$main $share"
test -z "$(git status --porcelain)"

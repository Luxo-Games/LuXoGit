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
test ! -e libexec/gcm
export XDG_DATA_HOME="$work/data"
./setup.sh --check
test ! -e "$XDG_DATA_HOME/LuXoGit/tools"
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

# Run setup with no access to sudo, system GCM or a real keyring. Limit
# commands to the ones used for checks, downloads and extraction.
tools="$XDG_DATA_HOME/LuXoGit/tools"
gcm="$tools/gcm/3.0.2"
(
    unset LUXOGIT_DIFFT
    bin="$work/test-bin"
    mkdir "$bin"
    for tool in dirname uname getconf awk git grep mkdir mktemp sha256sum tar gzip mv chmod rm; do
        ln -s "$(command -v "$tool")" "$bin/$tool"
    done
    # Checks and declining the offer must leave the tools folder untouched.
    # A corrupt download must fail before extraction.
    printf '%s\n' '#!/bin/sh' 'echo "org.freedesktop.secrets test"' > "$bin/busctl"
    cat > "$bin/curl" <<'STUB'
#!/bin/sh
if [ "$2" = --version ]; then echo https; exit 0; fi
while [ "$1" != --output ]; do shift; done
echo corrupt > "$2"
STUB
    chmod +x "$bin/curl" "$bin/busctl"
    run_setup() {
        PATH="$bin" GIT_EXEC_PATH="$bin" ./setup.sh "$@"
    }
    if run_setup --check --accounts > "$work/check"; then exit 1; fi
    grep -F 'Download Git Credential Manager' "$work/check"
    if printf 'n\n' | run_setup --install --accounts; then exit 1; fi
    test ! -e "$tools"
    if printf 'y\n' | run_setup --install --accounts 2>"$work/error"; then exit 1; fi
    grep -F 'checksum mismatch' "$work/error"
    test ! -e "$gcm"
    if run_setup --install --difftastic 2>"$work/error"; then exit 1; fi
    grep -F 'checksum mismatch' "$work/error"
    test ! -e "$tools/difftastic/0.72.0"
    ln -s "$(command -v git)" "$bin/git-credential-manager"
    run_setup --check --accounts
    rm "$bin/git-credential-manager" "$bin/curl"
    ln -s "$(command -v curl)" "$bin/curl"
    printf 'y\n' | run_setup --install --accounts
    run_setup --check --accounts
    run_setup --install --difftastic
    "$tools/difftastic/0.72.0/difft" --version | grep -Fx 'Difftastic 0.72.0'
)

# Never let a credential response reach the log.
test -x "$gcm/git-credential-manager"
test -s "$gcm/LICENSE"
test -s "$gcm/NOTICE"
version=$("$gcm/git-credential-manager" --version)
test "${version%%+*}" = '3.0.2'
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

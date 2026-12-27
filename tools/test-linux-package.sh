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
test -s README.txt
test -s CHANGELOG.txt
git --no-lazy-fetch --version
git -C SampleRepository fsck --strict
test -z "$(git -C SampleRepository remote)"
test -z "$(git -C SampleRepository status --porcelain)"

unset WAYLAND_DISPLAY WAYLAND_SOCKET
export XDG_CONFIG_HOME="$work/config" LIBGL_ALWAYS_SOFTWARE=1
./luxogit SampleRepository &
app=$!
timeout 30 xdotool search --sync --onlyvisible --all --pid "$app" --name '^LuXoGit$'
kill "$app"
wait "$app" || [ $? -eq 143 ]
app=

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

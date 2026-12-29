#!/bin/sh
# Check the portable build from the user's desktop session. Only --install
# may run the package manager. Never change Git config or select a keyring.
set -eu
mode=
accounts=no
difftastic=no
for arg do
    case "$arg" in
        --check|--install|--shortcut)
            if [ -n "$mode" ] && [ "$mode" != "$arg" ]; then
                echo "Choose one of --check, --install or --shortcut."
                exit 2
            fi
            mode=$arg ;;
        --accounts) accounts=yes ;;
        --difftastic) difftastic=yes ;;
        *) echo "Usage: ./setup.sh [--check | --install] [--accounts]"
           echo "       ./setup.sh --install --difftastic"
           echo "       ./setup.sh --shortcut"
           echo "Use --shortcut to add this copy to application search for your account."
           echo "Add --accounts for optional Settings > Accounts sign-in."
           [ "$arg" = --help ] && exit 0
           exit 2 ;;
    esac
done
if [ "$difftastic" = yes ] && { [ "$mode" != --install ] || [ "$accounts" = yes ]; }; then
    echo "Install Difftastic separately with ./setup.sh --install --difftastic."
    exit 2
fi
if [ "$mode" = --shortcut ] && [ "$accounts" = yes ]; then
    echo "Run --shortcut separately from account checks."
    exit 2
fi

unset CDPATH
cd -P -- "$(dirname -- "$0")"
if [ "$(uname -sm)" != 'Linux x86_64' ] || ! getconf GNU_LIBC_VERSION 2>/dev/null |
    awk -F '[ .]' '$1 == "glibc" && ($2 > 2 || ($2 == 2 && $3 >= 39)) { ok=1 } END { exit !ok }'
then
    echo "This build needs x86-64 Linux with glibc 2.39 or newer."
    exit 1
fi
if [ ! -x ./luxogit ] || [ ! -f ./luxogit ]; then
    echo "Extract the full archive on a filesystem that supports executables."
    exit 1
fi

case "${XDG_DATA_HOME:-}" in
    /*) data=$XDG_DATA_HOME ;;
    *) case "${HOME:-}" in
           /*) data=$HOME/.local/share ;;
           *) data= ;;
       esac ;;
esac
if [ "$mode" = --shortcut ] || [ "$difftastic" = yes ]; then
    if [ -z "$data" ]; then
        echo "Set HOME or XDG_DATA_HOME to an absolute path."
        exit 1
    fi
fi

if [ "$mode" = --shortcut ]; then
    case "$PWD" in
        *[[:cntrl:]]*|*=*) echo "Move LuXoGit to a path without control characters or = first."; exit 1 ;;
    esac
    apps=$data/applications
    entry=$apps/luxogit.desktop
    if [ -e "$entry" ] || [ -L "$entry" ]; then
        if [ -L "$entry" ] || [ ! -f "$entry" ] || ! grep -Fxq 'X-LuXoGit-Setup=true' "$entry"; then
            echo "A different LuXoGit launcher already exists. Rename $entry first."
            exit 1
        fi
    fi

    # Desktop files decode string escapes before parsing the quoted Exec argument.
    exe=$(printf '%s' "$PWD/luxogit" | sed 's/\\/\\\\\\\\/g; s/["$`]/\\\\&/g; s/%/%%/g')
    mkdir -p -- "$apps"
    tmp=$(mktemp "$apps/.luxogit.XXXXXX")
    trap 'rm -f -- "$tmp"' EXIT

    # The packager embeds the cup here to keep the portable archive layout stable.
    cup_base64=
    icon=applications-development
    if [ -n "$cup_base64" ]; then
        icons=$data/icons/hicolor/scalable/apps
        icon=luxogit
        if [ ! -e "$icons/$icon.svg" ] && [ ! -L "$icons/$icon.svg" ]; then
            mkdir -p -- "$icons"
            printf '%s' "$cup_base64" | base64 -d > "$tmp"
            mv -T -- "$tmp" "$icons/$icon.svg"
            tmp=$(mktemp "$apps/.luxogit.XXXXXX")
        fi
    fi
    cat > "$tmp" <<EOF
[Desktop Entry]
Type=Application
Name=LuXoGit
GenericName=Git Client
Comment=Browse Git history, commit changes and manage branches
Keywords=Git;Repository;Version Control;
Exec="$exe"
Icon=$icon
Terminal=false
Categories=Development;RevisionControl;
X-LuXoGit-Setup=true
EOF
    mv -Tf -- "$tmp" "$entry"
    echo "Search for LuXoGit in your applications menu. Keep the extracted folder in place."
    exit 0
fi

# These are private to the user and shared by all versions of LuXoGit.
tools=$data/LuXoGit/tools
gcm_version=3.0.2
gcm=$tools/gcm/$gcm_version
difft_version=0.72.0

download() {
    curl --disable --fail --silent --show-error --proto '=https' --proto-redir '=https' \
        --location --max-redirs 5 --connect-timeout 10 --max-time 180 --max-filesize "$4" \
        --output "$3" --url "$1"
    actual=$(sha256sum < "$3")
    if [ "${actual%% *}" != "$2" ]; then
        echo "Download checksum mismatch. Nothing was installed." >&2
        exit 1
    fi
}

# Verify before extraction. Publish only a complete folder on the same filesystem.
install_tool() (
    umask 077
    unset TAR_OPTIONS
    dest=$1
    if [ -e "$dest" ] || [ -L "$dest" ]; then
        echo "An installation already exists at $dest. Check it before retrying." >&2
        exit 1
    fi
    mkdir -p -- "${dest%/*}"
    stage=$(mktemp -d "${dest%/*}/.install.XXXXXXXX")
    trap 'rm -rf -- "$stage"' EXIT
    mkdir "$stage/bin"
    if [ "$dest" = "$gcm" ]; then
        download "https://github.com/git-ecosystem/git-credential-manager/releases/download/v$gcm_version/gcm-linux-x64-$gcm_version.tar.gz" \
            b8e59e22a830006ca4d93e34513effbb2d9fc0c45d9ccf40395eaab7c4c1b97e "$stage/archive" 33554432
        download "https://raw.githubusercontent.com/git-ecosystem/git-credential-manager/v$gcm_version/LICENSE" \
            b47f1a8a744ecdc7a3da35804f88552805d33f51a726b87a2105acdfae406b07 "$stage/bin/LICENSE" 65536
        tar -xzf "$stage/archive" -C "$stage/bin" ./git-credential-manager ./libSkiaSharp.so \
            ./libHarfBuzzSharp.so ./libmsalruntime.so ./NOTICE
        chmod 700 "$stage/bin/git-credential-manager"
    else
        download "https://github.com/Wilfred/difftastic/releases/download/$difft_version/difft-$difft_version-x86_64-unknown-linux-gnu.tar.gz" \
            33ea1f003081e9f2422299a434e6040c89085bd9f102b08f3fe30393720d5d4a "$stage/archive" 12582912
        tar -xzf "$stage/archive" -C "$stage/bin" difft
        chmod 700 "$stage/bin/difft"
    fi
    mv -Tn -- "$stage/bin" "$dest"
    if [ -d "$stage/bin" ]; then
        echo "Another installation already exists at $dest." >&2
        exit 1
    fi
    echo "Installed in $dest"
)

if [ "$difftastic" = yes ]; then
    if [ "${LUXOGIT_DIFFT+x}" ]; then
        echo "Check LUXOGIT_DIFFT or unset it before installing Difftastic." >&2
        exit 1
    fi
    install_tool "$tools/difftastic/$difft_version"
    exit 0
fi

if command -v pacman >/dev/null; then
    manager=pacman
elif command -v apt-get >/dev/null; then
    manager=apt-get
elif command -v dnf >/dev/null; then
    manager=dnf
else
    manager=unknown
fi

# Arguments are the capability, then Arch, Debian and Fedora package names.
need() {
    echo "Missing $1"
    case "$manager" in
        pacman) pkg=$2 ;;
        apt-get) pkg=$3 ;;
        dnf) pkg=$4 ;;
        *) missing=yes; return ;;
    esac
    case " $packages " in
        *" $pkg "*) ;;
        *) packages="${packages:+$packages }$pkg" ;;
    esac
}
library() {
    for libdir in /usr/lib/x86_64-linux-gnu /usr/lib64 /usr/lib; do
        [ ! -e "$libdir/$1" ] || return 0
    done
    need "$@"
}

check() {
    packages=
    missing=no
    offer_gcm=no
    if ! git --no-lazy-fetch --version 2>/dev/null; then
        need 'Git 2.45+ on PATH' git git git
        if [ "$manager" = apt-get ]; then
            candidate=$(LC_ALL=C apt-cache policy git | awk '/Candidate:/ {print $2}')
            if ! dpkg --compare-versions "$candidate" ge 1:2.45 2>/dev/null; then
                echo "APT does not offer a suitable Git. See https://git-scm.com/install/linux"
                echo "Check your package lists and PATH. Setup will leave software sources unchanged."
                exit 1
            fi
        fi
    fi

    library libGL.so.1 libglvnd libgl1 libglvnd-glx
    library libEGL.so.1 libglvnd libegl1 libglvnd-egl
    library libxkbcommon.so.0 libxkbcommon libxkbcommon0 libxkbcommon
    if [ -n "${WAYLAND_DISPLAY:-}" ]; then
        library libwayland-client.so.0 wayland libwayland-client0 libwayland-client
        library libwayland-egl.so.1 wayland libwayland-egl1 libwayland-egl
    elif [ -z "${DISPLAY:-}" ]; then
        echo "Open a terminal in your X11 or Wayland desktop session and retry."
        missing=yes
    fi
    if [ -z "${WAYLAND_DISPLAY:-}" ] || [ "$accounts" = yes ]; then
        library libX11.so.6 libx11 libx11-6 libX11
        library libX11-xcb.so.1 libx11 libx11-xcb1 libX11-xcb
        library libXcursor.so.1 libxcursor libxcursor1 libXcursor
        library libXi.so.6 libxi libxi6 libXi
        library libXrender.so.1 libxrender libxrender1 libXrender
        library libxcb.so.1 libxcb libxcb1 libxcb
        library libXrandr.so.2 libxrandr libxrandr2 libXrandr
        library libxkbcommon-x11.so.0 libxkbcommon-x11 libxkbcommon-x11-0 libxkbcommon-x11
    fi

    if [ ! -f /usr/share/dbus-1/services/org.freedesktop.portal.Desktop.service ]; then
        need 'XDG portal for the folder chooser' xdg-desktop-portal xdg-desktop-portal xdg-desktop-portal
    fi
    if ! grep -qs 'org.freedesktop.impl.portal.FileChooser' /usr/share/xdg-desktop-portal/portals/*.portal; then
        case "${XDG_CURRENT_DESKTOP:-}" in
            *KDE*) backend=xdg-desktop-portal-kde ;;
            *GNOME*) backend=xdg-desktop-portal-gnome ;;
            *) backend=xdg-desktop-portal-gtk ;;
        esac
        need 'a file chooser backend for Ctrl+O' "$backend" "$backend" "$backend"
    fi

    if [ "$accounts" = no ]; then
        echo "Regular Fetch can use Git's saved credentials. Optional account checks use --accounts."
        return
    fi
    echo "Checking optional account sign-in"
    if [ -n "$data" ] && { [ -e "$gcm" ] || [ -L "$gcm" ]; }; then
        if [ ! -x "$gcm/git-credential-manager" ] || [ ! -f "$gcm/git-credential-manager" ] ||
           [ ! -f "$gcm/libSkiaSharp.so" ] || [ ! -f "$gcm/libHarfBuzzSharp.so" ] ||
           [ ! -f "$gcm/libmsalruntime.so" ]; then
            echo "Incomplete Git Credential Manager. Move $gcm aside and check again."
            missing=yes
        fi
    elif ! command -v git-credential-manager >/dev/null &&
         ! (dir=$(git --exec-path 2>/dev/null) && [ -n "$dir" ] && [ -x "$dir/git-credential-manager" ]); then
        if [ -n "$data" ]; then
            echo "Proposed command: Download Git Credential Manager $gcm_version from GitHub for this user (32 MB, SHA-256 verified)"
            offer_gcm=yes
        else
            echo "Install Git Credential Manager or set HOME or XDG_DATA_HOME to an absolute path."
        fi
        missing=yes
    fi
    curl --disable --version 2>/dev/null | grep -qw https || need 'curl with HTTPS' curl curl curl
    if [ ! -s /etc/ssl/certs/ca-certificates.crt ] && [ ! -s /etc/pki/tls/certs/ca-bundle.crt ] &&
       [ ! -s "${SSL_CERT_FILE:-}" ]; then
        need 'a trusted CA bundle for HTTPS' ca-certificates ca-certificates ca-certificates
    fi
    library libsecret-1.so.0 libsecret libsecret-1-0 libsecret
    library libfontconfig.so.1 fontconfig libfontconfig1 fontconfig
    library libICE.so.6 libice libice6 libICE
    library libSM.so.6 libsm libsm6 libSM
    # Debian's ICU package name varies by release, so avoid guessing its ABI.
    icu=no
    for lib in /usr/lib*/libicuuc.so.[0-9]* /usr/lib/x86_64-linux-gnu/libicuuc.so.[0-9]*; do
        if [ -f "$lib" ]; then icu=yes; break; fi
    done
    if [ "$icu" = no ]; then
        if [ "$manager" = apt-get ]; then
            echo "Install the libicu runtime for your Debian or Ubuntu release."
            missing=yes
        else
            need 'ICU runtime' icu '' libicu
        fi
    fi
    if [ -n "${WAYLAND_DISPLAY:-}" ] && [ -z "${DISPLAY:-}" ]; then
        if command -v Xwayland >/dev/null; then
            echo "Enable XWayland in your desktop session for the sign-in window."
            missing=yes
        else
            need 'XWayland for the sign-in window' xorg-xwayland xwayland xorg-x11-server-Xwayland
        fi
    fi
    if ! busctl --user --no-pager list 2>/dev/null | grep -q '^org\.freedesktop\.secrets '; then
        echo "Could not confirm Secret Service on the session bus. Enable and unlock your keyring."
        echo "On KDE check KWallet's Secret Service setting. GNOME Keyring also works."
        missing=yes
    else
        echo "Keep your Secret Service keyring unlocked for sign-in."
    fi
}

check
if [ -n "$packages" ]; then
    # Only fixed package names from the table above reach the package manager.
    case "$manager" in
        pacman) set -- pacman -S --needed $packages ;;
        apt-get) set -- apt-get --no-remove install $packages ;;
        dnf) set -- dnf install $packages ;;
    esac
    echo "Proposed command: sudo $*"
    if [ "$mode" != --install ]; then
        extra=
        if [ "$accounts" = yes ]; then extra=" --accounts"; fi
        echo "Run ./setup.sh --install$extra to review and install these packages."
        exit 1
    fi
    if ! command -v sudo >/dev/null; then
        echo "Ask your system administrator to install these packages."
        exit 1
    fi
    printf 'Run this command now? [y/N] '
    read -r answer || exit 1
    case "$answer" in
        y|Y|yes|YES) sudo "$@" ;;
        *) echo "Cancelled."; exit 1 ;;
    esac
    check
fi
if [ "$offer_gcm" = yes ]; then
    if [ "$mode" != --install ]; then
        echo "Run ./setup.sh --install --accounts to review the download."
        exit 1
    fi
    printf 'Download and install Git Credential Manager in %s? [y/N] ' "$gcm"
    read -r answer || exit 1
    case "$answer" in
        y|Y|yes|YES) install_tool "$gcm" ;;
        *) echo "Cancelled."; exit 1 ;;
    esac
    check
fi
if [ "$missing" = yes ] || [ -n "$packages" ]; then
    echo "Some checks still need attention. Recheck from a fresh desktop session after setup."
    exit 1
fi
echo "Checks passed. Run ./luxogit SampleRepository to try the sample."
echo "To add LuXoGit to application search, run ./setup.sh --shortcut."

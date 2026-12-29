#!/bin/sh
# Check the portable build from the user's desktop session. Only --install
# may run the package manager. Never change Git config or select a keyring.
set -eu
mode=
accounts=no
for arg do
    case "$arg" in
        --check|--install|--shortcut)
            if [ -n "$mode" ] && [ "$mode" != "$arg" ]; then
                echo "Choose one of --check, --install or --shortcut."
                exit 2
            fi
            mode=$arg ;;
        --accounts) accounts=yes ;;
        *) echo "Usage: ./setup.sh [--check | --install] [--accounts]"
           echo "       ./setup.sh --shortcut"
           echo "Use --shortcut to add this copy to application search for your account."
           echo "Add --accounts for optional Settings > Accounts sign-in."
           [ "$arg" = --help ] && exit 0
           exit 2 ;;
    esac
done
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

if [ "$mode" = --shortcut ]; then
    case "${XDG_DATA_HOME:-}" in
        /*) data=$XDG_DATA_HOME ;;
        *) data=$HOME/.local/share ;;
    esac
    case "$data" in
        /*) ;;
        *) echo "Set HOME or XDG_DATA_HOME to an absolute path."; exit 1 ;;
    esac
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
    if [ -e ./libexec/gcm ]; then
        if [ ! -x ./libexec/gcm/git-credential-manager ] ||
           [ ! -f ./libexec/gcm/libSkiaSharp.so ] || [ ! -f ./libexec/gcm/libHarfBuzzSharp.so ] ||
           [ ! -f ./libexec/gcm/libmsalruntime.so ]; then
            echo "Extract the entire archive including libexec for Git Credential Manager."
            missing=yes
        fi
    elif ! command -v git-credential-manager >/dev/null; then
        echo "For sign-in, extract the complete Linux archive or install Git Credential Manager."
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
if [ "$missing" = yes ] || [ -n "$packages" ]; then
    echo "Some checks still need attention. Recheck from a fresh desktop session after setup."
    exit 1
fi
echo "Checks passed. Run ./luxogit SampleRepository to try the sample."
echo "To add LuXoGit to application search, run ./setup.sh --shortcut."

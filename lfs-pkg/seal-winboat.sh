#!/bin/sh
# seal-winboat — WinBoat (real Windows in a virtual machine) as the way Seal opens Windows programs.
#
#   sudo seal-winboat install [--force]   install WinBoat + Docker + FreeRDP (only on PCs that can
#                                         run Windows: virtualization, 8 GB RAM, 40 GB free disk)
#   seal-winboat status                   what is installed and whether Windows is set up
#   seal-winboat ready                    exit 0 when .exe files can open in WinBoat
#   seal-winboat open <file> [args...]    open a Windows program/file in WinBoat's Windows
#   seal-winboat setup                    open WinBoat to set up its Windows (once)
#
# WinBoat (MIT, https://github.com/winboat-org/winboat) runs Windows in a Docker container and
# shows its programs as normal windows through FreeRDP ("RemoteApp"). Your home folder appears in
# Windows as \\host.lan\Data, so Seal opens a file from your home folder by asking Windows to run
# \\host.lan\Data\<path>, the same way WinBoat starts its own apps.
#
# Lightweight: Docker starts only when a Windows program is opened (socket activation), and the
# Windows VM only runs while you use it.

set -u

WINBOAT_VERSION="0.9.2"
WINBOAT_DEB="winboat-${WINBOAT_VERSION}-amd64.deb"
WINBOAT_URL="https://github.com/winboat-org/winboat/releases/download/v${WINBOAT_VERSION}/${WINBOAT_DEB}"
WINBOAT_SHA256="c01bfbabef6c1c57895dfb3165d4ca7c6912d2f63c67f61b2c2dd3e69449f0ba"
WB_DIR="${HOME:-/root}/.winboat"
COMPOSE="${WB_DIR}/docker-compose.yml"
CONTAINER=WinBoat

have() { command -v "$1" >/dev/null 2>&1; }
msg() { printf 'seal-winboat: %s\n' "$*" >&2; }
graphical() { [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ]; }
notify() { # notify <text>: desktop popup when possible, terminal otherwise
    if [ ! -t 2 ] && graphical && have kdialog; then
        kdialog --title "Windows programs" --passivepopup "$1" 8 >/dev/null 2>&1 &
    fi
    msg "$1"
}

# --- Can this PC run a Windows virtual machine? ------------------------------------------------
capable() {
    _why=""
    grep -Eqw 'vmx|svm' /proc/cpuinfo 2>/dev/null || _why="the CPU's virtualization (VT-x / AMD-V) is off or missing (turn it on in the BIOS)"
    _mem_kb="$(awk '/^MemTotal/ {print $2}' /proc/meminfo 2>/dev/null || echo 0)"
    [ "${_mem_kb:-0}" -ge 7500000 ] || _why="${_why:+$_why; }less than 8 GB of RAM (Windows needs 4 GB of its own)"
    _free_kb="$(df -Pk /home 2>/dev/null | awk 'NR==2 {print $4}')"
    [ "${_free_kb:-0}" -ge 40000000 ] || _why="${_why:+$_why; }less than 40 GB free disk space"
    [ -z "$_why" ] && return 0
    WHY="$_why"; return 1
}

installed() { [ -x /opt/winboat/winboat ] && have docker && { have xfreerdp3 || have xfreerdp; }; }
set_up() { [ -f "$COMPOSE" ]; }
docker_ok() { docker container inspect "$CONTAINER" >/dev/null 2>&1; }

cmd_install() {
    [ "$(id -u)" = 0 ] || { msg "run as root: sudo seal-winboat install"; return 1; }
    if [ "${1:-}" != "--force" ] && ! capable; then
        msg "not installing WinBoat on this PC: ${WHY}."
        msg "Windows programs keep opening with peloader and Wine. (Override: sudo seal-winboat install --force)"
        return 2
    fi
    export DEBIAN_FRONTEND=noninteractive
    APT="apt-get -y -o DPkg::Lock::Timeout=600 -o Acquire::Retries=3"
    msg "installing Docker, Docker Compose and FreeRDP 3"
    # docker-cli: the docker command itself is a separate package in Debian 13.
    _pkgs=""
    for _p in docker.io docker-cli docker-compose freerdp3-x11 iptables; do
        apt-cache show "$_p" >/dev/null 2>&1 && _pkgs="$_pkgs $_p"
    done
    # shellcheck disable=SC2086
    $APT install --no-install-recommends $_pkgs || { msg "Docker / FreeRDP failed to install"; return 1; }
    have docker || { msg "the docker command is missing after installing Docker"; return 1; }
    if [ ! -x /opt/winboat/winboat ] || [ "$(dpkg-query -W -f='${Version}' winboat 2>/dev/null)" != "$WINBOAT_VERSION" ]; then
        mkdir -p /var/cache/seal
        _deb="/var/cache/seal/${WINBOAT_DEB}"
        msg "downloading WinBoat ${WINBOAT_VERSION} (127 MB)"
        curl -fL --retry 3 -o "${_deb}.part" "$WINBOAT_URL" || { msg "WinBoat download failed"; rm -f "${_deb}.part"; return 1; }
        _got="$(sha256sum "${_deb}.part" | awk '{print $1}')"
        if [ "$_got" != "$WINBOAT_SHA256" ]; then
            msg "WinBoat download does not match its known checksum (damaged or changed); not installed"
            rm -f "${_deb}.part"; return 1
        fi
        mv "${_deb}.part" "$_deb"
        $APT install "$_deb" || { msg "WinBoat failed to install"; return 1; }
        rm -f "$_deb"
    fi
    # Docker only when needed: the socket starts the daemon at the first docker command.
    systemctl disable docker.service containerd.service >/dev/null 2>&1 || true
    systemctl enable docker.socket >/dev/null 2>&1 || true
    if [ -d /run/systemd/system ]; then   # not in the installer's chroot
        systemctl stop docker.service containerd.service >/dev/null 2>&1 || true
        systemctl start docker.socket >/dev/null 2>&1 || true
    fi
    # WinBoat runs docker as you: every normal account joins the docker and kvm groups.
    awk -F: '$3 >= 1000 && $3 < 60000 && $7 !~ /nologin|false/ {print $1}' /etc/passwd | while read -r u; do
        usermod -aG docker,kvm "$u" 2>/dev/null || usermod -aG docker "$u" 2>/dev/null || true
    done
    msg "WinBoat installed. Open it once from the menu to set up Windows; after that every .exe opens in it."
}

cmd_status() {
    if installed; then echo "WinBoat:   installed ($(dpkg-query -W -f='${Version}' winboat 2>/dev/null))"; else echo "WinBoat:   not installed"; fi
    if capable; then echo "This PC:   can run Windows in a VM"; else echo "This PC:   not suitable ($WHY)"; fi
    if set_up; then echo "Windows:   set up (~/.winboat)"; else echo "Windows:   not set up yet (open WinBoat from the menu)"; fi
    if id -nG 2>/dev/null | grep -qw docker; then echo "Docker:    you are in the docker group"; else echo "Docker:    not in the docker group yet (log out and in after installing)"; fi
    if have docker && docker_ok; then
        echo "Container: $(docker container inspect -f '{{.State.Status}}' "$CONTAINER" 2>/dev/null)"
    fi
    if cmd_ready; then echo ".exe files: open in WinBoat"; else echo ".exe files: open with peloader / Wine"; fi
}

cmd_ready() { installed && set_up && have docker && docker_ok; }

cmd_setup() {
    installed || { msg "WinBoat is not installed (sudo seal-winboat install)"; return 1; }
    setsid /opt/winboat/winboat >/dev/null 2>&1 < /dev/null &
}

# compose_value <KEY>: a value from WinBoat's docker-compose.yml environment ("KEY: value").
compose_value() {
    sed -n "s/^[[:space:]]*$1:[[:space:]]*\"\{0,1\}\([^\"]*\)\"\{0,1\}[[:space:]]*\$/\1/p" "$COMPOSE" | head -n1
}

rdp_port() { docker port "$CONTAINER" 3389/tcp 2>/dev/null | sed -n 's/.*:\([0-9][0-9]*\)$/\1/p' | head -n1; }
port_open() { bash -c "exec 3<>/dev/tcp/127.0.0.1/$1" 2>/dev/null; }

cmd_open() {
    [ $# -ge 1 ] || { msg "usage: seal-winboat open <file> [args...]"; return 2; }
    cmd_ready || { msg "WinBoat's Windows is not set up yet"; return 3; }
    file="$1"; shift
    case "$file" in /*) ;; *) file="$PWD/$file" ;; esac
    [ -e "$file" ] || { msg "$file does not exist"; return 2; }

    # Windows sees only your home folder; anything else (USB sticks, /tmp) is copied in first.
    case "$file" in
        "$HOME"/*,*|"$HOME"/*) ;;
        *)
            stage="$HOME/.cache/seal-winboat"; mkdir -p "$stage"
            cp -f "$file" "$stage/" || { msg "could not copy $file into your home folder"; return 1; }
            file="$stage/$(basename "$file")" ;;
    esac
    case "$file" in *,*)  # FreeRDP's /app: option separates fields with commas
        stage="$HOME/.cache/seal-winboat"; mkdir -p "$stage"
        safe="$stage/$(basename "$file" | tr ',' '_')"; cp -f "$file" "$safe"; file="$safe" ;;
    esac
    rel="${file#"$HOME"/}"
    winpath="\\\\host.lan\\Data\\$(printf '%s' "$rel" | sed 's|/|\\|g')"
    name="$(basename "$file" | sed 's/\.[^.]*$//' | tr -d ",.'\"")"

    # Start Windows if it is not running (first start of the day takes a minute).
    if [ "$(docker container inspect -f '{{.State.Running}}' "$CONTAINER" 2>/dev/null)" != "true" ]; then
        notify "Starting Windows (WinBoat) for $(basename "$file")... this takes about a minute."
        docker start "$CONTAINER" >/dev/null 2>&1 || { msg "could not start WinBoat's Windows (are you in the docker group? log out and in once)"; return 1; }
    fi
    port=""; tries=0
    while [ "$tries" -lt 180 ]; do
        port="$(rdp_port)"
        [ -n "$port" ] && port_open "$port" && break
        sleep 1; tries=$((tries + 1))
    done
    if [ -z "$port" ] || ! port_open "$port"; then
        msg "Windows did not answer within 3 minutes (open WinBoat to see what it is doing)"; return 1
    fi

    user="$(compose_value USERNAME)"; pass="$(compose_value PASSWORD)"
    [ -n "$user" ] || { msg "could not read the Windows user name from $COMPOSE"; return 1; }
    rdp="xfreerdp3"; have xfreerdp3 || rdp="xfreerdp"

    # FreeRDP's cmd:"..." field can't hold quotes of its own: arguments go in as plain words,
    # and files that are opened through cmd.exe / msiexec get a path without spaces.
    args="$*"
    lower="$(printf '%s' "$file" | tr '[:upper:]' '[:lower:]')"
    case "$lower" in
        *.msi|*.bat|*.cmd|*.lnk|*.url)
            case "$winpath" in *" "*)
                stage="$HOME/.cache/seal-winboat"; mkdir -p "$stage"
                safe="$stage/$(basename "$file" | tr ' ' '_')"; cp -f "$file" "$safe"
                winpath="\\\\host.lan\\Data\\$(printf '%s' "${safe#"$HOME"/}" | sed 's|/|\\|g')" ;;
            esac ;;
    esac
    case "$lower" in
        *.msi) program="msiexec.exe"; cmd="/i $winpath${args:+ $args}" ;;
        *.bat|*.cmd) program="cmd.exe"; cmd="/c $winpath${args:+ $args}" ;;
        *.lnk|*.url) program="cmd.exe"; cmd="/c start $winpath" ;;
        *) program="$winpath"; cmd="$args" ;;
    esac

    mkdir -p "$HOME/.cache/seal-winboat"
    # The same FreeRDP options WinBoat uses for its own apps.
    setsid "$rdp" "/u:$user" "/p:$pass" /v:127.0.0.1 "/port:$port" /cert:ignore +clipboard \
        /sound:sys:pulse /microphone:sys:pulse /floatbar /compression -wallpaper /scale-desktop:100 \
        "/wm-class:winboat-$name" "/app:program:$program,name:$name,cmd:\"$cmd\"" \
        >> "$HOME/.cache/seal-winboat/freerdp.log" 2>&1 < /dev/null &
    msg "opened $(basename "$file") in WinBoat's Windows"
}

case "${1:-status}" in
    install) shift; cmd_install "$@" ;;
    status) cmd_status ;;
    ready) cmd_ready ;;
    open) shift; cmd_open "$@" ;;
    setup) cmd_setup ;;
    -h|--help) sed -n '2,19p' "$0" | sed 's/^# \{0,1\}//' ;;
    *) msg "unknown command '$1' (try --help)"; exit 2 ;;
esac

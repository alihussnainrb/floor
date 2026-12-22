#!/usr/bin/env bash
# What running functions takes on a server (docs/functions.md): gVisor, the network helper it
# uses (passt) and Bun, pinned and checksummed in /usr/local/lib/floor, and the systemd unit,
# mount and permissions floord starts instances with. install.sh runs it, and so does CI, to test
# the sandbox the way servers have it. Run it as root; running it again changes only what's old.
#
#   install-functions.sh          all of it
#   install-functions.sh tools    only the programs (for `[functions] runner = "gvisor"`)
set -euo pipefail
umask 022

here="$(cd "$(dirname "$0")" && pwd)"
lib=/usr/local/lib/floor

die() { printf 'install-functions.sh: %s\n' "$*" >&2; exit 1; }
[ "$(id -u)" -eq 0 ] || die "run as root"

# Pinned releases and their checksums, from each project's own.
GVISOR=20261222.0
BUN=1.4.5
# Ubuntu 26.04's package, for its program only: Ubuntu 24.04's own is too old for gVisor (it
# needs passt from July 2024 on), and what this one links to is in every system Floor runs on.
PASST=0.0~git20260120.386b5f5-1
case "$(uname -m)" in
    x86_64)
        gvisor_arch=x86_64 bun_arch=x64-baseline deb_arch=amd64 ubuntu=http://archive.ubuntu.com/ubuntu
        gvisor_sha=f8ce54cdfd63a4c2a95bc07f38b7b0f6a96c06bc2f7031d8390c1f6745bb6202f74694adae80c803128c4d7364e6e6f42d4bd5889f9df61070e04c022352cbfd
        bun_sha=dcb23a18a1c2fff12d57bcef696dbbb42eb67fde29f43816ecb595459a24c463
        passt_sha=49eaf773c120432bdf439d26d3de4d9867116580a819e6eba815b600c45b9840
        ;;
    aarch64)
        gvisor_arch=aarch64 bun_arch=aarch64 deb_arch=arm64 ubuntu=http://ports.ubuntu.com/ubuntu-ports
        gvisor_sha=72e4bb6e120755991e43f2b6255447dfa61625d97f69e543edf8a81b01625287a0b873deddfbdcd0761015eda144d6ed63243aea0135b8b3e37034127464a4f7
        bun_sha=18656a3bf0ea5641f5796ae4213b75255579a70a0fded2f337933785568cdf84
        passt_sha=286241bcb83670aab48764820c4633b848c33d17ff56e20039b7ac52355930e4
        ;;
    *) die "needs x86_64 or aarch64; this is $(uname -m)" ;;
esac

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

fetch() { # url checksum file
    curl -fsSL --retry 3 -o "$work/$3" "$1"
    local sum=sha256sum
    [ "${#2}" -eq 128 ] && sum=sha512sum
    echo "$2  $work/$3" | "$sum" -c --quiet - || die "checksum mismatch for $1"
}
have() { [ "$(cat "$lib/$1.version" 2>/dev/null)" = "$2" ]; }
done_with() { echo "$2" > "$lib/$1.version"; }
put() { # name version folder program: a version is a folder, and $lib/name a link to it
    local to="$lib/$1-$2"
    rm -rf "$to"
    cp -r "$3" "$to"
    chmod -R u=rwx,go=rx "$to"
    "$to/$4" --version >/dev/null || die "$4 doesn't run here"
    ln -sfn "$1-$2" "$lib/$1.new" && mv -fT "$lib/$1.new" "$lib/$1"
    find "$lib" -mindepth 1 -maxdepth 1 -type d -name "$1-*" ! -name "$1-$2" -exec rm -rf {} +
    done_with "$1" "$2"
}

tools() {
    local missing=()
    command -v zstd >/dev/null || missing+=(zstd)
    command -v unzip >/dev/null || missing+=(unzip)
    if [ "${#missing[@]}" -gt 0 ]; then
        DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends "${missing[@]}"
    fi
    install -d -m 0755 "$lib"
    # Each replaced whole and by a rename: running instances keep the program they have.
    if ! have gvisor "$GVISOR"; then
        fetch "https://storage.googleapis.com/gvisor/releases/release/$GVISOR/$gvisor_arch/gvisor.tar.zstd" \
            "$gvisor_sha" gvisor.tar.zstd
        mkdir "$work/gvisor"
        tar --zstd -xf "$work/gvisor.tar.zstd" -C "$work/gvisor" --no-same-owner
        [ -f "$work/gvisor/runsc" ] && [ -d "$work/gvisor/gvisor-bin" ] || die "gVisor's archive isn't as expected"
        # runsc looks for gvisor-bin next to itself.
        rm "$work/gvisor/containerd-shim-runsc-v1"
        put gvisor "$GVISOR" "$work/gvisor" runsc
    fi
    if ! have passt "$PASST"; then
        fetch "$ubuntu/pool/universe/p/passt/passt_${PASST}_$deb_arch.deb" "$passt_sha" passt.deb
        dpkg-deb -x "$work/passt.deb" "$work/passt"
        for p in passt passt.avx2; do
            [ -f "$work/passt/usr/bin/$p" ] || continue
            install -m 0755 "$work/passt/usr/bin/$p" "$lib/$p.new" && mv -f "$lib/$p.new" "$lib/$p"
        done
        "$lib/passt" --version >/dev/null || die "passt doesn't run here"
        done_with passt "$PASST"
    fi
    if ! have bun "$BUN"; then
        fetch "https://github.com/oven-sh/bun/releases/download/bun-v$BUN/bun-linux-$bun_arch.zip" "$bun_sha" bun.zip
        unzip -q "$work/bun.zip" -d "$work/bun"
        # In a folder of its own: sandboxes have the whole folder.
        put bun "$BUN" "$work/bun/bun-linux-$bun_arch" bun
    fi
    # Ubuntu lets only programs with a profile make the user namespaces a sandbox is made of.
    if [ -d /etc/apparmor.d ] && [ -e /proc/sys/kernel/apparmor_restrict_unprivileged_userns ]; then
        install -m 0644 "$here/config/floor-functions.apparmor" /etc/apparmor.d/floor-functions
        apparmor_parser -r /etc/apparmor.d/floor-functions
    fi
}

service() {
    id floor >/dev/null 2>&1 || die "no floor user yet: install.sh makes it"
    install -m 0644 "$here/systemd/floor-fn@.service" /etc/systemd/system/floor-fn@.service
    install -m 0644 "$here/systemd/floorfn.slice" /etc/systemd/system/floorfn.slice
    install -m 0644 "$here/systemd/run-floorfn.mount" /etc/systemd/system/run-floorfn.mount
    install -d -m 0755 /etc/polkit-1/rules.d
    install -m 0644 "$here/config/floor-apps.rules" /etc/polkit-1/rules.d/50-floor-apps.rules
    systemctl daemon-reload
    systemctl enable run-floorfn.mount >/dev/null 2>&1
    # Mounted already: this gives it the options it has now, and leaves what's in it.
    systemctl reload-or-restart run-floorfn.mount
}

tools
[ "${1:-}" = tools ] || service

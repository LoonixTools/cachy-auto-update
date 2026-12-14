#!/usr/bin/env bash
#
# Builds the tarball for Arch Linux into dist/. The AUR package
# cachy-auto-update-bin is made from it, so nobody has to build Rune.
#
# It holds what `make install` produced, under a folder named like the
# tarball.
#
# Needs: make, cargo, a C compiler, libxkbcommon, scdoc, zstd.

set -euo pipefail

here="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
version="${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/Cargo.toml" | head -1)}"
name="cachy-auto-update-$version-arch-$(uname -m)"

# The flags Arch builds its own packages with: hardening, and full RELRO.
if [[ -f /etc/makepkg.conf ]]; then
	# shellcheck source=/dev/null
	source /etc/makepkg.conf
	export CFLAGS LDFLAGS RUSTFLAGS
fi

for tool in scdoc cargo zstd; do
	command -v "$tool" > /dev/null || { echo "$0: $tool is not installed" >&2; exit 1; }
done

root="$(mktemp -d)"
trap 'rm -rf -- "$root"' EXIT
dest="$root/$name"

make -C "$here" build PREFIX=/usr
make -C "$here" install DESTDIR="$dest" PREFIX=/usr

install -Dm644 "$here/LICENSE" "$dest/usr/share/licenses/cachy-auto-update/LICENSE"

mkdir -p "$here/dist"
out="$here/dist/$name.tar.zst"
tar -C "$root" --owner=0 --group=0 --numeric-owner --sort=name \
	-I 'zstd -19 -T0' -cf "$out" "$name"

echo "$out"

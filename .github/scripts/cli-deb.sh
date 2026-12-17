#!/usr/bin/env bash
# Builds hoplens_<version>_<arch>.deb from the static (musl) CLI binary, so
# one package installs on any Debian or Ubuntu, old ones included: it has no
# dependencies. Used by .github/workflows/cli-release.yml; see docs/release.md.
#
# Usage: cli-deb.sh <musl target> <version> <binary> <licenses.md> <out dir> <gen dir>
# <gen dir> holds man/ and complete/ from `hoplens man --dir` and
# `hoplens completions --dir`.
set -euo pipefail

target=$1 version=$2 binary=$3 licenses=$4 out=$5 gen=$6
case "$target" in
  x86_64-unknown-linux-musl) arch=amd64 ;;
  aarch64-unknown-linux-musl) arch=arm64 ;;
  *) echo "cli-deb.sh: no Debian architecture for $target" >&2; exit 1 ;;
esac
root=$(cd "$(dirname "$0")/../.." && pwd)

pkg=$(mktemp -d)
trap 'rm -rf "$pkg"' EXIT
chmod 755 "$pkg" # mktemp makes it 0700, and it becomes the package's "./"
install -Dm755 "$binary" "$pkg/usr/bin/hoplens"
# Symbols out of the package (the .tar.gz archives keep them for backtraces).
strip --strip-unneeded --remove-section=.comment --remove-section=.note "$pkg/usr/bin/hoplens"
# Manual pages (compressed, as Debian policy asks) and completion scripts
# where bash-completion, zsh and fish look for packaged ones.
for page in "$gen"/man/*.1; do
  install -Dm644 "$page" "$pkg/usr/share/man/man1/$(basename "$page")"
  gzip -9n "$pkg/usr/share/man/man1/$(basename "$page")"
done
install -Dm644 "$gen/complete/hoplens.bash" "$pkg/usr/share/bash-completion/completions/hoplens"
install -Dm644 "$gen/complete/_hoplens" "$pkg/usr/share/zsh/vendor-completions/_hoplens"
install -Dm644 "$gen/complete/hoplens.fish" "$pkg/usr/share/fish/vendor_completions.d/hoplens.fish"
doc="$pkg/usr/share/doc/hoplens"
install -Dm644 "$root/docs/cli.md" "$doc/README.md"
install -Dm644 "$licenses" "$doc/THIRD-PARTY-LICENSES.md"
# A Debian changelog for this version, pointing at the release notes.
notes="$root/docs/releases/v$version.md"
summary=$(head -1 "$notes" 2>/dev/null || true)
{
  echo "hoplens ($version) stable; urgency=medium"
  echo
  # Changelog lines stay under 80 columns.
  [ -z "$summary" ] || fold -s -w 74 <<<"$summary" | sed -e 's/ *$//' -e '1s/^/  * /' -e '2,$s/^/    /'
  echo "  * Release notes: https://github.com/rusnino/hoplens/releases/tag/v$version"
  echo
  echo " -- Ruslan Fomin <rusnino@users.noreply.github.com>  $(date -R -d "@${SOURCE_DATE_EPOCH:-$(date +%s)}")"
} | gzip -9n >"$doc/changelog.gz"
chmod 644 "$doc/changelog.gz"
# The binary is static on purpose (Rust, musl): on x86-64 a static-pie, an
# ELF of type DYN without NEEDED entries that lintian takes for a shared
# library; on ARM64 a plain static executable.
install -d "$pkg/usr/share/lintian/overrides"
cat >"$pkg/usr/share/lintian/overrides/hoplens" <<'OVERRIDE'
# Static by design (Rust, musl): the package has no dependencies.
hoplens: shared-library-lacks-prerequisites [usr/bin/hoplens]
hoplens: statically-linked-binary [usr/bin/hoplens]
OVERRIDE
chmod 644 "$pkg/usr/share/lintian/overrides/hoplens"
# Machine-readable copyright file (DEP-5). The binary is static, so the
# crates linked into it are listed, with their licences, beside it.
{
  cat <<EOF
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: hoplens
Upstream-Contact: Ruslan Fomin <rusnino@users.noreply.github.com>
Source: https://github.com/rusnino/hoplens
Comment: The binary is statically linked; the Rust crates in it and their
 licences are listed in /usr/share/doc/hoplens/THIRD-PARTY-LICENSES.md.

Files: *
Copyright: $(sed -n 's/^Copyright (c) //p' "$root/LICENSE-MIT" | head -1)
License: MIT or Apache-2.0

License: MIT
EOF
  # The MIT text after its title and copyright lines, as a DEP-5 block.
  sed -n '/^Permission is hereby granted/,$p' "$root/LICENSE-MIT" |
    sed -e 's/^$/./' -e 's/^/ /'
  cat <<EOF

License: Apache-2.0
 On Debian systems, the full text of the Apache License, Version 2.0 is in
 /usr/share/common-licenses/Apache-2.0.
EOF
} >"$doc/copyright"
chmod 644 "$doc/copyright"

size=$(du -sk --exclude=DEBIAN "$pkg" | cut -f1)
mkdir -p "$pkg/DEBIAN"
cat >"$pkg/DEBIAN/control" <<EOF
Package: hoplens
Version: $version
Architecture: $arch
Maintainer: Ruslan Fomin <rusnino@users.noreply.github.com>
Installed-Size: $size
Section: net
Priority: optional
Homepage: https://github.com/rusnino/hoplens
Description: network diagnostics: ping, traceroute report, path MTU, DNS
 hoplens is the command-line tool of HopLens: ping, an mtr-like traceroute
 report on one Paris flow, path MTU discovery, DNS, WHOIS and ASN lookups,
 the public addresses, local interfaces and a TCP port scan, as text or
 JSON. It needs no root: ICMP goes through unprivileged ping sockets
 (sysctl net.ipv4.ping_group_range).
EOF

# Checksums of the installed files, for debsums.
(cd "$pkg" && find . -type f ! -path './DEBIAN/*' -printf '%P\0' | sort -z | xargs -0 md5sum) >"$pkg/DEBIAN/md5sums"
chmod 644 "$pkg/DEBIAN/md5sums"

mkdir -p "$out"
deb="$out/hoplens_${version}_${arch}.deb"
# xz, not the zstd default of newer dpkg: Debian 11 cannot read zstd.
dpkg-deb --root-owner-group -Zxz --build "$pkg" "$deb" >/dev/null
(cd "$out" && sha256sum "$(basename "$deb")" >"$(basename "$deb").sha256")
echo "$deb"

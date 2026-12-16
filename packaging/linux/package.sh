#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

fail() {
    printf '%s\n' "$*" >&2
    exit 1
}

[[ $# == 3 ]] || fail "Usage: $0 VERSION BINARY OUTPUTDIR"
version=$1
[[ $version =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] || fail 'VERSION must be X.Y.Z'
[[ $(uname -m) == x86_64 ]] || fail 'Linux packaging requires an x86_64 host'
binary=$(realpath -- "$2")
[[ -f $binary ]] || fail "Missing input binary: $binary"

elf_info=$(readelf --file-header --version-info --wide -- "$binary")
if [[ ! $elf_info =~ Class:[[:blank:]]+ELF64 || ! $elf_info =~ Machine:[[:blank:]]+Advanced\ Micro\ Devices\ X86-64 ]]; then
    fail "Expected an x86_64 ELF binary: $binary"
fi
# Record the minimum glibc from the input, not the packager's host.
glibc_version=$(awk '$2 == "Name:" && $5 != "WEAK" && $3 ~ /^GLIBC_[0-9]+(\.[0-9]+)+$/ { print substr($3, 7) }' <<< "$elf_info" | sort -V | tail -n 1)
[[ -n $glibc_version ]] || fail "No glibc version requirements found in: $binary"
export VGN_PACKAGE_VERSION="$version" VGN_GLIBC_VERSION="$glibc_version"

package_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_dir=$(cd -- "$package_dir/../.." && pwd)
mkdir -p -- "$3"
output_dir=$(cd -- "$3" && pwd)
asset="vgn-tools-$version-linux-x86_64"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
cd -- "$work"
umask 022

nfpm_version=2.43.4
nfpm_archive="nfpm_${nfpm_version}_Linux_x86_64.tar.gz"
nfpm_sha256=cafb544650cb0305d1b164fc0ab261eb77a81af324e18011282d326b326d20fb
curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
    --retry 2 --connect-timeout 15 --max-time 120 --output "$nfpm_archive" \
    "https://github.com/goreleaser/nfpm/releases/download/v${nfpm_version}/${nfpm_archive}"
printf '%s  %s\n' "$nfpm_sha256" "$nfpm_archive" | sha256sum --check --status || fail 'nFPM archive SHA-256 mismatch'
tar -xzf "$nfpm_archive" nfpm

install -Dm755 -- "$binary" portable/vgn-tools
install -Dm644 -- "$repo_dir/LICENSE" portable/LICENSE
install -Dm644 -- "$repo_dir/linux/70-vgn-tools.rules" portable/70-vgn-tools.rules
install -Dm644 -- "$repo_dir/linux/vgn-tools.desktop" portable/vgn-tools.desktop
install -Dm644 -- "$repo_dir/assets/vgn.png" portable/vgn-tools.png
install -m755 -- "$package_dir/postinstall.sh" postinstall.sh
printf '%s' deb > deb.install
printf '%s' rpm > rpm.install

for format in deb rpm; do
    ./nfpm package --config "$package_dir/nfpm.yaml" --packager "$format" --target "$asset.$format"
done
mkdir portable/data
install -m644 -- "$package_dir/../README.txt" portable/README.txt
tar -C portable --owner=0 --group=0 --numeric-owner -cJf "$asset.tar.xz" \
    vgn-tools data README.txt LICENSE 70-vgn-tools.rules vgn-tools.desktop vgn-tools.png

for format in deb rpm tar.xz; do
    mv -fT -- "$asset.$format" "$output_dir/$asset.$format"
done
mv -fT -- portable/vgn-tools "$output_dir/$asset"

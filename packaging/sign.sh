#!/usr/bin/env bash
set -euo pipefail
[[ $# == 3 && $1 =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo 'Usage: sign.sh VERSION DIRECTORY PRIVATE_KEY.pem' >&2; exit 1; }
prefix=vgn-tools-$1
key=$(realpath "$3")
public=$(tr -d '[:space:]' < "$(dirname "$0")/update-key.hex")
der=$(openssl pkey -in "$key" -pubout -outform DER | od -An -v -tx1 | tr -d '[:space:]')
[[ $der == "302a300506032b6570032100$public" ]] || { echo 'Wrong Ed25519 signing key' >&2; exit 1; }
cd "$2"
sha256sum "$prefix"-linux-x86_64{,.deb,.rpm,.tar.xz} "$prefix"-windows-x86_64{.exe,-portable.zip,-setup.exe} > SHA256SUMS
openssl pkeyutl -sign -rawin -inkey "$key" -in SHA256SUMS -out SHA256SUMS.sig
openssl pkeyutl -verify -rawin -inkey "$key" -in SHA256SUMS -sigfile SHA256SUMS.sig
sha256sum --check SHA256SUMS

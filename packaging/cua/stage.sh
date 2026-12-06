#!/usr/bin/env bash
# Stage the exact qualified MIT Cua Driver bundle; never installs its optional helpers.
set -euo pipefail
out=${1:?destination}
cache=${2:?build cache}
version=0.47.5
sha=92aea1f7ec0a6368f781d13bba2ee0ce228859ea32841595836ee1648d3426da
url=https://github.com/trycua/cua/releases/download/cua-driver-rs-v0.47.5/cua-driver-rs-0.47.5-linux-x86_64-binary.tar.gz
mkdir -p "$cache" "$out"
archive=${IBARA_CUA_ARCHIVE:-$cache/cua-driver-0.47.5.tar.gz}
if [[ ! -f $archive ]];then
 curl -fsSL --proto '=https' --proto-redir '=https' --connect-timeout 15 --max-time 180 --max-filesize 536870912 "$url" -o "$archive.partial"
 printf '%s  %s
' "$sha" "$archive.partial" | sha256sum -c - >/dev/null
 mv "$archive.partial" "$archive"
fi
printf '%s  %s
' "$sha" "$archive" | sha256sum -c - >/dev/null
stage=$(mktemp -d "$cache/cua-stage.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
tar -xzf "$archive" --no-same-owner -C "$stage" cua-driver cua-cursor-theme libcua_driver_sdk.so cua_driver_node_runtime.node cua_driver_abi.h
for file in cua-driver cua-cursor-theme;do install -m755 "$stage/$file" "$out/$file";done
for file in libcua_driver_sdk.so cua_driver_node_runtime.node cua_driver_abi.h;do install -m644 "$stage/$file" "$out/$file";done
install -m644 "$(dirname "$0")/LICENSE" "$out/LICENSE"
printf '{"version":"%s","archive_sha256":"%s","source_commit":"e936317a55bc51717c35af9707b69390dd3f5cef","url":"%s"}
' "$version" "$sha" "$url" > "$out/provenance.json"

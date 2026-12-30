#!/bin/bash
# Puts a setup on the repository's `builds` branch, where installed copies look for updates:
#   packaging/windows/publish.sh <Nightglass-Setup.exe>
set -eu
setup=$(realpath "$1"); root=$(cd "$(dirname "$0")/../.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
work=$(mktemp -d); trap 'git -C "$root" worktree remove --force "$work"' EXIT
if git -C "$root" fetch -q origin builds 2>/dev/null; then
  git -C "$root" worktree add -q --detach "$work" FETCH_HEAD
else
  git -C "$root" worktree add -q --detach "$work"; git -C "$work" switch -q --orphan builds-new
fi
cp "$setup" "$work/Nightglass-Setup.exe"
printf '{\n  "version": "%s",\n  "file": "Nightglass-Setup.exe",\n  "sha256": "%s"\n}\n' "$version" "$(sha256sum "$setup" | cut -d' ' -f1)" > "$work/latest.json"
git -C "$work" add -A; git -C "$work" commit -qm "Nightglass $version"; git -C "$work" push -q origin HEAD:refs/heads/builds
echo "Published $version"

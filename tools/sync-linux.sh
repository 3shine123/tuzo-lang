#!/usr/bin/env bash
set -euo pipefail

machine="${1:-}"
source_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if ! command -v orb >/dev/null 2>&1; then
    printf 'error: orb is required to sync into OrbStack\n' >&2
    exit 1
fi

if (( $# != 2 )); then
    printf 'Usage: %s ORBSTACK_MACHINE GIT_REVISION\n' "$0" >&2
    exit 2
fi

snapshot=$(git -C "$source_root" rev-parse --verify --end-of-options "$2^{tree}")
remote_root=$(git -C "$source_root" archive --format=tar "$snapshot" | orb -m "$machine" bash -c '
    set -euo pipefail
    destination=$(mktemp -d "$HOME/tuzo-src.XXXXXXXX")
    tar -xf - -C "$destination"
    printf "%s\n" "$destination"
')

printf 'Synced Git tree %s to %s on %s.\n' "$snapshot" "$remote_root" "$machine"

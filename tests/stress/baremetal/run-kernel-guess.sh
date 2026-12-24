#!/usr/bin/env bash
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
exec bash "$here/../../../examples/06_arm64-kernel/run.sh" "$@"

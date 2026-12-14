#!/usr/bin/env bash
export LC_ALL=C
# Usage: ./test_all.sh [-jN]

cd "$(dirname "$0")"

# Python env: test_all.py needs `rich` (system Pythons are PEP 668-locked on
# macOS). Use the project .venv, building it on first use; fall back to the
# system python3 when venv creation is impossible — the runner then fails on
# the import with its own clear error instead of one from here.
PY=.venv/bin/python
if [ ! -x "$PY" ]; then
    if python3 -m venv .venv 2>/dev/null && .venv/bin/pip -q install rich 2>/dev/null; then
        :
    else
        rm -rf .venv
        PY=python3
    fi
fi
exec "$PY" test_all.py "$@"

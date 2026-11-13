#!/usr/bin/env python3
"""LLDB front end for `tuzoc map` — Tuzo breakpoints and frame back-mapping.

LLDB/GDB speak in generated-C file/line; Tuzo speaks in `.tuzo`/`.htu`
file/line. This script is the debugger half of 阶段 6: it asks `tuzoc map`
(the single translation point, built on the `.tuzo.map` sidecar) instead of
inventing a second mapping. GDB support uses the same subcommand from a shell
(see docs/plans/source_locations_debug_lsp_plan.md 阶段 6).

Load it in lldb:

    (lldb) command script import tools/tuzo_lldb.py

Then:

    (lldb) tuzo-tuzoc /path/to/tuzoc          # if tuzoc is not on PATH
    (lldb) tuzo-load app.tuzo.map             # sidecar for the current build
    (lldb) tuzo-breakpoint src/main.tuzo:42   # -> breakpoints on every C site
    (lldb) tuzo-frame                         # Tuzo position of frame #0
    (lldb) tuzo-frames                        # ... of every mapped frame
    (lldb) tuzo-c-line 2 src/main.tuzo:42     # raw translation, no breakpoint
    (lldb) tuzo-hook on|off                   # annotate every stop automatically
    (lldb) tuzo-info                          # what the loaded map covers

Build the binary with `-g -np-map`: `#line` directives already make plain
`breakpoint set -f main.tuzo -l 42` work in many cases, but the sidecar knows
every site a line compiled to (patterns/ARC/async lower one line into several
C sites), and frame back-mapping needs the generated-C side.
"""

import os
import subprocess

try:
    import lldb  # noqa: F401  (only available inside lldb)
except ImportError:  # imported by py_compile / unit tests
    lldb = None

_state = {
    "map": None,
    "tuzoc": os.environ.get("TUZO_TUZOC") or "tuzoc",
}


def _tuzoc(args):
    """Run `tuzoc map …`; returns (exit code, stdout, stderr)."""
    cmd = [_state["tuzoc"], "map"] + [str(a) for a in args]
    try:
        done = subprocess.run(cmd, capture_output=True, text=True)
    except OSError as exc:
        return 127, "", "cannot run {}: {}".format(_state["tuzoc"], exc)
    return done.returncode, done.stdout, done.stderr


def _sources(map_path):
    """['/abs/main.tuzo', …] from the sidecar, without trusting its state."""
    code, out, err = _tuzoc(["info", map_path, "--json"])
    if code != 0:
        raise RuntimeError(err.strip() or "tuzoc map info failed")
    import json
    return json.loads(out)


def _require_map(result):
    if _state["map"] is None:
        result.PutCString("error: no source map loaded — run `tuzo-load <file.tuzo.map>`")
        return False
    return True


def tuzo_tuzoc(debugger, command, result, internal_dict):
    """tuzo-tuzoc <path> — which tuzoc binary to ask."""
    path = command.strip()
    if not path:
        result.PutCString("tuzoc binary: {}\n".format(_state["tuzoc"]))
        return
    _state["tuzoc"] = path
    result.PutCString("tuzoc binary: {}\n".format(path))


def tuzo_load(debugger, command, result, internal_dict):
    """tuzo-load <sidecar.tuzo.map> — load (and validate) a build's source map."""
    path = command.strip()
    if not path:
        result.PutCString("usage: tuzo-load <file.tuzo.map>\n")
        return
    if not os.path.exists(path):
        result.PutCString("error: no such file: {}\n".format(path))
        return
    try:
        doc = _sources(path)
    except RuntimeError as exc:
        result.PutCString("error: {}\n".format(exc))
        return
    _state["map"] = path
    _state["source_names"] = tuple(
        os.path.basename(s.get("path") or "") for s in doc.get("sources", [])
    )
    generated_path = doc.get("generated_path") or ""
    _state["generated_name"] = os.path.basename(generated_path) if generated_path else None
    result.PutCString(
        "loaded {}\n  primary source: {}\n  generated C:    {}\n  sources: {}\n".format(
            path,
            doc.get("primary_source", "?"),
            doc.get("generated_path") or "(unnamed temp file)",
            ", ".join(s.get("path", "?") for s in doc.get("sources", [])),
        )
    )
    if doc.get("stale"):
        result.PutCString(
            "warning: the generated C no longer matches the map's recorded hash; "
            "`tuzoc map` refuses translations — rebuild with -np-map\n"
        )


def tuzo_info(debugger, command, result, internal_dict):
    """tuzo-info — what the loaded map covers."""
    if not _require_map(result):
        return
    code, out, err = _tuzoc(["info", _state["map"]])
    result.PutCString(out if code == 0 else err)


def _translate_to_c(source_line):
    code, out, err = _tuzoc(["to-c", _state["map"], source_line, "--json"])
    if code != 0:
        raise RuntimeError(err.strip() or "tuzoc map to-c failed")
    import json
    return json.loads(out)


def tuzo_c_line(debugger, command, result, internal_dict):
    """tuzo-c-line <c-line>            — generated C line -> Tuzo position
       tuzo-c-line <source-path:line>  — Tuzo position -> generated C lines"""
    if not _require_map(result):
        return
    target = command.strip()
    if not target:
        result.PutCString("usage: tuzo-c-line <c-line|source-path:line>\n")
        return
    if ":" in target and not target.rsplit(":", 1)[1].isdigit():
        # A bare "<file.c>:<line>" that parsed as a path with no line is a typo.
        pass
    try:
        if _looks_like_source(target):
            doc = _translate_to_c(target)
            result.PutCString(
                "{}:{} -> {} ({} site{})\n".format(
                    doc.get("source", "?"),
                    doc.get("line", "?"),
                    doc.get("generated") or "(generated C)",
                    ", ".join(str(n) for n in doc.get("c_lines", [])),
                    "" if len(doc.get("c_lines", [])) == 1 else "s",
                )
            )
        else:
            code, out, err = _tuzoc(["to-tuzo", _state["map"], target, "--json"])
            if code != 0:
                raise RuntimeError(err.strip() or "tuzoc map to-tuzo failed")
            import json
            loc = json.loads(out)
            result.PutCString("{}:{}\n".format(loc["path"], loc["line"]))
    except RuntimeError as exc:
        result.PutCString("error: {}\n".format(exc))


def _looks_like_source(target):
    """`<path>:<line>` vs a bare generated-C line number."""
    head, _, tail = target.rpartition(":")
    return bool(head) and tail.isdigit()


def tuzo_breakpoint(debugger, command, result, internal_dict):
    """tuzo-breakpoint <source-path:line> — set a breakpoint on every C site."""
    if not _require_map(result):
        return
    target = command.strip()
    if not _looks_like_source(target):
        result.PutCString("usage: tuzo-breakpoint <source-path:line>\n")
        return
    try:
        doc = _translate_to_c(target)
    except RuntimeError as exc:
        result.PutCString("error: {}\n".format(exc))
        return
    c_file = doc.get("generated") or ""
    if not c_file or not os.path.exists(c_file):
        # compile/run builds use a temp .c that no longer exists; #line still
        # carries the .tuzo name, so a plain source breakpoint is the fallback.
        src = doc.get("source", target.rsplit(":", 1)[0])
        debugger.HandleCommand(
            "breakpoint set --file {} --line {}".format(
                os.path.basename(src), doc.get("line")
            )
        )
        result.PutCString(
            "no generated C on disk; set a source breakpoint on {}:{}\n".format(
                src, doc.get("line")
            )
        )
        return
    for c_line in doc.get("c_lines", []):
        debugger.HandleCommand(
            "breakpoint set --file {} --line {}".format(os.path.basename(c_file), c_line)
        )
    result.PutCString(
        "{}:{} -> {} site(s) in {}\n".format(
            doc.get("source", "?"),
            doc.get("line", "?"),
            len(doc.get("c_lines", [])),
            c_file,
        )
    )


def _frame_location(frame):
    """Map one frame's location to Tuzo; or None.

    A debug build carries `#line` directives, so LLDB often reports the frame
    already in `.tuzo`/.htu terms — in that case the position is the answer.
    Only frames that report the generated C file need a `to-tuzo` lookup.
    """
    if _state["map"] is None:
        return None
    line_entry = frame.GetLineEntry()
    if line_entry is None or not line_entry.IsValid():
        return None
    spec = line_entry.GetFileSpec()
    if spec is None or not spec.GetFilename():
        return None
    name = spec.GetFilename()
    directory = spec.GetDirectory() or ""
    if name in _state.get("source_names", ()):
        # `#line` already attributed this frame to the Tuzo source.
        return "{}:{}{}".format(
            os.path.join(directory, name) if directory else name, "", line_entry.GetLine()
        )
    generated = _state.get("generated_name")
    if generated and name != generated:
        return None
    code, out, err = _tuzoc(
        ["to-tuzo", _state["map"], "{}:{}".format(os.path.join(directory, name), line_entry.GetLine())]
    )
    if code != 0:
        return None
    return out.strip()


def tuzo_frame(debugger, command, result, internal_dict):
    """tuzo-frame — Tuzo position of frame #0."""
    if not _require_map(result):
        return
    frame = debugger.GetSelectedTarget().GetProcess().GetSelectedThread().GetFrameAtIndex(0)
    loc = _frame_location(frame)
    if loc is None:
        result.PutCString("frame #0 has no Tuzo source position\n")
        return
    result.PutCString("{}\n".format(loc))


def tuzo_frames(debugger, command, result, internal_dict):
    """tuzo-frames — Tuzo position of every mapped frame."""
    if not _require_map(result):
        return
    thread = debugger.GetSelectedTarget().GetProcess().GetSelectedThread()
    shown = False
    for index in range(thread.GetNumFrames()):
        loc = _frame_location(thread.GetFrameAtIndex(index))
        if loc is None:
            continue
        result.PutCString("frame #{}: {}\n".format(index, loc))
        shown = True
    if not shown:
        result.PutCString("no frame mapped back to Tuzo source\n")


class TuzoStopHook:
    """Stop hook: annotate each stop with frame #0's Tuzo position."""

    def stop(self, frame, bp_loc, internal_dict):
        loc = _frame_location(frame)
        if loc is not None:
            print("tuzo: {}".format(loc))
        return False


def tuzo_hook(debugger, command, result, internal_dict):
    """tuzo-hook on|off — annotate every stop with the Tuzo position."""
    want = command.strip().lower()
    if want not in ("on", "off"):
        result.PutCString("usage: tuzo-hook on|off\n")
        return
    if want == "off":
        debugger.HandleCommand("target stop-hook delete")
        result.PutCString("stop hook removed\n")
        return
    debugger.HandleCommand("target stop-hook add -P tuzo_lldb.TuzoStopHook")
    result.PutCString("stop hook installed\n")


def __lldb_init_module(debugger, internal_dict):
    commands = [
        ("tuzo-tuzoc", tuzo_tuzoc),
        ("tuzo-load", tuzo_load),
        ("tuzo-info", tuzo_info),
        ("tuzo-c-line", tuzo_c_line),
        ("tuzo-breakpoint", tuzo_breakpoint),
        ("tuzo-frame", tuzo_frame),
        ("tuzo-frames", tuzo_frames),
        ("tuzo-hook", tuzo_hook),
    ]
    for name, func in commands:
        debugger.HandleCommand(
            "command script add -f tuzo_lldb.{func} {name}".format(
                func=func.__name__, name=name
            )
        )
    print("tuzoc source-map adapter loaded: tuzo-load / tuzo-breakpoint / tuzo-frames")
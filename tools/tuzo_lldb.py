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
    (lldb) tuzo-load app.tuzo.map             # one sidecar per translated TU
    (lldb) tuzo-load app.tuzo.map lib.tuzo.map  # multi-input build: load them together
    (lldb) tuzo-breakpoint src/main.tuzo:42   # -> breakpoints on every C site
    (lldb) tuzo-frame                         # Tuzo position of frame #0
    (lldb) tuzo-frames                        # ... of every mapped frame
    (lldb) tuzo-vars                          # user locals, compiler temporaries hidden
    (lldb) tuzo-vars --all                    # ... including __tuzo_* temporaries
    (lldb) tuzo-next                          # step over until the Tuzo source line changes
    (lldb) tuzo-step                          # step into; generated helpers fall back to step-over
    (lldb) tuzo-step-expr                     # step to the next expression (sub-line position)
    (lldb) tuzo-step-expr --over              # ... without entering called functions
    (lldb) tuzo-where                         # expression-level position of frame #0
    (lldb) tuzo-async                         # nearest async state -> await source line
    (lldb) tuzo-c-line 2 src/main.tuzo:42     # raw translation, no breakpoint
    (lldb) tuzo-hook on|off                   # annotate every stop automatically
    (lldb) tuzo-info                          # what the loaded map covers

Build the binary with `-g -np-map`: `#line` directives already make plain
`breakpoint set -f main.tuzo -l 42` work in many cases, but the sidecar knows
every site a line compiled to (patterns/ARC/async lower one line into several
C sites), and frame back-mapping needs the generated-C side.

A multi-input build writes one sidecar per `.tuzo` input. Load them together;
breakpoints and translations pick the map whose sources cover the requested
file, so sibling-TU debugging needs no manual map switching.
"""

import os
import shlex
import subprocess

try:
    import lldb  # noqa: F401  (only available inside lldb)
except ImportError:  # imported by py_compile / unit tests
    lldb = None

_state = {
    "maps": [],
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
    """The sidecar's `map info --json` document, without trusting its state."""
    code, out, err = _tuzoc(["info", map_path, "--json"])
    if code != 0:
        raise RuntimeError(err.strip() or "tuzoc map info failed")
    import json
    return json.loads(out)


def _maps():
    return _state.get("maps") or []


def _same_path(a, b):
    if not a or not b:
        return False
    return os.path.normcase(os.path.normpath(os.path.abspath(a))) == os.path.normcase(
        os.path.normpath(os.path.abspath(b))
    )


def _map_entry(path, doc):
    generated_path = doc.get("generated_path") or ""
    source_paths = [
        source.get("path") or ""
        for source in doc.get("sources", [])
        if source.get("path")
    ]
    return {
        "path": path,
        "primary_source": doc.get("primary_source") or "",
        "generated_path": generated_path,
        "generated_name": os.path.basename(generated_path) if generated_path else None,
        "source_paths": source_paths,
        "source_names": tuple(os.path.basename(p) for p in source_paths),
        "async_functions": tuple(doc.get("async_functions") or ()),
        "async_states": int(doc.get("async_states") or 0),
        "stale": bool(doc.get("stale")),
    }


def _map_for_source(target):
    """The one loaded sidecar whose `#line` sources include this path.

    Exact (absolute or relative-to-cwd) matches win; a basename match is
    accepted only when it identifies one sidecar. Ambiguity returns None,
    because picking the wrong map would point a breakpoint at wrong code.
    """
    exact = [
        entry
        for entry in _maps()
        if any(_same_path(path, target) for path in entry["source_paths"])
    ]
    if exact:
        primary = [
            entry
            for entry in exact
            if _same_path(entry["primary_source"], target)
        ]
        if len(primary) == 1:
            return primary[0]
        return exact[0] if len(exact) == 1 else None
    base = os.path.basename(target)
    matches = [entry for entry in _maps() if base in entry["source_names"]]
    return matches[0] if len(matches) == 1 else None


def _map_for_generated(name):
    """The sidecar for a generated-C file name/path, or None."""
    if not name:
        return None
    base = os.path.basename(name)
    exact = [
        entry
        for entry in _maps()
        if entry["generated_name"] == base
        and (
            not os.path.dirname(name)
            or _same_path(entry["generated_path"], name)
        )
    ]
    if len(exact) == 1:
        return exact[0]
    matches = [entry for entry in _maps() if entry["generated_name"] == base]
    return matches[0] if len(matches) == 1 else None


def _map_for_async(function):
    matches = [entry for entry in _maps() if function in entry["async_functions"]]
    return matches[0] if len(matches) == 1 else None


def _require_map(result):
    if not _maps():
        result.PutCString(
            "error: no source map loaded — run `tuzo-load <file.tuzo.map> [...]`"
        )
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
    """tuzo-load <sidecar.tuzo.map> [...] — load a build's source maps.

    Multi-input builds write one sidecar per `.tuzo` input; load them
    together and each command picks the map that covers its source.
    """
    try:
        paths = shlex.split(command)
    except ValueError as exc:
        result.PutCString("error: {}\n".format(exc))
        return
    if not paths:
        result.PutCString("usage: tuzo-load <file.tuzo.map> [more.tuzo.map ...]\n")
        return
    entries = []
    for path in paths:
        if not os.path.exists(path):
            result.PutCString("error: no such file: {}\n".format(path))
            return
        try:
            doc = _sources(path)
        except RuntimeError as exc:
            result.PutCString("error: {}\n".format(exc))
            return
        entries.append(_map_entry(path, doc))
    _state["maps"] = entries
    _state["source_lines"] = {}
    result.PutCString(
        "loaded {} source map{}\n".format(
            len(entries), "" if len(entries) == 1 else "s"
        )
    )
    for entry in entries:
        result.PutCString(
            "  {}\n    primary source: {}\n    generated C:    {}\n    sources:        {}\n".format(
                entry["path"],
                entry["primary_source"] or "?",
                entry["generated_path"] or "(unnamed temp file)",
                len(entry["source_paths"]),
            )
        )
        if entry["async_states"]:
            result.PutCString(
                "    async states:   {}\n".format(entry["async_states"])
            )
        if entry["stale"]:
            result.PutCString(
                "    warning: the generated C no longer matches this map's recorded "
                "hash; `tuzoc map` refuses translations — rebuild with -np-map\n"
            )


def tuzo_info(debugger, command, result, internal_dict):
    """tuzo-info — what the loaded maps cover."""
    if not _require_map(result):
        return
    for index, entry in enumerate(_maps()):
        if index:
            result.PutCString("\n")
        result.PutCString("{}\n".format(entry["path"]))
        code, out, err = _tuzoc(["info", entry["path"]])
        result.PutCString(out if code == 0 else err)


def _translate_to_c(source_line, map_path):
    code, out, err = _tuzoc(["to-c", map_path, source_line, "--json"])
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
        if _looks_like_tuzo_source(target):
            source = target.rsplit(":", 1)[0]
            entry = _map_for_source(source)
            if entry is None:
                raise RuntimeError(
                    "no loaded sidecar covers {} (loaded: {})".format(
                        source, _loaded_source_hint()
                    )
                )
            doc = _translate_to_c(target, entry["path"])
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
            map_path = _generated_map_path(target)
            code, out, err = _tuzoc(["to-tuzo", map_path, target, "--json"])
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


def _looks_like_tuzo_source(target):
    head = target.rpartition(":")[0]
    if not head:
        return False
    return head.endswith((".tuzo", ".htu")) or _map_for_source(head) is not None


def _loaded_source_hint():
    names = []
    for entry in _maps():
        names.extend(entry["source_paths"])
    return ", ".join(names) if names else "none"


def _generated_map_path(target):
    """Map for `file.c:line`, or the only loaded map for a bare line."""
    head, _, tail = target.rpartition(":")
    if head and tail.isdigit():
        entry = _map_for_generated(head)
        if entry is not None:
            return entry["path"]
    if len(_maps()) == 1:
        return _maps()[0]["path"]
    raise RuntimeError(
        "generated-C line is ambiguous across {} maps; pass file.c:line".format(
            len(_maps())
        )
    )


def tuzo_breakpoint(debugger, command, result, internal_dict):
    """tuzo-breakpoint <source-path:line> — set a breakpoint on every C site."""
    if not _require_map(result):
        return
    target = command.strip()
    if not _looks_like_source(target):
        result.PutCString("usage: tuzo-breakpoint <source-path:line>\n")
        return
    source = target.rsplit(":", 1)[0]
    entry = _map_for_source(source)
    if entry is None:
        # No sidecar covers this file (for example a hand-written C header
        # compiled into the binary). #line still makes a source breakpoint work.
        line = target.rsplit(":", 1)[1]
        debugger.HandleCommand(
            "breakpoint set --file {} --line {}".format(
                os.path.basename(source), line
            )
        )
        result.PutCString(
            "no loaded sidecar covers {}; set a source breakpoint on {}:{}\n".format(
                source, source, line
            )
        )
        return
    try:
        doc = _translate_to_c(target, entry["path"])
    except RuntimeError as exc:
        result.PutCString("error: {}\n".format(exc))
        return
    c_file = doc.get("generated") or ""
    if not c_file or not os.path.exists(c_file):
        # compile/run builds use a temp .c that no longer exists; #line still
        # carries the .tuzo name, so a plain source breakpoint is the fallback.
        src = doc.get("source", source)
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
    line_entry = frame.GetLineEntry()
    if line_entry is None or not line_entry.IsValid():
        return None
    spec = line_entry.GetFileSpec()
    if spec is None or not spec.GetFilename():
        return None
    name = spec.GetFilename()
    directory = spec.GetDirectory() or ""
    source_names = {n for entry in _maps() for n in entry["source_names"]}
    if name in source_names or name.endswith((".tuzo", ".htu")):
        # `#line` already attributed this frame to the Tuzo source.
        return "{}:{}".format(
            os.path.join(directory, name) if directory else name, line_entry.GetLine()
        )
    if not _maps():
        return None
    generated = os.path.join(directory, name) if directory else name
    entry = _map_for_generated(generated) or _map_for_generated(name)
    targets = [entry["path"]] if entry is not None else [e["path"] for e in _maps()]
    answers = set()
    for map_path in targets:
        code, out, err = _tuzoc(
            [
                "to-tuzo",
                map_path,
                "{}:{}".format(generated, line_entry.GetLine()),
            ]
        )
        if code == 0 and out.strip():
            answers.add(out.strip())
    return answers.pop() if len(answers) == 1 else None


def _raw_position(frame):
    """`(path, line, c_column)` when LLDB attributes the frame to Tuzo source.

    A debug build's `#line` makes LLDB report the `.tuzo`/`.htu` file and line,
    but the column still counts bytes in the generated C line that produced the
    instruction. `tuzoc map column` turns that physical column into the
    innermost Tuzo expression start. Frames in generated helpers/runtime code
    (no `#line`) return None.
    """
    line_entry = frame.GetLineEntry()
    if line_entry is None or not line_entry.IsValid():
        return None
    spec = line_entry.GetFileSpec()
    if spec is None or not spec.GetFilename():
        return None
    name = spec.GetFilename()
    directory = spec.GetDirectory() or ""
    path = os.path.join(directory, name) if directory else name
    source_names = {n for entry in _maps() for n in entry["source_names"]}
    if not (name in source_names or name.endswith((".tuzo", ".htu"))):
        return None
    return path, line_entry.GetLine(), line_entry.GetColumn()


def _raw_key(raw):
    """Identity of a physical stopped position, stable across path spellings."""
    path, line, column = raw
    return os.path.normcase(os.path.abspath(path)), line, column


def _source_lines(path):
    cache = _state.setdefault("source_lines", {})
    if path not in cache:
        try:
            with open(path, "r", encoding="utf-8", errors="replace") as source:
                cache[path] = source.read().splitlines()
        except OSError:
            cache[path] = None
    return cache[path]


def _translate_column(path, line, c_column):
    """Innermost Tuzo expression at a generated-C column, or None.

    Ambiguity fails closed (the sidecar lookup returns nothing when two
    expressions share the column), so a wrong caret is never shown.
    """
    entry = _map_for_source(path)
    if entry is None or c_column <= 0:
        return None
    code, out, err = _tuzoc(
        ["column", entry["path"], "{}:{}".format(path, line), str(c_column), "--json"]
    )
    if code != 0:
        return None
    import json
    doc = json.loads(out)
    return (
        doc.get("path") or path,
        int(doc.get("line") or line),
        int(doc.get("column") or 0),
    )


def _expr_position(frame):
    """Expression-level Tuzo position for one frame, or None.

    `column` is None when the frame reports a Tuzo line but the physical
    column has no mapped expression start (line-level answer only).
    """
    raw = _raw_position(frame)
    if raw is None:
        return None
    path, line, c_column = raw
    translated = _translate_column(path, line, c_column)
    if translated is None:
        return {"path": path, "line": line, "column": None, "c_column": c_column}
    return {
        "path": translated[0],
        "line": translated[1],
        "column": translated[2],
        "c_column": c_column,
    }


def _format_position(position):
    if position.get("column"):
        return "{}:{}:{}".format(
            position["path"], position["line"], position["column"]
        )
    return "{}:{}".format(position["path"], position["line"])


def _describe_position(position):
    """`path:line:col` plus a source line and caret when the column is known."""
    text = _format_position(position)
    column = position.get("column")
    if not column:
        return text
    lines = _source_lines(position["path"])
    if not lines or position["line"] < 1 or position["line"] > len(lines):
        return text
    raw = lines[position["line"] - 1].encode("utf-8", "replace")
    before = raw[: max(0, column - 1)].replace(b"\t", b"    ")
    return "{}\n    {}\n    {}^".format(
        text,
        raw.replace(b"\t", b"    ").decode("utf-8", "replace"),
        " " * len(before),
    )


def tuzo_where(debugger, command, result, internal_dict):
    """tuzo-where — expression-level Tuzo position of frame #0."""
    if command.strip():
        result.PutCString("usage: tuzo-where\n")
        return
    process = debugger.GetSelectedTarget().GetProcess()
    if process is None or not process.IsValid() or process.GetState() != lldb.eStateStopped:
        result.PutCString("error: no stopped process — run to a breakpoint first\n")
        return
    thread = process.GetSelectedThread()
    if thread is None or not thread.GetNumFrames():
        result.PutCString("error: no frames\n")
        return
    for index in range(thread.GetNumFrames()):
        position = _expr_position(thread.GetFrameAtIndex(index))
        if position is None:
            continue
        if index == 0:
            result.PutCString("{}\n".format(_describe_position(position)))
        else:
            result.PutCString(
                "tuzo: frame #{} at {}\n".format(index, _format_position(position))
            )
        return
    result.PutCString("no frame mapped back to Tuzo source\n")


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


def _is_compiler_temporary(name):
    """Whether a DWARF variable is compiler-generated, not user-written.

    Tuzo reserves the `__tuzo_` prefix for lowering temporaries (ARC sends,
    EH guards, async state), so a user spelling can never collide with it.
    """
    return name.startswith("__tuzo_")


def _value_is_optimized_out(value):
    """Whether DWARF still has the variable but no storage for it.

    LLDB reports this through `GetError()` ("no location, value may have been
    optimized out"); there is no `IsOptimizedOut()` on this Python API. The
    variable remains valid and keeps its type, so checking the value/summary
    alone would print the type name instead of the missing location.
    """
    error = str(value.GetError())
    return "optimized out" in error or "no location" in error


def _value_text(value, depth=0):
    if _value_is_optimized_out(value):
        return "<optimized out>"
    text = value.GetValue()
    if text:
        return text
    summary = value.GetSummary()
    if summary:
        return summary
    if depth < 2 and value.GetNumChildren() > 0:
        fields = [
            "{}={}".format(child.GetName(), _value_text(child, depth + 1))
            for child in value
        ]
        return "{" + ", ".join(fields) + "}"
    return value.GetTypeName() or "<no value>"


def _captured_frame_fields(frame):
    """User fields stored in an async state-machine frame (`__tuzo_f`).

    Captured locals and parameters live in the task frame, not as C locals in
    the state function, so `frame variable` alone omits them. Their field
    names are the source names (lowering reserves `__tuzo_` for its own).
    """
    for value in frame.GetVariables(True, True, False, True):
        if value.GetName() != "__tuzo_f":
            continue
        pointee = value.Dereference()
        if not pointee.IsValid():
            return []
        return [
            child
            for child in pointee
            if child.GetName() and not _is_compiler_temporary(child.GetName())
        ]
    return []


def tuzo_vars(debugger, command, result, internal_dict):
    """tuzo-vars [--all] — user variables in frame #0.

    Naming is preserved in generated C, so `#line` and DWARF already expose the
    user's variables. The only debugger-side work left is hiding lowering
    temporaries: Clang rejects `__attribute__((artificial))` on variables
    (inline functions only), so filtering happens here.
    """
    process = debugger.GetSelectedTarget().GetProcess()
    if process is None or not process.IsValid() or process.GetState() != lldb.eStateStopped:
        result.PutCString("error: no stopped process — run to a breakpoint first\n")
        return
    show_internal = command.strip() == "--all"
    if command.strip() not in ("", "--all"):
        result.PutCString("usage: tuzo-vars [--all]\n")
        return
    thread = process.GetSelectedThread()
    frame = thread.GetFrameAtIndex(0) if thread and thread.GetNumFrames() else None
    if frame is None:
        result.PutCString("error: no frame #0\n")
        return
    location = _frame_location(frame)
    if location:
        result.PutCString("tuzo: {}\n".format(location))
    variables = [
        value
        for value in frame.GetVariables(True, True, False, True)
        if show_internal or not _is_compiler_temporary(value.GetName())
    ]
    names = {value.GetName() for value in variables}
    for field in _captured_frame_fields(frame):
        if field.GetName() not in names:
            variables.append(field)
            names.add(field.GetName())
    if not variables:
        result.PutCString("no user variables in this frame\n")
        return
    rows = [
        (value.GetName(), value.GetTypeName() or "?", _value_text(value))
        for value in variables
    ]
    name_width = max(len(row[0]) for row in rows)
    type_width = max(len(row[1]) for row in rows)
    for name, type_name, text in rows:
        result.PutCString(
            "  {:<{}}  {:<{}}  {}\n".format(
                name, name_width, type_name, type_width, text
            )
        )


def _frame_async_state(frame):
    """`(function, state)` for an async state-machine frame, else None."""
    function = frame.GetFunctionName() or ""
    if not function.startswith("tuzo_async_state_"):
        return None
    for value in frame.GetVariables(True, True, False, True):
        if value.GetName() != "__tuzo_task":
            continue
        pointee = value.Dereference()
        if not pointee.IsValid():
            return None
        for child in pointee:
            if child.GetName() != "state":
                continue
            text = child.GetValue()
            if not text:
                return None
            try:
                return function, int(text, 0)
            except ValueError:
                return None
    return None


def _async_state_position(function, state):
    preferred = _map_for_async(function)
    entries = [preferred] if preferred is not None else _maps()
    last_error = ""
    for entry in entries:
        code, out, err = _tuzoc(
            ["async", entry["path"], function, str(state), "--json"]
        )
        if code == 0:
            import json
            return json.loads(out)
        last_error = err.strip()
    raise RuntimeError(last_error or "tuzoc map async failed")


def tuzo_async(debugger, command, result, internal_dict):
    """tuzo-async — nearest async state and the await line it belongs to."""
    if command.strip():
        result.PutCString("usage: tuzo-async\n")
        return
    if not _require_map(result):
        return
    process = debugger.GetSelectedTarget().GetProcess()
    if process is None or not process.IsValid() or process.GetState() != lldb.eStateStopped:
        result.PutCString("error: no stopped process — run to a breakpoint first\n")
        return
    thread = process.GetSelectedThread()
    if thread is None or not thread.GetNumFrames():
        result.PutCString("error: no frames\n")
        return
    # The nearest state-machine frame may be a caller: stopping inside the
    # awaited method leaves `__tuzo_task` in the outer async frame.
    for index in range(thread.GetNumFrames()):
        state_info = _frame_async_state(thread.GetFrameAtIndex(index))
        if state_info is None:
            continue
        function, state = state_info
        if state == 1:
            result.PutCString(
                "async state 1 (entry, before the first await) in {}\n".format(
                    function
                )
            )
            return
        try:
            location = _async_state_position(function, state)
        except RuntimeError:
            result.PutCString(
                "async state {} in {} (no mapped await position)\n".format(
                    state, function
                )
            )
            return
        result.PutCString(
            "async state {} at {}:{} (frame #{})\n".format(
                state,
                location.get("path", "?"),
                location.get("line", "?"),
                index,
            )
        )
        return
    result.PutCString("no async state-machine frame in this stack\n")


_MAX_SOURCE_STEPS = 200


def _stop_is_step(thread):
    reason = thread.GetStopReason()
    return reason in (
        lldb.eStopReasonNone,
        lldb.eStopReasonTrace,
        lldb.eStopReasonPlanComplete,
    )


def _source_line_is_code(location):
    """False for a blank or comment-only source line.

    Generated C can carry a `#line` for a comment line (the map advances one
    source line per C line). Source-level stepping should not stop there.
    An unreadable file is treated as code so stepping never gets stuck.
    """
    path, sep, line_text = location.rpartition(":")
    if not sep or not line_text.isdigit():
        return True
    line = int(line_text)
    lines = _source_lines(path)
    if lines is None or line < 1 or line > len(lines):
        return True
    text = lines[line - 1].strip()
    return bool(text) and not (
        text.startswith("//")
        or text.startswith("/*")
        or text.startswith("*")
        or text.startswith("*/")
    )


def _step_to_new_source_line(debugger, result, step_in):
    process = debugger.GetSelectedTarget().GetProcess()
    if process is None or not process.IsValid() or process.GetState() != lldb.eStateStopped:
        result.PutCString("error: no stopped process — run to a breakpoint first\n")
        return
    thread = process.GetSelectedThread()
    frame = thread.GetFrameAtIndex(0) if thread and thread.GetNumFrames() else None
    if frame is None:
        result.PutCString("error: no frame #0\n")
        return
    start = _frame_location(frame)
    if start is None:
        result.PutCString("error: frame #0 has no Tuzo source position\n")
        return
    stepping_in = step_in
    for _ in range(_MAX_SOURCE_STEPS):
        debugger.HandleCommand("thread step-in" if stepping_in else "thread step-over")
        if process.GetState() != lldb.eStateStopped:
            result.PutCString("process left the stopped state while stepping\n")
            return
        location = _frame_location(thread.GetFrameAtIndex(0))
        if location is not None and location != start:
            if not _stop_is_step(thread):
                result.PutCString(
                    "stopped for a reason other than stepping: {}\n".format(location)
                )
                return
            if _source_line_is_code(location):
                result.PutCString("tuzo: {}\n".format(location))
                return
            # `#line` can attribute generated C to a comment/blank source line;
            # keep stepping until a real source line is reached.
        # One Tuzo line can compile to several C sites. A breakpoint on the
        # line being stepped from hits the next site as `breakpoint`, not
        # `step`; that is still the same source line, so keep going (and keep
        # the original step-in intent for `tuzo-step`).
        same_line_breakpoint = location == start and thread.GetStopReason() in (
            lldb.eStopReasonBreakpoint,
            lldb.eStopReasonWatchpoint,
        )
        if not _stop_is_step(thread) and not same_line_breakpoint:
            result.PutCString(
                "stopped for a reason other than stepping{}\n".format(
                    ": " + location if location else ""
                )
            )
            return
        if stepping_in and same_line_breakpoint:
            # Another C site of the same Tuzo line stopped us before the call
            # executed (an async await line has several). Keep step-in so the
            # command can still enter the callee instead of skipping it.
            continue
        stepping_in = False
    result.PutCString(
        "error: Tuzo source line did not change after {} steps\n".format(
            _MAX_SOURCE_STEPS
        )
    )


def tuzo_next(debugger, command, result, internal_dict):
    """tuzo-next — step over generated C until the Tuzo source line changes."""
    if command.strip():
        result.PutCString("usage: tuzo-next\n")
        return
    _step_to_new_source_line(debugger, result, step_in=False)


def tuzo_step(debugger, command, result, internal_dict):
    """tuzo-step — step into the next Tuzo source line.

    `#line` and DWARF make LLDB step C statements. Generated helpers (ARC
    dispatch, EH guards, async state) can sit between two Tuzo lines with no
    source position of their own; after the first step-in, this command falls
    back to step-over so it does not walk through lowering internals. A
    same-line breakpoint hit before the call executes keeps step-in, so an
    `await` line can still enter the async method body.
    """
    if command.strip():
        result.PutCString("usage: tuzo-step\n")
        return
    _step_to_new_source_line(debugger, result, step_in=True)


_MAX_EXPR_STEPS = 20000
_EXPR_PROLOGUE_GRACE = 64


def _stop_is_expr_step(thread):
    """A stop produced by stepping one machine instruction."""
    reason = thread.GetStopReason()
    allowed = {
        lldb.eStopReasonNone,
        lldb.eStopReasonTrace,
        lldb.eStopReasonPlanComplete,
    }
    instruction = getattr(lldb, "eStopReasonInstruction", None)
    if instruction is not None:
        allowed.add(instruction)
    return reason in allowed


def _step_expression(debugger, result, step_over_calls):
    """Step one generated-C instruction at a time to the next expression.

    LLDB reports the Tuzo source line plus the physical generated-C column, so
    any change of `(line, column)` is a sub-line step; `tuzoc map column`
    translates it. Generated helpers and runtime routines carry no `#line`,
    so with step-in they are run to completion instead of being walked
    instruction by instruction. Comment/blank source lines are skipped, like
    the line stepper does.
    """
    process = debugger.GetSelectedTarget().GetProcess()
    if process is None or not process.IsValid() or process.GetState() != lldb.eStateStopped:
        result.PutCString("error: no stopped process — run to a breakpoint first\n")
        return
    thread = process.GetSelectedThread()
    frame = thread.GetFrameAtIndex(0) if thread and thread.GetNumFrames() else None
    if frame is None:
        result.PutCString("error: no frame #0\n")
        return
    start = _raw_position(frame)
    if start is None:
        result.PutCString("error: frame #0 has no Tuzo source position\n")
        return
    start_key = _raw_key(start)
    start_source_line = (start_key[0], start[1])
    depth = thread.GetNumFrames()
    # A callee's prologue (stack frame setup, argument spills) sits before its
    # first `#line`, so a mapped user function starts with a few unmapped
    # instructions. Give each entered call this many instructions to reach a
    # source position; runtime/lowering helpers never do and are run to
    # completion instead of being walked instruction by instruction.
    grace = _EXPR_PROLOGUE_GRACE
    for _ in range(_MAX_EXPR_STEPS):
        # SBThread.StepInstruction returns nothing; success is observable as
        # "process is still stopped with a valid frame #0".
        thread.StepInstruction(step_over_calls)
        if process.GetState() != lldb.eStateStopped:
            result.PutCString("process left the stopped state while stepping\n")
            return
        thread = process.GetSelectedThread()
        if thread is None or not thread.GetNumFrames():
            result.PutCString("error: no frames after stepping\n")
            return
        raw = _raw_position(thread.GetFrameAtIndex(0))
        if raw is None:
            # No `#line`: a helper prologue, generated helper, runtime routine,
            # or hand-written C. Do not walk those instruction by instruction.
            if not step_over_calls and thread.GetNumFrames() > depth:
                if grace > 0:
                    grace -= 1
                    continue
                thread.StepOut()
            continue
        grace = _EXPR_PROLOGUE_GRACE
        key = _raw_key(raw)
        if not _stop_is_expr_step(thread):
            reason = thread.GetStopReason()
            same_source_line = (key[0], raw[1]) == start_source_line
            if reason in (
                lldb.eStopReasonBreakpoint,
                lldb.eStopReasonWatchpoint,
            ) and same_source_line:
                # Another generated-C site of the line being stepped from;
                # not expression progress, keep the original step intent.
                continue
            if key == start_key:
                continue
            position = _expr_position(thread.GetFrameAtIndex(0))
            result.PutCString(
                "stopped for a reason other than stepping{}\n".format(
                    ": " + _format_position(position) if position else ""
                )
            )
            return
        if key == start_key:
            continue
        position = _expr_position(thread.GetFrameAtIndex(0))
        if position is None:
            continue
        line_location = "{}:{}".format(position["path"], position["line"])
        if position.get("column") is None and not _source_line_is_code(line_location):
            continue
        result.PutCString("tuzo: {}\n".format(_describe_position(position)))
        return
    result.PutCString(
        "error: no new Tuzo expression position after {} instructions\n".format(
            _MAX_EXPR_STEPS
        )
    )


def tuzo_step_expr(debugger, command, result, internal_dict):
    """tuzo-step-expr [--over] — step to the next expression on the line.

    Without a flag this steps into called Tuzo functions (the first instruction
    after the call has its own mapped position). `--over` keeps execution in
    the current function and stops at the next expression of the same frame.
    """
    flag = command.strip()
    if flag not in ("", "--over"):
        result.PutCString("usage: tuzo-step-expr [--over]\n")
        return
    _step_expression(debugger, result, flag == "--over")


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
        ("tuzo-vars", tuzo_vars),
        ("tuzo-next", tuzo_next),
        ("tuzo-step", tuzo_step),
        ("tuzo-step-expr", tuzo_step_expr),
        ("tuzo-where", tuzo_where),
        ("tuzo-async", tuzo_async),
        ("tuzo-hook", tuzo_hook),
    ]
    for name, func in commands:
        debugger.HandleCommand(
            "command script add -f tuzo_lldb.{func} {name}".format(
                func=func.__name__, name=name
            )
        )
    print("tuzoc source-map adapter loaded: tuzo-load / tuzo-breakpoint / tuzo-frames / tuzo-vars / tuzo-next / tuzo-step / tuzo-step-expr / tuzo-where / tuzo-async")
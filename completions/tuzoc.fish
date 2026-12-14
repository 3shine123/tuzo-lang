# Print an optspec for argparse to handle cmd's options that are independent of any subcommand.
function __fish_tuzoc_global_optspecs
    string join \n target= eh= std= trace-max-iters= backend= o= I= L= asm= arch= gen-completions= rewrite-tuzo emit-tuir header-report emit-c emit-llvm c S v/verbose version ftuzo-arc fno-tuzo-arc fno-checker ffreestanding nostdinc no-comments trace-refcount trace-no-color pipeline= tuir-backend= x=
end

function __fish_tuzoc_needs_command
    # Figure out if the current invocation already has a command.
    set -l cmd (commandline -opc)
    set -e cmd[1]
    argparse -s (__fish_tuzoc_global_optspecs) -- $cmd 2>/dev/null
    or return
    if set -q argv[1]
        # Also print the command, so this can be used to figure out what it is.
        echo $argv[1]
        return 1
    end
    return 0
end

function __fish_tuzoc_using_subcommand
    set -l cmd (__fish_tuzoc_needs_command)
    test -z "$cmd"
    and return 1
    contains -- $cmd[1] $argv
end

complete -c tuzoc -n "__fish_tuzoc_needs_command" -l target -r
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l eh -d 'exception backend: checked (Swift-scheme, no cross-frame leak) or sjlj (setjmp/longjmp, default; \'legacy\' is an alias)' -r
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l std -d 'source dialect (`-std=<dialect>`, clang-style joined value): default c23 (C23-only syntax such as _BitInt and attributes); c17 opts back into the C17-compatible front end' -r
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l trace-max-iters -d 'loop iterations simulated in the refcount trace (default 2)' -r
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l backend -d 'C compiler backend (clang is the default)' -r
complete -c tuzoc -n "__fish_tuzoc_needs_command" -s o -d 'output path (binary or .c)' -r
complete -c tuzoc -n "__fish_tuzoc_needs_command" -s I -d 'add include dir' -r
complete -c tuzoc -n "__fish_tuzoc_needs_command" -s L -d 'add lib dir' -r
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l asm -d 'link a real assembly file (repeatable)' -r
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l arch -d 'target arch (e.g. -arch x86_64)' -r
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l gen-completions -d 'generate shell completion script (bash|zsh|fish|powershell|elvish)' -r
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l pipeline -r -f -a legacy
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l tuir-backend -r -f -a "c\t''
llvm\t''"
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l rewrite-tuzo -d 'transpile to C only (no link)'
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l emit-tuir -d 'emit typed TUIR text (.tuir; requires -S)'
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l header-report -d 'report parsed C header declaration coverage as JSON'
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l emit-c
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l emit-llvm
complete -c tuzoc -n "__fish_tuzoc_needs_command" -s c
complete -c tuzoc -n "__fish_tuzoc_needs_command" -s S -d 'Emit assembly and stop'
complete -c tuzoc -n "__fish_tuzoc_needs_command" -s v -l verbose -d 'show verbose transpilation info'
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l version -d 'print version and exit'
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l ftuzo-arc -d 'enable ARC (default)'
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l fno-tuzo-arc -d 'disable ARC (MRC)'
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l fno-checker -d 'skip type checking'
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l ffreestanding -d 'bare-metal/freestanding output'
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l nostdinc -d 'pass -nostdinc to the C compiler (orthogonal; -ffreestanding does NOT imply it)'
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l no-comments -d 'omit readability comments in generated C (default: on)'
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l trace-refcount -d 'print a static reference-count trace (no codegen)'
complete -c tuzoc -n "__fish_tuzoc_needs_command" -l trace-no-color -d 'disable colors in the refcount trace'
complete -c tuzoc -n "__fish_tuzoc_needs_command" -a "run" -d 'compile + run, then delete binary'
complete -c tuzoc -n "__fish_tuzoc_needs_command" -a "map" -d 'translate between generated C and .tuzo positions (debugger adapter)'
complete -c tuzoc -n "__fish_tuzoc_using_subcommand map" -l generated -d 'generated C to verify against (default: the map\'s own path)' -r
complete -c tuzoc -n "__fish_tuzoc_using_subcommand map" -l json -d 'machine-readable output'
complete -c tuzoc -n "__fish_tuzoc_using_subcommand map" -l ignore-stale -d 'use the map even when it does not match the generated C'

complete -c tuzoc -n "__fish_tuzoc_needs_command" -s x -r -f -a "c tuzo tuir llvm-ir"

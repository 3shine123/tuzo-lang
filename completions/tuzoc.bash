_tuzoc() {
    local i cur prev opts cmd
    COMPREPLY=()
    if [[ "${BASH_VERSINFO[0]}" -ge 4 ]]; then
        cur="$2"
    else
        cur="${COMP_WORDS[COMP_CWORD]}"
    fi
    prev="$3"
    cmd=""
    opts=""

    for i in "${COMP_WORDS[@]:0:COMP_CWORD}"
    do
        case "${cmd},${i}" in
            ",$1")
                cmd="tuzoc"
                ;;
            tuzoc,map)
                cmd="tuzoc__subcmd__map"
                ;;
            tuzoc,run)
                cmd="tuzoc__subcmd__run"
                ;;
            *)
                ;;
        esac
    done

    case "${cmd}" in
        tuzoc)
            opts="-o -I -L -c -S -v -target -eh -std -trace-max-iters -backend -asm -arch --gen-completions -rewrite-tuzo -emit-tuir -header-report -emit-c -emit-llvm --verbose --version -ftuzo-arc -fno-tuzo-arc -fno-checker -ffreestanding -nostdinc -no-comments -trace-refcount -trace-no-color -x -pipeline -tuir-backend run map"
            if [[ ${cur} == -* || ${COMP_CWORD} -eq 1 ]] ; then
                COMPREPLY=( $(compgen -W "${opts}" -- "${cur}") )
                return 0
            fi
            case "${prev}" in
                -target)
                    COMPREPLY=($(compgen -f "${cur}"))
                    return 0
                    ;;
                -eh)
                    COMPREPLY=($(compgen -f "${cur}"))
                    return 0
                    ;;
                -std)
                    COMPREPLY=($(compgen -f "${cur}"))
                    return 0
                    ;;
                -trace-max-iters)
                    COMPREPLY=($(compgen -f "${cur}"))
                    return 0
                    ;;
                -backend)
                    COMPREPLY=($(compgen -f "${cur}"))
                    return 0
                    ;;
                -o)
                    COMPREPLY=($(compgen -f "${cur}"))
                    return 0
                    ;;
                -I)
                    COMPREPLY=($(compgen -f "${cur}"))
                    return 0
                    ;;
                -L)
                    COMPREPLY=($(compgen -f "${cur}"))
                    return 0
                    ;;
                -asm)
                    COMPREPLY=($(compgen -f "${cur}"))
                    return 0
                    ;;
                -arch)
                    COMPREPLY=($(compgen -f "${cur}"))
                    return 0
                    ;;
                --gen-completions)
                    COMPREPLY=($(compgen -f "${cur}"))
                    return 0
                    ;;
                -x)
                    COMPREPLY=($(compgen -W "c tuzo tuir llvm-ir" -- "${cur}"))
                    return ;;
                -pipeline)
                    COMPREPLY=($(compgen -W "legacy" -- "${cur}"))
                    return 0
                    ;;
                -tuir-backend)
                    COMPREPLY=($(compgen -W "c llvm" -- "${cur}"))
                    return 0
                    ;;
                *)
                    COMPREPLY=()
                    ;;
            esac
            COMPREPLY=( $(compgen -W "${opts}" -- "${cur}") )
            return 0
            ;;
        tuzoc__subcmd__map)
            opts="--generated --json --ignore-stale"
            if [[ ${cur} == -* || ${COMP_CWORD} -eq 2 ]] ; then
                COMPREPLY=( $(compgen -W "${opts}" -- "${cur}") )
                return 0
            fi
            case "${prev}" in
                --generated)
                    COMPREPLY=($(compgen -f "${cur}"))
                    return 0
                    ;;
                *)
                    COMPREPLY=()
                    ;;
            esac
            COMPREPLY=( $(compgen -W "${opts}" -- "${cur}") )
            return 0
            ;;
        tuzoc__subcmd__run)
            opts=""
            if [[ ${cur} == -* || ${COMP_CWORD} -eq 2 ]] ; then
                COMPREPLY=( $(compgen -W "${opts}" -- "${cur}") )
                return 0
            fi
            case "${prev}" in
                *)
                    COMPREPLY=()
                    ;;
            esac
            COMPREPLY=( $(compgen -W "${opts}" -- "${cur}") )
            return 0
            ;;
    esac
}

if [[ "${BASH_VERSINFO[0]}" -eq 4 && "${BASH_VERSINFO[1]}" -ge 4 || "${BASH_VERSINFO[0]}" -gt 4 ]]; then
    complete -F _tuzoc -o nosort -o bashdefault -o default tuzoc
else
    complete -F _tuzoc -o bashdefault -o default tuzoc
fi

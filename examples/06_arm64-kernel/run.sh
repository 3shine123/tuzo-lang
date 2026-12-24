#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

check=false
case ${1:-} in
    '') ;;
    --check) check=true ;;
    *) printf 'Usage: %s [--check]\n' "$0" >&2; exit 2 ;;
esac

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
tuzoc=${TUZOC:-$root/target/debug/tuzoc}
cc=${ARM64_CC:-clang}
ld=${ARM64_LD:-aarch64-elf-ld}
qemu=${QEMU:-qemu-system-aarch64}
if [[ $ld == aarch64-elf-ld ]] && ! command -v "$ld" >/dev/null 2>&1; then
    if [[ -x /opt/homebrew/opt/aarch64-elf-binutils/bin/aarch64-elf-ld ]]; then
        ld=/opt/homebrew/opt/aarch64-elf-binutils/bin/aarch64-elf-ld
    elif command -v ld.lld >/dev/null 2>&1; then
        ld=ld.lld
    fi
fi
for tool in "$cc" "$ld" "$qemu"; do
    command -v "$tool" >/dev/null 2>&1 || { printf 'Missing tool: %s\n' "$tool" >&2; exit 1; }
done
if [[ ! -x $tuzoc ]]; then
    if [[ -n ${TUZOC:-} ]]; then
        printf 'TUZOC is not executable: %s\n' "$tuzoc" >&2
        exit 1
    fi
    (cd "$root" && cargo build -p tuzoc)
fi
build=$(mktemp -d "${TMPDIR:-/tmp}/tuzo-kernel-guess.XXXXXX")
trap 'rm -rf -- "$build"' EXIT

cat > "$build/boot.S" <<'ASM'
.section .text.boot,"ax"
.global _start
_start:
    ldr x0, =stack_top
    mov sp, x0
    ldr x0, =bss_start
    ldr x1, =bss_end
1:
    cmp x0, x1
    b.hs 2f
    strb wzr, [x0], #1
    b 1b
2:
    ldr x19, =init_start
    ldr x20, =init_end
3:
    cmp x19, x20
    b.hs 4f
    ldr x0, [x19], #8
    blr x0
    b 3b
4:
    bl main
    uxtw x2, w0
    mov x3, #0x26
    movk x3, #2, lsl #16
    stp x3, x2, [sp, #-16]!
    mov x1, sp
    mov x0, #0x20
    hlt #0xf000
5:
    wfe
    b 5b

.global kernel_ticks
kernel_ticks:
    mrs x0, cntvct_el0
    ret
ASM

cat > "$build/kernel.ld" <<'LD'
ENTRY(_start)
PHDRS {
    code PT_LOAD FLAGS(5);
    data PT_LOAD FLAGS(6);
}
SECTIONS {
    . = 0x40080000;
    .text : { *(.text.boot) *(.text .text.*) } :code
    .rodata : { *(.rodata .rodata.*) } :code
    . = ALIGN(4096);
    .data : { *(.data .data.*) *(.got .got.*) } :data
    .init_array : ALIGN(8) {
        init_start = .;
        KEEP(*(.init_array .init_array.*))
        init_end = .;
    } :data
    .bss (NOLOAD) : ALIGN(16) {
        bss_start = .;
        *(.bss .bss.*) *(COMMON)
        bss_end = .;
        . = ALIGN(16);
        . += 16K;
        stack_top = .;
    } :data
}
LD

flags=(--target=aarch64-none-elf -D__TUZO_FREESTANDING -ffreestanding -mstrict-align -mgeneral-regs-only -std=c23 -O2 -I "$root/include")
if [[ $check == true ]]; then
    llvm_error="$build/llvm.err"
    # Isolate target validation from the interactive fixture's legacy features.
    printf 'int main(void) { return 0; }\n' > "$build/target_probe.tuzo"
    if "$tuzoc" -tuir-backend llvm -target aarch64-none-elf -ffreestanding -c \
        "$build/target_probe.tuzo" -o "$build/target_probe.o" 2>"$llvm_error"; then
        printf 'Expected native LLVM to reject cross-target aarch64-none-elf, but it succeeded.\n' >&2
        exit 1
    fi
    if [[ -e $build/target_probe.o ]] ||
        ! grep -Fxq \
            -e 'error: unsupported TUIR scalar target aarch64-none-elf' \
            -e 'error: TUIR scalar CLI currently requires toolchain target aarch64-unknown-linux-gnu; requested aarch64-none-elf' \
            "$llvm_error"; then
        cat "$llvm_error" >&2
        exit 1
    fi
    printf 'PASS LLVM cross-target boundary: aarch64-none-elf is rejected by the native LLVM backend.\n'
fi

"$tuzoc" -rewrite-tuzo -ffreestanding "$here/kernel_guess.tuzo" -o "$build/guess.c"
"$cc" --target=aarch64-none-elf -c "$build/boot.S" -o "$build/boot.o"
"$cc" "${flags[@]}" -include tuzo/runtime.h -c "$build/guess.c" -o "$build/guess.o"
"$cc" "${flags[@]}" -c "$root/include/tuzo/runtime_freestanding.c" -o "$build/runtime.o"
"$ld" -T "$build/kernel.ld" "$build/boot.o" "$build/guess.o" "$build/runtime.o" -o "$build/kernel.elf"
qemu_args=(-M virt -cpu cortex-a57 -display none -monitor none -serial stdio -nic none
    -semihosting-config enable=on,target=native -kernel "$build/kernel.elf")
if [[ $check == false ]]; then
    "$qemu" "${qemu_args[@]}"
else
    printf 'x\nq\n' > "$build/input"
    # Bound the check even if a broken kernel stops consuming UART input.
    perl -e 'alarm 30; exec @ARGV or die $!' "$qemu" "${qemu_args[@]}" < "$build/input" > "$build/output"
    tr -d '\r' < "$build/output" | tee "$build/transcript"
    grep -Fxq 'Tuzo ARM64 kernel: boot OK' "$build/transcript"
    grep -Fxq 'Value and reference queue self-tests passed.' "$build/transcript"
    grep -Fxq 'Enter a number from 1 to 100, or q.' "$build/transcript"
    grep -Fxq 'Bye!' "$build/transcript"
    printf 'PASS legacy AArch64 ELF kernel under QEMU\n'
fi

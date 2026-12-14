#!/usr/bin/env bash
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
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
trap 'rm -f -- "$build/boot.S" "$build/kernel.ld" "$build/guess.c" "$build/boot.o" "$build/guess.o" "$build/runtime.o" "$build/kernel.elf"; rmdir -- "$build"' EXIT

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

"$tuzoc" -rewrite-tuzo -ffreestanding "$here/kernel_guess.tuzo" -o "$build/guess.c"
flags=(--target=aarch64-none-elf -D__TUZO_FREESTANDING -ffreestanding -mstrict-align -mgeneral-regs-only -std=c23 -O2 -I "$root/include")
"$cc" --target=aarch64-none-elf -c "$build/boot.S" -o "$build/boot.o"
"$cc" "${flags[@]}" -include tuzo/runtime.h -c "$build/guess.c" -o "$build/guess.o"
"$cc" "${flags[@]}" -c "$root/include/tuzo/runtime_freestanding.c" -o "$build/runtime.o"
"$ld" -T "$build/kernel.ld" "$build/boot.o" "$build/guess.o" "$build/runtime.o" -o "$build/kernel.elf"
"$qemu" -M virt -cpu cortex-a57 -display none -monitor none -serial stdio \
    -semihosting-config enable=on,target=native -kernel "$build/kernel.elf"

	.build_version macos, 27, 2
	.section	__TEXT,__text,regular,pure_instructions
	.globl	_main                           ; -- Begin function main
	.p2align	2
_main:                                  ; @main
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #64
	stp	x29, x30, [sp, #48]             ; 16-byte Folded Spill
	.cfi_def_cfa_offset 64
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	mov	w8, #65                         ; =0x41
	strb	w8, [sp, #42]
	mov	w8, #66                         ; =0x42
	strb	w8, [sp, #43]
	mov	w8, #67                         ; =0x43
	strb	w8, [sp, #44]
	mov	w8, #68                         ; =0x44
	strb	w8, [sp, #45]
	mov	w8, #69                         ; =0x45
	strb	w8, [sp, #46]
	mov	w8, #70                         ; =0x46
	strb	w8, [sp, #47]
	str	wzr, [sp, #28]
	mov	w8, #6                          ; =0x6
	str	w8, [sp, #24]
	b	LBB0_1
LBB0_1:                                 ; %bb1
                                        ; =>This Loop Header: Depth=1
                                        ;     Child Loop BB0_5 Depth 2
	ldr	w8, [sp, #28]
	ldr	w9, [sp, #24]
	subs	w8, w8, w9
	b.lt	LBB0_2
	b	LBB0_4
LBB0_2:                                 ; %bb2
                                        ;   in Loop: Header=BB0_1 Depth=1
	ldr	w8, [sp, #28]
	str	w8, [sp, #36]
	str	wzr, [sp, #20]
	ldr	w8, [sp, #36]
	str	w8, [sp, #16]
	str	wzr, [sp, #12]
	b	LBB0_5
LBB0_3:                                 ; %bb3
                                        ;   in Loop: Header=BB0_1 Depth=1
	ldr	w8, [sp, #28]
	add	w8, w8, #1
	str	w8, [sp, #28]
	b	LBB0_1
LBB0_4:                                 ; %bb4
	mov	w0, #0                          ; =0x0
	ldp	x29, x30, [sp, #48]             ; 16-byte Folded Reload
	add	sp, sp, #64
	ret
LBB0_5:                                 ; %bb5
                                        ;   Parent Loop BB0_1 Depth=1
                                        ; =>  This Inner Loop Header: Depth=2
	ldr	w8, [sp, #12]
	subs	w9, w8, #0
	cset	w9, eq
	and	w9, w9, #0x1
	strb	w9, [sp, #11]
	cbz	w8, LBB0_9
	b	LBB0_10
LBB0_6:                                 ; %bb6
                                        ;   in Loop: Header=BB0_5 Depth=2
	ldr	w8, [sp, #20]
	str	w8, [sp, #32]
	ldrsw	x9, [sp, #36]
	add	x8, sp, #42
	ldrsb	w10, [x8, x9]
	mov	x9, sp
                                        ; implicit-def: $x8
	mov	x8, x10
	str	x8, [x9]
	adrp	x0, l_.g0@PAGE
	add	x0, x0, l_.g0@PAGEOFF
	bl	___tuzo_NPPrintfBytes
	b	LBB0_7
LBB0_7:                                 ; %bb7
                                        ;   in Loop: Header=BB0_5 Depth=2
	ldr	w8, [sp, #20]
	ldr	w9, [sp, #16]
	subs	w8, w8, w9
	cset	w8, eq
	str	w8, [sp, #12]
	ldr	w8, [sp, #20]
	ldr	w9, [sp, #12]
	subs	w9, w9, #0
	cinc	w8, w8, eq
	str	w8, [sp, #20]
	b	LBB0_5
LBB0_8:                                 ; %bb8
                                        ;   in Loop: Header=BB0_1 Depth=1
	adrp	x0, l_.g1@PAGE
	add	x0, x0, l_.g1@PAGEOFF
	bl	_tuzo_stringFromCstr
	bl	_NPPrintf
	b	LBB0_3
LBB0_9:                                 ; %bb9
                                        ;   in Loop: Header=BB0_5 Depth=2
	ldr	w9, [sp, #20]
	ldr	w8, [sp, #16]
	subs	w8, w8, w9
	cset	w8, lt
	mov	w10, #0                         ; =0x0
	mov	w9, #1                          ; =0x1
	and	w10, w10, #0x1
	subs	w8, w8, w10
	cset	w8, eq
	and	w8, w8, w9
	strb	w8, [sp, #11]
	b	LBB0_10
LBB0_10:                                ; %bb10
                                        ;   in Loop: Header=BB0_5 Depth=2
	ldrb	w8, [sp, #11]
	tbnz	w8, #0, LBB0_6
	b	LBB0_8
	.cfi_endproc
                                        ; -- End function
	.section	__TEXT,__cstring,cstring_literals
l_.g0:                                  ; @.g0
	.asciz	"%3c"

l_.g1:                                  ; @.g1
	.asciz	"\n"

.subsections_via_symbols

	.build_version macos, 27, 2
	.section	__TEXT,__text,regular,pure_instructions
	.globl	_CL_Bird$IM_init$A_0             ; -- Begin function CL_Bird$IM_init$A_0
	.weak_definition	_CL_Bird$IM_init$A_0
	.p2align	2
_CL_Bird$IM_init$A_0:                    ; @"CL_Bird$IM_init$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #64
	stp	x29, x30, [sp, #48]             ; 16-byte Folded Spill
	.cfi_def_cfa_offset 64
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	str	x1, [sp, #24]
	str	x2, [sp, #32]
	str	x0, [sp, #40]
	ldr	x0, [sp, #40]
	adrp	x9, ___tuzo_sel_init.7@PAGE
	adrp	x8, ___tuzo_sel_init.7@PAGE
	add	x8, x8, ___tuzo_sel_init.7@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_init.7@PAGEOFF]
	ldr	w8, [x8, #8]
	str	xzr, [sp, #8]
	str	xzr, [sp, #16]
	str	x9, [sp, #8]
	str	w8, [sp, #16]
	ldr	x1, [sp, #8]
	ldr	x2, [sp, #16]
	bl	_CL_NPObject$IM_init$A_0
	str	x0, [sp, #40]
	ldr	x8, [sp, #40]
	subs	x8, x8, #0
	cset	w8, eq
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB0_1
	b	LBB0_2
LBB0_1:                                 ; %bb1
	ldr	x9, [sp, #40]
	mov	w8, #6                          ; =0x6
	str	w8, [x9, #12]
	b	LBB0_3
LBB0_2:                                 ; %bb2
	b	LBB0_3
LBB0_3:                                 ; %bb3
	ldr	x0, [sp, #40]
	ldp	x29, x30, [sp, #48]             ; 16-byte Folded Reload
	add	sp, sp, #64
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_Bird$IM_y$A_0                ; -- Begin function CL_Bird$IM_y$A_0
	.weak_definition	_CL_Bird$IM_y$A_0
	.p2align	2
_CL_Bird$IM_y$A_0:                       ; @"CL_Bird$IM_y$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x8, [sp, #24]
	ldr	w0, [x8, #12]
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_Bird$IM_flap$A_0             ; -- Begin function CL_Bird$IM_flap$A_0
	.weak_definition	_CL_Bird$IM_flap$A_0
	.p2align	2
_CL_Bird$IM_flap$A_0:                    ; @"CL_Bird$IM_flap$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x9, [sp, #24]
	ldr	w8, [x9, #12]
	subs	w8, w8, #2
	str	w8, [x9, #12]
	ldr	x8, [sp, #24]
	ldr	w8, [x8, #12]
	subs	w8, w8, #1
	b.lt	LBB2_1
	b	LBB2_2
LBB2_1:                                 ; %bb1
	ldr	x9, [sp, #24]
	mov	w8, #1                          ; =0x1
	str	w8, [x9, #12]
	b	LBB2_3
LBB2_2:                                 ; %bb2
	b	LBB2_3
LBB2_3:                                 ; %bb3
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_Bird$IM_fall$A_0             ; -- Begin function CL_Bird$IM_fall$A_0
	.weak_definition	_CL_Bird$IM_fall$A_0
	.p2align	2
_CL_Bird$IM_fall$A_0:                    ; @"CL_Bird$IM_fall$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x9, [sp, #24]
	ldr	w8, [x9, #12]
	add	w8, w8, #1
	str	w8, [x9, #12]
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_Pipe$IM_init$A_0             ; -- Begin function CL_Pipe$IM_init$A_0
	.weak_definition	_CL_Pipe$IM_init$A_0
	.p2align	2
_CL_Pipe$IM_init$A_0:                    ; @"CL_Pipe$IM_init$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #64
	stp	x29, x30, [sp, #48]             ; 16-byte Folded Spill
	.cfi_def_cfa_offset 64
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	str	x1, [sp, #24]
	str	x2, [sp, #32]
	str	x0, [sp, #40]
	ldr	x0, [sp, #40]
	adrp	x9, ___tuzo_sel_init.7@PAGE
	adrp	x8, ___tuzo_sel_init.7@PAGE
	add	x8, x8, ___tuzo_sel_init.7@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_init.7@PAGEOFF]
	ldr	w8, [x8, #8]
	str	xzr, [sp, #8]
	str	xzr, [sp, #16]
	str	x9, [sp, #8]
	str	w8, [sp, #16]
	ldr	x1, [sp, #8]
	ldr	x2, [sp, #16]
	bl	_CL_NPObject$IM_init$A_0
	str	x0, [sp, #40]
	ldr	x8, [sp, #40]
	subs	x8, x8, #0
	cset	w8, eq
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB4_1
	b	LBB4_2
LBB4_1:                                 ; %bb1
	ldr	x8, [sp, #40]
	str	wzr, [x8, #12]
	ldr	x9, [sp, #40]
	mov	w8, #4                          ; =0x4
	str	w8, [x9, #16]
	ldr	x9, [sp, #40]
	str	w8, [x9, #20]
	b	LBB4_3
LBB4_2:                                 ; %bb2
	b	LBB4_3
LBB4_3:                                 ; %bb3
	ldr	x0, [sp, #40]
	ldp	x29, x30, [sp, #48]             ; 16-byte Folded Reload
	add	sp, sp, #64
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_Pipe$IM_x$A_0                ; -- Begin function CL_Pipe$IM_x$A_0
	.weak_definition	_CL_Pipe$IM_x$A_0
	.p2align	2
_CL_Pipe$IM_x$A_0:                       ; @"CL_Pipe$IM_x$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x8, [sp, #24]
	ldr	w0, [x8, #12]
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_Pipe$IM_gapY$A_0             ; -- Begin function CL_Pipe$IM_gapY$A_0
	.weak_definition	_CL_Pipe$IM_gapY$A_0
	.p2align	2
_CL_Pipe$IM_gapY$A_0:                    ; @"CL_Pipe$IM_gapY$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x8, [sp, #24]
	ldr	w0, [x8, #16]
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_Pipe$IM_gapHeight$A_0        ; -- Begin function CL_Pipe$IM_gapHeight$A_0
	.weak_definition	_CL_Pipe$IM_gapHeight$A_0
	.p2align	2
_CL_Pipe$IM_gapHeight$A_0:               ; @"CL_Pipe$IM_gapHeight$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x8, [sp, #24]
	ldr	w0, [x8, #20]
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_Pipe$IM_moveLeft$A_0         ; -- Begin function CL_Pipe$IM_moveLeft$A_0
	.weak_definition	_CL_Pipe$IM_moveLeft$A_0
	.p2align	2
_CL_Pipe$IM_moveLeft$A_0:                ; @"CL_Pipe$IM_moveLeft$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x9, [sp, #24]
	ldr	w8, [x9, #12]
	subs	w8, w8, #1
	str	w8, [x9, #12]
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_Pipe$IM_resetWithWidth$A_2$A_height ; -- Begin function CL_Pipe$IM_resetWithWidth$A_2$A_height
	.weak_definition	_CL_Pipe$IM_resetWithWidth$A_2$A_height
	.p2align	2
_CL_Pipe$IM_resetWithWidth$A_2$A_height: ; @"CL_Pipe$IM_resetWithWidth$A_2$A_height"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #64
	stp	x29, x30, [sp, #48]             ; 16-byte Folded Spill
	.cfi_def_cfa_offset 64
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	str	w4, [sp, #12]                   ; 4-byte Spill
	str	x1, [sp, #24]
	str	x2, [sp, #32]
	str	x0, [sp, #40]
	ldr	x9, [sp, #40]
	subs	w8, w3, #2
	str	w8, [x9, #12]
	ldr	x8, [sp, #40]
	str	x8, [sp, #16]                   ; 8-byte Spill
	bl	_rand
	ldr	w4, [sp, #12]                   ; 4-byte Reload
	ldr	x9, [sp, #16]                   ; 8-byte Reload
	ldr	x8, [sp, #40]
	ldr	w8, [x8, #20]
	subs	w8, w4, w8
	subs	w10, w8, #3
	sdiv	w8, w0, w10
	mul	w8, w8, w10
	subs	w8, w0, w8
	add	w8, w8, #2
	str	w8, [x9, #16]
	ldp	x29, x30, [sp, #48]             ; 16-byte Folded Reload
	add	sp, sp, #64
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_FlappyEngine$IM_initWithWidth$A_2$A_height ; -- Begin function CL_FlappyEngine$IM_initWithWidth$A_2$A_height
	.weak_definition	_CL_FlappyEngine$IM_initWithWidth$A_2$A_height
	.p2align	2
_CL_FlappyEngine$IM_initWithWidth$A_2$A_height: ; @"CL_FlappyEngine$IM_initWithWidth$A_2$A_height"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #240
	stp	x29, x30, [sp, #224]            ; 16-byte Folded Spill
	.cfi_def_cfa_offset 240
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	str	w3, [sp, #80]                   ; 4-byte Spill
	str	w4, [sp, #84]                   ; 4-byte Spill
	str	x1, [sp, #184]
	str	x2, [sp, #192]
	str	x0, [sp, #216]
	ldr	x0, [sp, #216]
	adrp	x9, ___tuzo_sel_init.7@PAGE
	adrp	x8, ___tuzo_sel_init.7@PAGE
	add	x8, x8, ___tuzo_sel_init.7@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_init.7@PAGEOFF]
	ldr	w8, [x8, #8]
	str	xzr, [sp, #168]
	str	xzr, [sp, #176]
	str	x9, [sp, #168]
	str	w8, [sp, #176]
	ldr	x1, [sp, #168]
	ldr	x2, [sp, #176]
	bl	_CL_NPObject$IM_init$A_0
	str	x0, [sp, #216]
	ldr	x8, [sp, #216]
	subs	x8, x8, #0
	cset	w8, eq
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB10_1
	b	LBB10_2
LBB10_1:                                ; %bb1
	ldr	w8, [sp, #84]                   ; 4-byte Reload
	ldr	w9, [sp, #80]                   ; 4-byte Reload
	ldr	x10, [sp, #216]
	str	w9, [x10, #12]
	ldr	x9, [sp, #216]
	str	w8, [x9, #16]
	ldr	x9, [sp, #216]
	mov	w8, #0                          ; =0x0
	str	wzr, [x9, #20]
	ldr	x9, [sp, #216]
	subs	w8, w8, #0
	cset	w8, ne
	and	w8, w8, #0x1
	strb	w8, [x9, #24]
	ldr	x8, [sp, #216]
	str	x8, [sp, #48]                   ; 8-byte Spill
	adrp	x9, ___tuzo_sel_alloc.0@PAGE
	adrp	x8, ___tuzo_sel_alloc.0@PAGE
	add	x8, x8, ___tuzo_sel_alloc.0@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_alloc.0@PAGEOFF]
	ldr	w8, [x8, #8]
	mov	x10, #0                         ; =0x0
	str	x10, [sp, #56]                  ; 8-byte Spill
	str	xzr, [sp, #152]
	str	xzr, [sp, #160]
	str	x9, [sp, #152]
	str	w8, [sp, #160]
	ldr	x1, [sp, #152]
	ldr	x2, [sp, #160]
	adrp	x0, _TUZO_CLASS_$_Bird@PAGE
	add	x0, x0, _TUZO_CLASS_$_Bird@PAGEOFF
	bl	_CL_NPObject$CM_alloc$A_0
	ldr	x1, [sp, #56]                   ; 8-byte Reload
	str	x0, [sp, #64]                   ; 8-byte Spill
	str	x1, [sp, #72]                   ; 8-byte Spill
	cbz	x0, LBB10_4
	b	LBB10_3
LBB10_2:                                ; %bb2
	b	LBB10_12
LBB10_3:                                ; %bb3
	ldr	x0, [sp, #64]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_init.7@PAGE
	adrp	x8, ___tuzo_sel_init.7@PAGE
	add	x8, x8, ___tuzo_sel_init.7@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_init.7@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #1000]
	str	xzr, [sp, #136]
	str	xzr, [sp, #144]
	str	x10, [sp, #136]
	str	w9, [sp, #144]
	ldr	x1, [sp, #136]
	ldr	x2, [sp, #144]
	blr	x8
	str	x0, [sp, #208]
	b	LBB10_5
LBB10_4:                                ; %bb4
	ldr	x8, [sp, #72]                   ; 8-byte Reload
	str	xzr, [sp, #208]
	b	LBB10_5
LBB10_5:                                ; %bb5
	ldr	x9, [sp, #48]                   ; 8-byte Reload
	ldr	x8, [sp, #208]
	ldr	x0, [x9, #32]
	str	x8, [x9, #32]
	bl	_tuzo_release
	ldr	x8, [sp, #216]
	str	x8, [sp, #16]                   ; 8-byte Spill
	adrp	x9, ___tuzo_sel_alloc.0@PAGE
	adrp	x8, ___tuzo_sel_alloc.0@PAGE
	add	x8, x8, ___tuzo_sel_alloc.0@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_alloc.0@PAGEOFF]
	ldr	w8, [x8, #8]
	mov	x10, #0                         ; =0x0
	str	x10, [sp, #24]                  ; 8-byte Spill
	str	xzr, [sp, #120]
	str	xzr, [sp, #128]
	str	x9, [sp, #120]
	str	w8, [sp, #128]
	ldr	x1, [sp, #120]
	ldr	x2, [sp, #128]
	adrp	x0, _TUZO_CLASS_$_Pipe@PAGE
	add	x0, x0, _TUZO_CLASS_$_Pipe@PAGEOFF
	bl	_CL_NPObject$CM_alloc$A_0
	ldr	x1, [sp, #24]                   ; 8-byte Reload
	str	x0, [sp, #32]                   ; 8-byte Spill
	str	x1, [sp, #40]                   ; 8-byte Spill
	cbz	x0, LBB10_7
	b	LBB10_6
LBB10_6:                                ; %bb6
	ldr	x0, [sp, #32]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_init.7@PAGE
	adrp	x8, ___tuzo_sel_init.7@PAGE
	add	x8, x8, ___tuzo_sel_init.7@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_init.7@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #1000]
	str	xzr, [sp, #104]
	str	xzr, [sp, #112]
	str	x10, [sp, #104]
	str	w9, [sp, #112]
	ldr	x1, [sp, #104]
	ldr	x2, [sp, #112]
	blr	x8
	str	x0, [sp, #200]
	b	LBB10_8
LBB10_7:                                ; %bb7
	ldr	x8, [sp, #40]                   ; 8-byte Reload
	str	xzr, [sp, #200]
	b	LBB10_8
LBB10_8:                                ; %bb8
	ldr	x9, [sp, #16]                   ; 8-byte Reload
	ldr	x8, [sp, #200]
	ldr	x0, [x9, #40]
	str	x8, [x9, #40]
	bl	_tuzo_release
	ldr	x8, [sp, #216]
	ldr	x8, [x8, #40]
	str	x8, [sp, #8]                    ; 8-byte Spill
	cbz	x8, LBB10_10
	b	LBB10_9
LBB10_9:                                ; %bb9
	ldr	x0, [sp, #8]                    ; 8-byte Reload
	adrp	x9, ___tuzo_sel_resetWithWidth_height_.8@PAGE
	adrp	x8, ___tuzo_sel_resetWithWidth_height_.8@PAGE
	add	x8, x8, ___tuzo_sel_resetWithWidth_height_.8@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_resetWithWidth_height_.8@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [sp, #216]
	ldr	w3, [x8, #12]
	ldr	x8, [sp, #216]
	ldr	w4, [x8, #16]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2728]
	str	xzr, [sp, #88]
	str	xzr, [sp, #96]
	str	x10, [sp, #88]
	str	w9, [sp, #96]
	ldr	x1, [sp, #88]
	ldr	x2, [sp, #96]
	blr	x8
	b	LBB10_11
LBB10_10:                               ; %bb10
	b	LBB10_11
LBB10_11:                               ; %bb11
	b	LBB10_12
LBB10_12:                               ; %bb12
	ldr	x0, [sp, #216]
	ldp	x29, x30, [sp, #224]            ; 16-byte Folded Reload
	add	sp, sp, #240
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_FlappyEngine$IM_gameOver$A_0 ; -- Begin function CL_FlappyEngine$IM_gameOver$A_0
	.weak_definition	_CL_FlappyEngine$IM_gameOver$A_0
	.p2align	2
_CL_FlappyEngine$IM_gameOver$A_0:        ; @"CL_FlappyEngine$IM_gameOver$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x8, [sp, #24]
	ldrb	w8, [x8, #24]
	and	w0, w8, #0x1
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_FlappyEngine$IM_processInfut$A_1 ; -- Begin function CL_FlappyEngine$IM_processInfut$A_1
	.weak_definition	_CL_FlappyEngine$IM_processInfut$A_1
	.p2align	2
_CL_FlappyEngine$IM_processInfut$A_1:    ; @"CL_FlappyEngine$IM_processInfut$A_1"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #80
	stp	x29, x30, [sp, #64]             ; 16-byte Folded Spill
	.cfi_def_cfa_offset 80
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	str	w3, [sp, #12]                   ; 4-byte Spill
	str	x1, [sp, #32]
	str	x2, [sp, #40]
	str	x0, [sp, #56]
	sxtb	w8, w3
	subs	w9, w8, #32
	cset	w9, eq
	and	w9, w9, #0x1
	strb	w9, [sp, #55]
	subs	w8, w8, #32
	b.eq	LBB12_2
	b	LBB12_1
LBB12_1:                                ; %bb1
	ldr	w8, [sp, #12]                   ; 4-byte Reload
	sxtb	w8, w8
	subs	w8, w8, #119
	cset	w8, eq
	and	w8, w8, #0x1
	strb	w8, [sp, #55]
	b	LBB12_2
LBB12_2:                                ; %bb2
	ldrb	w8, [sp, #55]
	and	w9, w8, #0x1
	and	w9, w9, #0x1
	strb	w9, [sp, #54]
	tbnz	w8, #0, LBB12_4
	b	LBB12_3
LBB12_3:                                ; %bb3
	ldr	w8, [sp, #12]                   ; 4-byte Reload
	sxtb	w8, w8
	subs	w8, w8, #87
	cset	w8, eq
	and	w8, w8, #0x1
	strb	w8, [sp, #54]
	b	LBB12_4
LBB12_4:                                ; %bb4
	ldrb	w8, [sp, #54]
	tbnz	w8, #0, LBB12_5
	b	LBB12_6
LBB12_5:                                ; %bb5
	ldr	x8, [sp, #56]
	ldr	x8, [x8, #32]
	str	x8, [sp]                        ; 8-byte Spill
	cbz	x8, LBB12_8
	b	LBB12_7
LBB12_6:                                ; %bb6
	ldr	w8, [sp, #12]                   ; 4-byte Reload
	sxtb	w8, w8
	subs	w9, w8, #113
	cset	w9, eq
	and	w9, w9, #0x1
	strb	w9, [sp, #53]
	subs	w8, w8, #113
	b.eq	LBB12_11
	b	LBB12_10
LBB12_7:                                ; %bb7
	ldr	x0, [sp]                        ; 8-byte Reload
	adrp	x9, ___tuzo_sel_flap.9@PAGE
	adrp	x8, ___tuzo_sel_flap.9@PAGE
	add	x8, x8, ___tuzo_sel_flap.9@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_flap.9@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2664]
	str	xzr, [sp, #16]
	str	xzr, [sp, #24]
	str	x10, [sp, #16]
	str	w9, [sp, #24]
	ldr	x1, [sp, #16]
	ldr	x2, [sp, #24]
	blr	x8
	b	LBB12_9
LBB12_8:                                ; %bb8
	b	LBB12_9
LBB12_9:                                ; %bb9
	b	LBB12_15
LBB12_10:                               ; %bb10
	ldr	w8, [sp, #12]                   ; 4-byte Reload
	sxtb	w8, w8
	subs	w8, w8, #81
	cset	w8, eq
	and	w8, w8, #0x1
	strb	w8, [sp, #53]
	b	LBB12_11
LBB12_11:                               ; %bb11
	ldrb	w8, [sp, #53]
	tbnz	w8, #0, LBB12_12
	b	LBB12_13
LBB12_12:                               ; %bb12
	ldr	x9, [sp, #56]
	mov	w8, #1                          ; =0x1
	and	w8, w8, #0x1
	and	w8, w8, #0x1
	strb	w8, [x9, #24]
	b	LBB12_14
LBB12_13:                               ; %bb13
	b	LBB12_14
LBB12_14:                               ; %bb14
	b	LBB12_15
LBB12_15:                               ; %bb15
	ldp	x29, x30, [sp, #64]             ; 16-byte Folded Reload
	add	sp, sp, #80
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_FlappyEngine$IM_update$A_0   ; -- Begin function CL_FlappyEngine$IM_update$A_0
	.weak_definition	_CL_FlappyEngine$IM_update$A_0
	.p2align	2
_CL_FlappyEngine$IM_update$A_0:          ; @"CL_FlappyEngine$IM_update$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #368
	stp	x28, x27, [sp, #336]            ; 16-byte Folded Spill
	stp	x29, x30, [sp, #352]            ; 16-byte Folded Spill
	.cfi_def_cfa_offset 368
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	.cfi_offset w27, -24
	.cfi_offset w28, -32
	str	x1, [sp, #272]
	str	x2, [sp, #280]
	str	x0, [sp, #328]
	ldr	x8, [sp, #328]
	ldrb	w8, [x8, #24]
	tbnz	w8, #0, LBB13_1
	b	LBB13_2
LBB13_1:                                ; %bb1
	ldp	x29, x30, [sp, #352]            ; 16-byte Folded Reload
	ldp	x28, x27, [sp, #336]            ; 16-byte Folded Reload
	add	sp, sp, #368
	ret
LBB13_2:                                ; %bb2
	b	LBB13_3
LBB13_3:                                ; %bb3
	ldr	x8, [sp, #328]
	ldr	x8, [x8, #32]
	str	x8, [sp, #120]                  ; 8-byte Spill
	cbz	x8, LBB13_5
	b	LBB13_4
LBB13_4:                                ; %bb4
	ldr	x0, [sp, #120]                  ; 8-byte Reload
	adrp	x9, ___tuzo_sel_fall.10@PAGE
	adrp	x8, ___tuzo_sel_fall.10@PAGE
	add	x8, x8, ___tuzo_sel_fall.10@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_fall.10@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2656]
	str	xzr, [sp, #256]
	str	xzr, [sp, #264]
	str	x10, [sp, #256]
	str	w9, [sp, #264]
	ldr	x1, [sp, #256]
	ldr	x2, [sp, #264]
	blr	x8
	b	LBB13_6
LBB13_5:                                ; %bb5
	b	LBB13_6
LBB13_6:                                ; %bb6
	ldr	x8, [sp, #328]
	ldr	x8, [x8, #40]
	str	x8, [sp, #112]                  ; 8-byte Spill
	cbz	x8, LBB13_8
	b	LBB13_7
LBB13_7:                                ; %bb7
	ldr	x0, [sp, #112]                  ; 8-byte Reload
	adrp	x9, ___tuzo_sel_moveLeft.11@PAGE
	adrp	x8, ___tuzo_sel_moveLeft.11@PAGE
	add	x8, x8, ___tuzo_sel_moveLeft.11@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_moveLeft.11@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2704]
	str	xzr, [sp, #240]
	str	xzr, [sp, #248]
	str	x10, [sp, #240]
	str	w9, [sp, #248]
	ldr	x1, [sp, #240]
	ldr	x2, [sp, #248]
	blr	x8
	b	LBB13_9
LBB13_8:                                ; %bb8
	b	LBB13_9
LBB13_9:                                ; %bb9
	mov	w8, #6                          ; =0x6
	str	w8, [sp, #324]
	ldr	x8, [sp, #328]
	ldr	x8, [x8, #32]
	str	x8, [sp, #96]                   ; 8-byte Spill
	mov	w9, #0                          ; =0x0
	str	w9, [sp, #108]                  ; 4-byte Spill
	cbz	x8, LBB13_11
	b	LBB13_10
LBB13_10:                               ; %bb10
	ldr	x0, [sp, #96]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_y.12@PAGE
	adrp	x8, ___tuzo_sel_y.12@PAGE
	add	x8, x8, ___tuzo_sel_y.12@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_y.12@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2752]
	str	xzr, [sp, #224]
	str	xzr, [sp, #232]
	str	x10, [sp, #224]
	str	w9, [sp, #232]
	ldr	x1, [sp, #224]
	ldr	x2, [sp, #232]
	blr	x8
	str	w0, [sp, #316]
	b	LBB13_12
LBB13_11:                               ; %bb11
	ldr	w8, [sp, #108]                  ; 4-byte Reload
	str	w8, [sp, #316]
	b	LBB13_12
LBB13_12:                               ; %bb12
	ldr	w8, [sp, #316]
	str	w8, [sp, #320]
	ldr	w8, [sp, #320]
	ldr	x9, [sp, #328]
	ldr	w9, [x9, #16]
	subs	w9, w9, #1
	subs	w8, w8, w9
	cset	w8, lt
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB13_13
	b	LBB13_14
LBB13_13:                               ; %bb13
	ldr	x9, [sp, #328]
	mov	w8, #1                          ; =0x1
	and	w8, w8, #0x1
	and	w8, w8, #0x1
	strb	w8, [x9, #24]
	ldp	x29, x30, [sp, #352]            ; 16-byte Folded Reload
	ldp	x28, x27, [sp, #336]            ; 16-byte Folded Reload
	add	sp, sp, #368
	ret
LBB13_14:                               ; %bb14
	b	LBB13_15
LBB13_15:                               ; %bb15
	ldr	x8, [sp, #328]
	ldr	x8, [x8, #40]
	str	x8, [sp, #80]                   ; 8-byte Spill
	mov	w9, #0                          ; =0x0
	str	w9, [sp, #92]                   ; 4-byte Spill
	cbz	x8, LBB13_17
	b	LBB13_16
LBB13_16:                               ; %bb16
	ldr	x0, [sp, #80]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_x.13@PAGE
	adrp	x8, ___tuzo_sel_x.13@PAGE
	add	x8, x8, ___tuzo_sel_x.13@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_x.13@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2744]
	str	xzr, [sp, #208]
	str	xzr, [sp, #216]
	str	x10, [sp, #208]
	str	w9, [sp, #216]
	ldr	x1, [sp, #208]
	ldr	x2, [sp, #216]
	blr	x8
	str	w0, [sp, #312]
	b	LBB13_18
LBB13_17:                               ; %bb17
	ldr	w8, [sp, #92]                   ; 4-byte Reload
	str	w8, [sp, #312]
	b	LBB13_18
LBB13_18:                               ; %bb18
	ldr	w8, [sp, #312]
	ldr	w9, [sp, #324]
	subs	w8, w8, w9
	b.eq	LBB13_19
	b	LBB13_20
LBB13_19:                               ; %bb19
	ldr	w8, [sp, #320]
	str	w8, [sp, #60]                   ; 4-byte Spill
	ldr	x8, [sp, #328]
	ldr	x8, [x8, #40]
	str	x8, [sp, #64]                   ; 8-byte Spill
	mov	w9, #0                          ; =0x0
	str	w9, [sp, #76]                   ; 4-byte Spill
	cbz	x8, LBB13_22
	b	LBB13_21
LBB13_20:                               ; %bb20
	b	LBB13_35
LBB13_21:                               ; %bb21
	ldr	x0, [sp, #64]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_gapY.14@PAGE
	adrp	x8, ___tuzo_sel_gapY.14@PAGE
	add	x8, x8, ___tuzo_sel_gapY.14@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_gapY.14@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2688]
	str	xzr, [sp, #192]
	str	xzr, [sp, #200]
	str	x10, [sp, #192]
	str	w9, [sp, #200]
	ldr	x1, [sp, #192]
	ldr	x2, [sp, #200]
	blr	x8
	str	w0, [sp, #308]
	b	LBB13_23
LBB13_22:                               ; %bb22
	ldr	w8, [sp, #76]                   ; 4-byte Reload
	str	w8, [sp, #308]
	b	LBB13_23
LBB13_23:                               ; %bb23
	ldr	w8, [sp, #60]                   ; 4-byte Reload
	ldr	w9, [sp, #308]
	subs	w10, w8, w9
	cset	w10, lt
	and	w10, w10, #0x1
	strb	w10, [sp, #307]
	subs	w8, w8, w9
	b.lt	LBB13_25
	b	LBB13_24
LBB13_24:                               ; %bb24
	ldr	w8, [sp, #320]
	str	w8, [sp, #44]                   ; 4-byte Spill
	ldr	x8, [sp, #328]
	ldr	x8, [x8, #40]
	str	x8, [sp, #48]                   ; 8-byte Spill
	mov	w9, #0                          ; =0x0
	str	w9, [sp, #56]                   ; 4-byte Spill
	cbz	x8, LBB13_27
	b	LBB13_26
LBB13_25:                               ; %bb25
	ldrb	w8, [sp, #307]
	tbnz	w8, #0, LBB13_32
	b	LBB13_33
LBB13_26:                               ; %bb26
	ldr	x0, [sp, #48]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_gapY.14@PAGE
	adrp	x8, ___tuzo_sel_gapY.14@PAGE
	add	x8, x8, ___tuzo_sel_gapY.14@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_gapY.14@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2688]
	str	xzr, [sp, #176]
	str	xzr, [sp, #184]
	str	x10, [sp, #176]
	str	w9, [sp, #184]
	ldr	x1, [sp, #176]
	ldr	x2, [sp, #184]
	blr	x8
	str	w0, [sp, #300]
	b	LBB13_28
LBB13_27:                               ; %bb27
	ldr	w8, [sp, #56]                   ; 4-byte Reload
	str	w8, [sp, #300]
	b	LBB13_28
LBB13_28:                               ; %bb28
	ldr	w8, [sp, #300]
	str	w8, [sp, #28]                   ; 4-byte Spill
	ldr	x8, [sp, #328]
	ldr	x8, [x8, #40]
	str	x8, [sp, #32]                   ; 8-byte Spill
	mov	w9, #0                          ; =0x0
	str	w9, [sp, #40]                   ; 4-byte Spill
	cbz	x8, LBB13_30
	b	LBB13_29
LBB13_29:                               ; %bb29
	ldr	x0, [sp, #32]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_gapHeight.15@PAGE
	adrp	x8, ___tuzo_sel_gapHeight.15@PAGE
	add	x8, x8, ___tuzo_sel_gapHeight.15@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_gapHeight.15@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2680]
	str	xzr, [sp, #160]
	str	xzr, [sp, #168]
	str	x10, [sp, #160]
	str	w9, [sp, #168]
	ldr	x1, [sp, #160]
	ldr	x2, [sp, #168]
	blr	x8
	str	w0, [sp, #296]
	b	LBB13_31
LBB13_30:                               ; %bb30
	ldr	w8, [sp, #40]                   ; 4-byte Reload
	str	w8, [sp, #296]
	b	LBB13_31
LBB13_31:                               ; %bb31
	ldr	w8, [sp, #44]                   ; 4-byte Reload
	ldr	w9, [sp, #28]                   ; 4-byte Reload
	ldr	w10, [sp, #296]
	add	w9, w9, w10
	subs	w8, w8, w9
	cset	w8, lt
	mov	w10, #0                         ; =0x0
	mov	w9, #1                          ; =0x1
	and	w10, w10, #0x1
	subs	w8, w8, w10
	cset	w8, eq
	and	w8, w8, w9
	strb	w8, [sp, #307]
	b	LBB13_25
LBB13_32:                               ; %bb32
	ldr	x9, [sp, #328]
	mov	w8, #1                          ; =0x1
	and	w8, w8, #0x1
	and	w8, w8, #0x1
	strb	w8, [x9, #24]
	ldp	x29, x30, [sp, #352]            ; 16-byte Folded Reload
	ldp	x28, x27, [sp, #336]            ; 16-byte Folded Reload
	add	sp, sp, #368
	ret
LBB13_33:                               ; %bb33
	b	LBB13_34
LBB13_34:                               ; %bb34
	b	LBB13_35
LBB13_35:                               ; %bb35
	ldr	x8, [sp, #328]
	ldr	x8, [x8, #40]
	str	x8, [sp, #16]                   ; 8-byte Spill
	mov	w9, #0                          ; =0x0
	str	w9, [sp, #24]                   ; 4-byte Spill
	cbz	x8, LBB13_37
	b	LBB13_36
LBB13_36:                               ; %bb36
	ldr	x0, [sp, #16]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_x.13@PAGE
	adrp	x8, ___tuzo_sel_x.13@PAGE
	add	x8, x8, ___tuzo_sel_x.13@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_x.13@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2744]
	str	xzr, [sp, #144]
	str	xzr, [sp, #152]
	str	x10, [sp, #144]
	str	w9, [sp, #152]
	ldr	x1, [sp, #144]
	ldr	x2, [sp, #152]
	blr	x8
	str	w0, [sp, #292]
	b	LBB13_38
LBB13_37:                               ; %bb37
	ldr	w8, [sp, #24]                   ; 4-byte Reload
	str	w8, [sp, #292]
	b	LBB13_38
LBB13_38:                               ; %bb38
	ldr	w9, [sp, #292]
	mov	w8, #1                          ; =0x1
	subs	w8, w8, w9
	cset	w8, lt
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB13_39
	b	LBB13_40
LBB13_39:                               ; %bb39
	ldr	x8, [sp, #328]
	ldr	x8, [x8, #40]
	str	x8, [sp, #8]                    ; 8-byte Spill
	cbz	x8, LBB13_42
	b	LBB13_41
LBB13_40:                               ; %bb40
	b	LBB13_44
LBB13_41:                               ; %bb41
	ldr	x0, [sp, #8]                    ; 8-byte Reload
	adrp	x9, ___tuzo_sel_resetWithWidth_height_.8@PAGE
	adrp	x8, ___tuzo_sel_resetWithWidth_height_.8@PAGE
	add	x8, x8, ___tuzo_sel_resetWithWidth_height_.8@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_resetWithWidth_height_.8@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [sp, #328]
	ldr	w3, [x8, #12]
	ldr	x8, [sp, #328]
	ldr	w4, [x8, #16]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2728]
	str	xzr, [sp, #128]
	str	xzr, [sp, #136]
	str	x10, [sp, #128]
	str	w9, [sp, #136]
	ldr	x1, [sp, #128]
	ldr	x2, [sp, #136]
	blr	x8
	b	LBB13_43
LBB13_42:                               ; %bb42
	b	LBB13_43
LBB13_43:                               ; %bb43
	ldr	x9, [sp, #328]
	ldr	w8, [x9, #20]
	add	w8, w8, #1
	str	w8, [x9, #20]
	b	LBB13_44
LBB13_44:                               ; %bb44
	ldp	x29, x30, [sp, #352]            ; 16-byte Folded Reload
	ldp	x28, x27, [sp, #336]            ; 16-byte Folded Reload
	add	sp, sp, #368
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_FlappyEngine$IM_renderWithScoreBlock$A_1 ; -- Begin function CL_FlappyEngine$IM_renderWithScoreBlock$A_1
	.weak_definition	_CL_FlappyEngine$IM_renderWithScoreBlock$A_1
	.p2align	2
_CL_FlappyEngine$IM_renderWithScoreBlock$A_1: ; @"CL_FlappyEngine$IM_renderWithScoreBlock$A_1"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #272
	stp	x28, x27, [sp, #240]            ; 16-byte Folded Spill
	stp	x29, x30, [sp, #256]            ; 16-byte Folded Spill
	.cfi_def_cfa_offset 272
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	.cfi_offset w27, -24
	.cfi_offset w28, -32
	str	x3, [sp, #64]                   ; 8-byte Spill
	str	x1, [sp, #160]
	str	x2, [sp, #168]
	str	x0, [sp, #232]
	adrp	x0, l_.g46@PAGE
	add	x0, x0, l_.g46@PAGEOFF
	bl	_printf
	adrp	x0, l_.g22@PAGE
	add	x0, x0, l_.g22@PAGEOFF
	str	x0, [sp, #72]                   ; 8-byte Spill
	bl	_printf
	adrp	x0, l_.g47@PAGE
	add	x0, x0, l_.g47@PAGEOFF
	bl	_printf
	ldr	x0, [sp, #72]                   ; 8-byte Reload
	bl	_printf
	mov	w8, #6                          ; =0x6
	str	w8, [sp, #228]
	ldr	x8, [sp, #232]
	ldr	x8, [x8, #32]
	str	x8, [sp, #80]                   ; 8-byte Spill
	mov	w9, #0                          ; =0x0
	str	w9, [sp, #92]                   ; 4-byte Spill
	cbz	x8, LBB14_2
	b	LBB14_1
LBB14_1:                                ; %bb1
	ldr	x0, [sp, #80]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_y.12@PAGE
	adrp	x8, ___tuzo_sel_y.12@PAGE
	add	x8, x8, ___tuzo_sel_y.12@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_y.12@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2752]
	str	xzr, [sp, #144]
	str	xzr, [sp, #152]
	str	x10, [sp, #144]
	str	w9, [sp, #152]
	ldr	x1, [sp, #144]
	ldr	x2, [sp, #152]
	blr	x8
	str	w0, [sp, #220]
	b	LBB14_3
LBB14_2:                                ; %bb2
	ldr	w8, [sp, #92]                   ; 4-byte Reload
	str	w8, [sp, #220]
	b	LBB14_3
LBB14_3:                                ; %bb3
	ldr	w8, [sp, #220]
	str	w8, [sp, #224]
	ldr	x8, [sp, #232]
	ldr	x8, [x8, #40]
	str	x8, [sp, #48]                   ; 8-byte Spill
	mov	w9, #0                          ; =0x0
	str	w9, [sp, #60]                   ; 4-byte Spill
	cbz	x8, LBB14_5
	b	LBB14_4
LBB14_4:                                ; %bb4
	ldr	x0, [sp, #48]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_x.13@PAGE
	adrp	x8, ___tuzo_sel_x.13@PAGE
	add	x8, x8, ___tuzo_sel_x.13@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_x.13@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2744]
	str	xzr, [sp, #128]
	str	xzr, [sp, #136]
	str	x10, [sp, #128]
	str	w9, [sp, #136]
	ldr	x1, [sp, #128]
	ldr	x2, [sp, #136]
	blr	x8
	str	w0, [sp, #212]
	b	LBB14_6
LBB14_5:                                ; %bb5
	ldr	w8, [sp, #60]                   ; 4-byte Reload
	str	w8, [sp, #212]
	b	LBB14_6
LBB14_6:                                ; %bb6
	ldr	w8, [sp, #212]
	str	w8, [sp, #216]
	ldr	x8, [sp, #232]
	ldr	x8, [x8, #40]
	str	x8, [sp, #32]                   ; 8-byte Spill
	mov	w9, #0                          ; =0x0
	str	w9, [sp, #44]                   ; 4-byte Spill
	cbz	x8, LBB14_8
	b	LBB14_7
LBB14_7:                                ; %bb7
	ldr	x0, [sp, #32]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_gapY.14@PAGE
	adrp	x8, ___tuzo_sel_gapY.14@PAGE
	add	x8, x8, ___tuzo_sel_gapY.14@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_gapY.14@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2688]
	str	xzr, [sp, #112]
	str	xzr, [sp, #120]
	str	x10, [sp, #112]
	str	w9, [sp, #120]
	ldr	x1, [sp, #112]
	ldr	x2, [sp, #120]
	blr	x8
	str	w0, [sp, #204]
	b	LBB14_9
LBB14_8:                                ; %bb8
	ldr	w8, [sp, #44]                   ; 4-byte Reload
	str	w8, [sp, #204]
	b	LBB14_9
LBB14_9:                                ; %bb9
	ldr	w8, [sp, #204]
	str	w8, [sp, #208]
	ldr	x8, [sp, #232]
	ldr	x8, [x8, #40]
	str	x8, [sp, #16]                   ; 8-byte Spill
	mov	w9, #0                          ; =0x0
	str	w9, [sp, #28]                   ; 4-byte Spill
	cbz	x8, LBB14_11
	b	LBB14_10
LBB14_10:                               ; %bb10
	ldr	x0, [sp, #16]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_gapHeight.15@PAGE
	adrp	x8, ___tuzo_sel_gapHeight.15@PAGE
	add	x8, x8, ___tuzo_sel_gapHeight.15@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_gapHeight.15@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2680]
	str	xzr, [sp, #96]
	str	xzr, [sp, #104]
	str	x10, [sp, #96]
	str	w9, [sp, #104]
	ldr	x1, [sp, #96]
	ldr	x2, [sp, #104]
	blr	x8
	str	w0, [sp, #196]
	b	LBB14_12
LBB14_11:                               ; %bb11
	ldr	w8, [sp, #28]                   ; 4-byte Reload
	str	w8, [sp, #196]
	b	LBB14_12
LBB14_12:                               ; %bb12
	ldr	w8, [sp, #196]
	str	w8, [sp, #200]
	str	wzr, [sp, #192]
	b	LBB14_13
LBB14_13:                               ; %bb13
                                        ; =>This Loop Header: Depth=1
                                        ;     Child Loop BB14_17 Depth 2
	ldr	w8, [sp, #192]
	ldr	x9, [sp, #232]
	ldr	w9, [x9, #16]
	subs	w8, w8, w9
	b.lt	LBB14_14
	b	LBB14_16
LBB14_14:                               ; %bb14
                                        ;   in Loop: Header=BB14_13 Depth=1
	str	wzr, [sp, #188]
	b	LBB14_17
LBB14_15:                               ; %bb15
                                        ;   in Loop: Header=BB14_13 Depth=1
	ldr	w8, [sp, #192]
	add	w8, w8, #1
	str	w8, [sp, #192]
	b	LBB14_13
LBB14_16:                               ; %bb16
	ldr	x0, [sp, #64]                   ; 8-byte Reload
	ldr	x8, [sp, #232]
	ldr	w1, [x8, #20]
	ldr	x8, [x0, #16]
	blr	x8
	str	w0, [sp, #184]
	ldr	w8, [sp, #184]
                                        ; kill: def $x8 killed $w8
	mov	x9, sp
	str	x8, [x9]
	adrp	x0, l_.g53@PAGE
	add	x0, x0, l_.g53@PAGEOFF
	bl	_printf
	adrp	x0, l_.g22@PAGE
	add	x0, x0, l_.g22@PAGEOFF
	bl	_printf
	ldp	x29, x30, [sp, #256]            ; 16-byte Folded Reload
	ldp	x28, x27, [sp, #240]            ; 16-byte Folded Reload
	add	sp, sp, #272
	ret
LBB14_17:                               ; %bb17
                                        ;   Parent Loop BB14_13 Depth=1
                                        ; =>  This Inner Loop Header: Depth=2
	ldr	w8, [sp, #188]
	ldr	x9, [sp, #232]
	ldr	w9, [x9, #12]
	subs	w8, w8, w9
	b.lt	LBB14_18
	b	LBB14_20
LBB14_18:                               ; %bb18
                                        ;   in Loop: Header=BB14_17 Depth=2
	ldr	w8, [sp, #192]
	subs	w9, w8, #0
	cset	w9, eq
	and	w9, w9, #0x1
	strb	w9, [sp, #183]
	cbz	w8, LBB14_22
	b	LBB14_21
LBB14_19:                               ; %bb19
                                        ;   in Loop: Header=BB14_17 Depth=2
	ldr	w8, [sp, #188]
	add	w8, w8, #1
	str	w8, [sp, #188]
	b	LBB14_17
LBB14_20:                               ; %bb20
                                        ;   in Loop: Header=BB14_13 Depth=1
	adrp	x0, l_.g52@PAGE
	add	x0, x0, l_.g52@PAGEOFF
	bl	_printf
	b	LBB14_15
LBB14_21:                               ; %bb21
                                        ;   in Loop: Header=BB14_17 Depth=2
	ldr	w8, [sp, #192]
	ldr	x9, [sp, #232]
	ldr	w9, [x9, #16]
	subs	w9, w9, #1
	subs	w8, w8, w9
	cset	w8, eq
	and	w8, w8, #0x1
	strb	w8, [sp, #183]
	b	LBB14_22
LBB14_22:                               ; %bb22
                                        ;   in Loop: Header=BB14_17 Depth=2
	ldrb	w8, [sp, #183]
	and	w9, w8, #0x1
	and	w9, w9, #0x1
	strb	w9, [sp, #182]
	tbnz	w8, #0, LBB14_24
	b	LBB14_23
LBB14_23:                               ; %bb23
                                        ;   in Loop: Header=BB14_17 Depth=2
	ldr	w8, [sp, #188]
	subs	w8, w8, #0
	cset	w8, eq
	and	w8, w8, #0x1
	strb	w8, [sp, #182]
	b	LBB14_24
LBB14_24:                               ; %bb24
                                        ;   in Loop: Header=BB14_17 Depth=2
	ldrb	w8, [sp, #182]
	and	w9, w8, #0x1
	and	w9, w9, #0x1
	strb	w9, [sp, #181]
	tbnz	w8, #0, LBB14_26
	b	LBB14_25
LBB14_25:                               ; %bb25
                                        ;   in Loop: Header=BB14_17 Depth=2
	ldr	w8, [sp, #188]
	ldr	x9, [sp, #232]
	ldr	w9, [x9, #12]
	subs	w9, w9, #1
	subs	w8, w8, w9
	cset	w8, eq
	and	w8, w8, #0x1
	strb	w8, [sp, #181]
	b	LBB14_26
LBB14_26:                               ; %bb26
                                        ;   in Loop: Header=BB14_17 Depth=2
	ldrb	w8, [sp, #181]
	tbnz	w8, #0, LBB14_27
	b	LBB14_28
LBB14_27:                               ; %bb27
                                        ;   in Loop: Header=BB14_17 Depth=2
	adrp	x0, l_.g48@PAGE
	add	x0, x0, l_.g48@PAGEOFF
	bl	_printf
	b	LBB14_42
LBB14_28:                               ; %bb28
                                        ;   in Loop: Header=BB14_17 Depth=2
	ldr	w8, [sp, #192]
	ldr	w9, [sp, #224]
	subs	w10, w8, w9
	cset	w10, eq
	and	w10, w10, #0x1
	strb	w10, [sp, #180]
	subs	w8, w8, w9
	b.eq	LBB14_29
	b	LBB14_30
LBB14_29:                               ; %bb29
                                        ;   in Loop: Header=BB14_17 Depth=2
	ldr	w8, [sp, #188]
	ldr	w9, [sp, #228]
	subs	w8, w8, w9
	cset	w8, eq
	and	w8, w8, #0x1
	strb	w8, [sp, #180]
	b	LBB14_30
LBB14_30:                               ; %bb30
                                        ;   in Loop: Header=BB14_17 Depth=2
	ldrb	w8, [sp, #180]
	tbnz	w8, #0, LBB14_31
	b	LBB14_32
LBB14_31:                               ; %bb31
                                        ;   in Loop: Header=BB14_17 Depth=2
	adrp	x0, l_.g49@PAGE
	add	x0, x0, l_.g49@PAGEOFF
	bl	_printf
	b	LBB14_41
LBB14_32:                               ; %bb32
                                        ;   in Loop: Header=BB14_17 Depth=2
	ldr	w8, [sp, #188]
	ldr	w9, [sp, #216]
	subs	w8, w8, w9
	b.eq	LBB14_33
	b	LBB14_34
LBB14_33:                               ; %bb33
                                        ;   in Loop: Header=BB14_17 Depth=2
	ldr	w8, [sp, #192]
	ldr	w9, [sp, #208]
	subs	w10, w8, w9
	cset	w10, lt
	and	w10, w10, #0x1
	strb	w10, [sp, #179]
	subs	w8, w8, w9
	b.lt	LBB14_36
	b	LBB14_35
LBB14_34:                               ; %bb34
                                        ;   in Loop: Header=BB14_17 Depth=2
	adrp	x0, l_.g51@PAGE
	add	x0, x0, l_.g51@PAGEOFF
	bl	_printf
	b	LBB14_40
LBB14_35:                               ; %bb35
                                        ;   in Loop: Header=BB14_17 Depth=2
	ldr	w8, [sp, #192]
	ldr	w9, [sp, #208]
	ldr	w10, [sp, #200]
	add	w9, w9, w10
	subs	w8, w8, w9
	cset	w8, lt
	mov	w10, #0                         ; =0x0
	mov	w9, #1                          ; =0x1
	and	w10, w10, #0x1
	subs	w8, w8, w10
	cset	w8, eq
	and	w8, w8, w9
	strb	w8, [sp, #179]
	b	LBB14_36
LBB14_36:                               ; %bb36
                                        ;   in Loop: Header=BB14_17 Depth=2
	ldrb	w8, [sp, #179]
	tbnz	w8, #0, LBB14_37
	b	LBB14_38
LBB14_37:                               ; %bb37
                                        ;   in Loop: Header=BB14_17 Depth=2
	adrp	x0, l_.g50@PAGE
	add	x0, x0, l_.g50@PAGEOFF
	bl	_printf
	b	LBB14_39
LBB14_38:                               ; %bb38
                                        ;   in Loop: Header=BB14_17 Depth=2
	adrp	x0, l_.g51@PAGE
	add	x0, x0, l_.g51@PAGEOFF
	bl	_printf
	b	LBB14_39
LBB14_39:                               ; %bb39
                                        ;   in Loop: Header=BB14_17 Depth=2
	b	LBB14_40
LBB14_40:                               ; %bb40
                                        ;   in Loop: Header=BB14_17 Depth=2
	b	LBB14_41
LBB14_41:                               ; %bb41
                                        ;   in Loop: Header=BB14_17 Depth=2
	b	LBB14_42
LBB14_42:                               ; %bb42
                                        ;   in Loop: Header=BB14_17 Depth=2
	b	LBB14_19
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_FlappyEngine$IM_dealloc$A_0  ; -- Begin function CL_FlappyEngine$IM_dealloc$A_0
	.weak_definition	_CL_FlappyEngine$IM_dealloc$A_0
	.p2align	2
_CL_FlappyEngine$IM_dealloc$A_0:         ; @"CL_FlappyEngine$IM_dealloc$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #112
	stp	x29, x30, [sp, #96]             ; 16-byte Folded Spill
	.cfi_def_cfa_offset 112
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	str	x1, [sp, #72]
	str	x2, [sp, #80]
	str	x0, [sp, #88]
	ldr	x8, [sp, #88]
	ldr	x8, [x8, #32]
	subs	x8, x8, #0
	cset	w8, eq
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB15_1
	b	LBB15_2
LBB15_1:                                ; %bb1
	ldr	x8, [sp, #88]
	ldr	x8, [x8, #32]
	str	x8, [sp, #16]                   ; 8-byte Spill
	cbz	x8, LBB15_4
	b	LBB15_3
LBB15_2:                                ; %bb2
	b	LBB15_6
LBB15_3:                                ; %bb3
	ldr	x0, [sp, #16]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_release.6@PAGE
	adrp	x8, ___tuzo_sel_release.6@PAGE
	add	x8, x8, ___tuzo_sel_release.6@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_release.6@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #1856]
	str	xzr, [sp, #56]
	str	xzr, [sp, #64]
	str	x10, [sp, #56]
	str	w9, [sp, #64]
	ldr	x1, [sp, #56]
	ldr	x2, [sp, #64]
	blr	x8
	b	LBB15_5
LBB15_4:                                ; %bb4
	b	LBB15_5
LBB15_5:                                ; %bb5
	b	LBB15_6
LBB15_6:                                ; %bb6
	ldr	x8, [sp, #88]
	ldr	x8, [x8, #40]
	subs	x8, x8, #0
	cset	w8, eq
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB15_7
	b	LBB15_8
LBB15_7:                                ; %bb7
	ldr	x8, [sp, #88]
	ldr	x8, [x8, #40]
	str	x8, [sp, #8]                    ; 8-byte Spill
	cbz	x8, LBB15_10
	b	LBB15_9
LBB15_8:                                ; %bb8
	b	LBB15_12
LBB15_9:                                ; %bb9
	ldr	x0, [sp, #8]                    ; 8-byte Reload
	adrp	x9, ___tuzo_sel_release.6@PAGE
	adrp	x8, ___tuzo_sel_release.6@PAGE
	add	x8, x8, ___tuzo_sel_release.6@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_release.6@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #1856]
	str	xzr, [sp, #40]
	str	xzr, [sp, #48]
	str	x10, [sp, #40]
	str	w9, [sp, #48]
	ldr	x1, [sp, #40]
	ldr	x2, [sp, #48]
	blr	x8
	b	LBB15_11
LBB15_10:                               ; %bb10
	b	LBB15_11
LBB15_11:                               ; %bb11
	b	LBB15_12
LBB15_12:                               ; %bb12
	ldr	x0, [sp, #88]
	adrp	x9, ___tuzo_sel_dealloc.16@PAGE
	adrp	x8, ___tuzo_sel_dealloc.16@PAGE
	add	x8, x8, ___tuzo_sel_dealloc.16@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_dealloc.16@PAGEOFF]
	ldr	w8, [x8, #8]
	str	xzr, [sp, #24]
	str	xzr, [sp, #32]
	str	x9, [sp, #24]
	str	w8, [sp, #32]
	ldr	x1, [sp, #24]
	ldr	x2, [sp, #32]
	bl	_CL_NPObject$IM_dealloc$A_0
	ldp	x29, x30, [sp, #96]             ; 16-byte Folded Reload
	add	sp, sp, #112
	ret
	.cfi_endproc
                                        ; -- End function
	.p2align	2                               ; -- Begin function disableRawMode
_disableRawMode:                        ; @disableRawMode
	.cfi_startproc
; %bb.0:                                ; %bb0
	stp	x29, x30, [sp, #-16]!           ; 16-byte Folded Spill
	.cfi_def_cfa_offset 16
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	mov	w0, #0                          ; =0x0
	mov	w1, #2                          ; =0x2
	adrp	x2, _orig_termios@PAGE
	add	x2, x2, _orig_termios@PAGEOFF
	bl	_tcsetattr
	adrp	x0, l_.g1@PAGE
	add	x0, x0, l_.g1@PAGEOFF
	bl	_printf
	adrp	x8, ___stdoutp@GOTPAGE
	ldr	x8, [x8, ___stdoutp@GOTPAGEOFF]
	ldr	x0, [x8]
	bl	_fflush
	ldp	x29, x30, [sp], #16             ; 16-byte Folded Reload
	ret
	.cfi_endproc
                                        ; -- End function
	.p2align	2                               ; -- Begin function enableRawMode
_enableRawMode:                         ; @enableRawMode
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #192
	stp	x28, x27, [sp, #96]             ; 16-byte Folded Spill
	stp	x26, x25, [sp, #112]            ; 16-byte Folded Spill
	stp	x24, x23, [sp, #128]            ; 16-byte Folded Spill
	stp	x22, x21, [sp, #144]            ; 16-byte Folded Spill
	stp	x20, x19, [sp, #160]            ; 16-byte Folded Spill
	stp	x29, x30, [sp, #176]            ; 16-byte Folded Spill
	.cfi_def_cfa_offset 192
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	.cfi_offset w19, -24
	.cfi_offset w20, -32
	.cfi_offset w21, -40
	.cfi_offset w22, -48
	.cfi_offset w23, -56
	.cfi_offset w24, -64
	.cfi_offset w25, -72
	.cfi_offset w26, -80
	.cfi_offset w27, -88
	.cfi_offset w28, -96
	mov	w0, #0                          ; =0x0
	str	w0, [sp, #20]                   ; 4-byte Spill
	adrp	x8, _orig_termios@PAGE
	str	x8, [sp]                        ; 8-byte Spill
	adrp	x1, _orig_termios@PAGE
	add	x1, x1, _orig_termios@PAGEOFF
	str	x1, [sp, #8]                    ; 8-byte Spill
	bl	_tcgetattr
	adrp	x0, _disableRawMode@PAGE
	add	x0, x0, _disableRawMode@PAGEOFF
	bl	_atexit
	ldr	x9, [sp]                        ; 8-byte Reload
	ldr	x8, [sp, #8]                    ; 8-byte Reload
	ldr	w0, [sp, #20]                   ; 4-byte Reload
	ldr	x28, [x9, _orig_termios@PAGEOFF]
	ldr	x27, [x8, #8]
	ldr	x26, [x8, #16]
	ldr	x25, [x8, #24]
	ldrb	w24, [x8, #32]
	ldrb	w23, [x8, #33]
	ldrb	w22, [x8, #34]
	ldrb	w21, [x8, #35]
	ldrb	w20, [x8, #36]
	ldrb	w19, [x8, #37]
	ldrb	w7, [x8, #38]
	ldrb	w6, [x8, #39]
	ldrb	w5, [x8, #40]
	ldrb	w4, [x8, #41]
	ldrb	w3, [x8, #42]
	ldrb	w1, [x8, #43]
	ldrb	w17, [x8, #44]
	ldrb	w16, [x8, #45]
	ldrb	w15, [x8, #46]
	ldrb	w14, [x8, #47]
	ldrb	w13, [x8, #48]
	ldrb	w12, [x8, #49]
	ldrb	w11, [x8, #50]
	ldrb	w10, [x8, #51]
	ldr	x9, [x8, #56]
	ldr	x8, [x8, #64]
	add	x2, sp, #24
	str	x28, [sp, #24]
	str	x27, [sp, #32]
	str	x26, [sp, #40]
	str	x25, [sp, #48]
	strb	w24, [sp, #56]
	strb	w23, [sp, #57]
	strb	w22, [sp, #58]
	strb	w21, [sp, #59]
	strb	w20, [sp, #60]
	strb	w19, [sp, #61]
	strb	w7, [sp, #62]
	strb	w6, [sp, #63]
	strb	w5, [sp, #64]
	strb	w4, [sp, #65]
	strb	w3, [sp, #66]
	strb	w1, [sp, #67]
	strb	w17, [sp, #68]
	strb	w16, [sp, #69]
	strb	w15, [sp, #70]
	strb	w14, [sp, #71]
	strb	w13, [sp, #72]
	strb	w12, [sp, #73]
	strb	w11, [sp, #74]
	strb	w10, [sp, #75]
	str	x9, [sp, #80]
	str	x8, [sp, #88]
	ldr	x8, [sp, #48]
	mov	x9, #-265                       ; =0xfffffffffffffef7
	and	x8, x8, x9
	str	x8, [sp, #48]
	mov	w1, #2                          ; =0x2
	bl	_tcsetattr
	adrp	x0, l_.g3@PAGE
	add	x0, x0, l_.g3@PAGEOFF
	bl	_printf
	adrp	x8, ___stdoutp@GOTPAGE
	ldr	x8, [x8, ___stdoutp@GOTPAGEOFF]
	ldr	x0, [x8]
	bl	_fflush
	ldp	x29, x30, [sp, #176]            ; 16-byte Folded Reload
	ldp	x20, x19, [sp, #160]            ; 16-byte Folded Reload
	ldp	x22, x21, [sp, #144]            ; 16-byte Folded Reload
	ldp	x24, x23, [sp, #128]            ; 16-byte Folded Reload
	ldp	x26, x25, [sp, #112]            ; 16-byte Folded Reload
	ldp	x28, x27, [sp, #96]             ; 16-byte Folded Reload
	add	sp, sp, #192
	ret
	.cfi_endproc
                                        ; -- End function
	.p2align	2                               ; -- Begin function kbhit
_kbhit:                                 ; @kbhit
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #192
	stp	x29, x30, [sp, #176]            ; 16-byte Folded Spill
	.cfi_def_cfa_offset 192
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	mov	w8, #0                          ; =0x0
	str	w8, [sp, #4]                    ; 4-byte Spill
	mov	x8, #0                          ; =0x0
	str	x8, [sp, #16]                   ; 8-byte Spill
	add	x8, sp, #160
	str	x8, [sp, #24]                   ; 8-byte Spill
	str	xzr, [sp, #160]
	mov	w8, #18928                      ; =0x49f0
	movk	w8, #2, lsl #16
	str	w8, [sp, #168]
	mov	w1, #0                          ; =0x0
	mov	w8, #128                        ; =0x80
	mov	x2, x8
	add	x0, sp, #32
	str	x0, [sp, #8]                    ; 8-byte Spill
	bl	_memset
	ldr	w0, [sp, #4]                    ; 4-byte Reload
	ldr	x1, [sp, #8]                    ; 8-byte Reload
	bl	___tuzo_header_inline.__darwin_fd_set
	ldr	x1, [sp, #8]                    ; 8-byte Reload
	ldr	x3, [sp, #16]                   ; 8-byte Reload
	ldr	x4, [sp, #24]                   ; 8-byte Reload
	mov	w8, #1                          ; =0x1
	add	w0, w8, #0
	mov	x2, x3
	bl	_select
	ldp	x29, x30, [sp, #176]            ; 16-byte Folded Reload
	add	sp, sp, #192
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_main                           ; -- Begin function main
	.p2align	2
_main:                                  ; @main
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #288
	stp	x28, x27, [sp, #256]            ; 16-byte Folded Spill
	stp	x29, x30, [sp, #272]            ; 16-byte Folded Spill
	.cfi_def_cfa_offset 288
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	.cfi_offset w27, -24
	.cfi_offset w28, -32
	bl	_tuzo_autoreleasepool_push
	str	x0, [sp, #48]                   ; 8-byte Spill
	mov	x0, #0                          ; =0x0
	bl	_time
                                        ; kill: def $w0 killed $w0 killed $x0
	bl	_srand
	bl	_enableRawMode
	adrp	x0, l_.g4@PAGE
	add	x0, x0, l_.g4@PAGEOFF
	bl	_printf
	adrp	x9, ___tuzo_sel_alloc.0@PAGE
	adrp	x8, ___tuzo_sel_alloc.0@PAGE
	add	x8, x8, ___tuzo_sel_alloc.0@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_alloc.0@PAGEOFF]
	ldr	w8, [x8, #8]
	str	xzr, [sp, #160]
	str	xzr, [sp, #168]
	str	x9, [sp, #160]
	str	w8, [sp, #168]
	ldr	x1, [sp, #160]
	ldr	x2, [sp, #168]
	adrp	x0, _TUZO_CLASS_$_FlappyEngine@PAGE
	add	x0, x0, _TUZO_CLASS_$_FlappyEngine@PAGEOFF
	bl	_CL_NPObject$CM_alloc$A_0
	str	x0, [sp, #56]                   ; 8-byte Spill
	cbz	x0, LBB19_2
	b	LBB19_1
LBB19_1:                                ; %bb1
	ldr	x0, [sp, #56]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_initWithWidth_height_.1@PAGE
	adrp	x8, ___tuzo_sel_initWithWidth_height_.1@PAGE
	add	x8, x8, ___tuzo_sel_initWithWidth_height_.1@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_initWithWidth_height_.1@PAGEOFF]
	ldr	w9, [x8, #8]
	mov	w3, #32                         ; =0x20
	mov	w4, #16                         ; =0x10
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2696]
	str	xzr, [sp, #144]
	str	xzr, [sp, #152]
	str	x10, [sp, #144]
	str	w9, [sp, #152]
	ldr	x1, [sp, #144]
	ldr	x2, [sp, #152]
	blr	x8
	str	x0, [sp, #240]
	b	LBB19_3
LBB19_2:                                ; %bb2
	mov	x8, #0                          ; =0x0
	str	xzr, [sp, #240]
	b	LBB19_3
LBB19_3:                                ; %bb3
	ldr	x8, [sp, #240]
	str	x8, [sp, #248]
	mov	w8, #100                        ; =0x64
	str	w8, [sp, #236]
	ldr	w9, [sp, #236]
	add	x8, sp, #184
	adrp	x10, __NSConcreteStackBlock@GOTPAGE
	ldr	x10, [x10, __NSConcreteStackBlock@GOTPAGEOFF]
	str	x10, [sp, #184]
	str	wzr, [sp, #192]
	str	wzr, [sp, #196]
	adrp	x10, ___tuzo_block_invoke_0@PAGE
	add	x10, x10, ___tuzo_block_invoke_0@PAGEOFF
	str	x10, [sp, #200]
	adrp	x10, ___tuzo_block_descriptor_0@PAGE
	add	x10, x10, ___tuzo_block_descriptor_0@PAGEOFF
	str	x10, [sp, #208]
	str	w9, [sp, #216]
	str	x8, [sp, #224]
	b	LBB19_4
LBB19_4:                                ; %bb4
                                        ; =>This Inner Loop Header: Depth=1
	ldr	x8, [sp, #248]
	str	x8, [sp, #40]                   ; 8-byte Spill
	cbz	x8, LBB19_23
	b	LBB19_22
LBB19_5:                                ; %bb5
                                        ;   in Loop: Header=BB19_4 Depth=1
	ldr	x8, [sp, #248]
	str	x8, [sp, #32]                   ; 8-byte Spill
	cbz	x8, LBB19_8
	b	LBB19_7
LBB19_6:                                ; %bb7
	bl	_disableRawMode
	adrp	x0, l_.g20@PAGE
	add	x0, x0, l_.g20@PAGEOFF
	bl	_printf
	adrp	x0, l_.g21@PAGE
	add	x0, x0, l_.g21@PAGEOFF
	bl	_printf
	adrp	x0, l_.g22@PAGE
	add	x0, x0, l_.g22@PAGEOFF
	str	x0, [sp, #24]                   ; 8-byte Spill
	bl	_printf
	adrp	x0, l_.g23@PAGE
	add	x0, x0, l_.g23@PAGEOFF
	bl	_printf
	ldr	x0, [sp, #24]                   ; 8-byte Reload
	bl	_printf
	ldr	x8, [sp, #248]
	subs	x8, x8, #0
	cset	w8, eq
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB19_25
	b	LBB19_26
LBB19_7:                                ; %bb8
                                        ;   in Loop: Header=BB19_4 Depth=1
	ldr	x0, [sp, #32]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_renderWithScoreBlock_.2@PAGE
	adrp	x8, ___tuzo_sel_renderWithScoreBlock_.2@PAGE
	add	x8, x8, ___tuzo_sel_renderWithScoreBlock_.2@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_renderWithScoreBlock_.2@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x3, [sp, #224]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2720]
	str	xzr, [sp, #128]
	str	xzr, [sp, #136]
	str	x10, [sp, #128]
	str	w9, [sp, #136]
	ldr	x1, [sp, #128]
	ldr	x2, [sp, #136]
	blr	x8
	b	LBB19_9
LBB19_8:                                ; %bb9
                                        ;   in Loop: Header=BB19_4 Depth=1
	b	LBB19_9
LBB19_9:                                ; %bb10
                                        ;   in Loop: Header=BB19_4 Depth=1
	bl	_kbhit
	cbnz	w0, LBB19_10
	b	LBB19_11
LBB19_10:                               ; %bb11
                                        ;   in Loop: Header=BB19_4 Depth=1
	mov	w0, #0                          ; =0x0
	mov	w8, #1                          ; =0x1
	mov	x2, x8
	add	x1, sp, #182
	bl	_read
	subs	x8, x0, #1
	b.eq	LBB19_12
	b	LBB19_13
LBB19_11:                               ; %bb12
                                        ;   in Loop: Header=BB19_4 Depth=1
	b	LBB19_18
LBB19_12:                               ; %bb13
                                        ;   in Loop: Header=BB19_4 Depth=1
	ldr	x8, [sp, #248]
	str	x8, [sp, #16]                   ; 8-byte Spill
	cbz	x8, LBB19_15
	b	LBB19_14
LBB19_13:                               ; %bb14
                                        ;   in Loop: Header=BB19_4 Depth=1
	b	LBB19_17
LBB19_14:                               ; %bb15
                                        ;   in Loop: Header=BB19_4 Depth=1
	ldr	x0, [sp, #16]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_processInfut_.3@PAGE
	adrp	x8, ___tuzo_sel_processInfut_.3@PAGE
	add	x8, x8, ___tuzo_sel_processInfut_.3@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_processInfut_.3@PAGEOFF]
	ldr	w9, [x8, #8]
	ldrb	w3, [sp, #182]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2712]
	str	xzr, [sp, #112]
	str	xzr, [sp, #120]
	str	x10, [sp, #112]
	str	w9, [sp, #120]
	ldr	x1, [sp, #112]
	ldr	x2, [sp, #120]
	blr	x8
	b	LBB19_16
LBB19_15:                               ; %bb16
                                        ;   in Loop: Header=BB19_4 Depth=1
	b	LBB19_16
LBB19_16:                               ; %bb17
                                        ;   in Loop: Header=BB19_4 Depth=1
	b	LBB19_17
LBB19_17:                               ; %bb18
                                        ;   in Loop: Header=BB19_4 Depth=1
	b	LBB19_18
LBB19_18:                               ; %bb19
                                        ;   in Loop: Header=BB19_4 Depth=1
	ldr	x8, [sp, #248]
	str	x8, [sp, #8]                    ; 8-byte Spill
	cbz	x8, LBB19_20
	b	LBB19_19
LBB19_19:                               ; %bb20
                                        ;   in Loop: Header=BB19_4 Depth=1
	ldr	x0, [sp, #8]                    ; 8-byte Reload
	adrp	x9, ___tuzo_sel_update.4@PAGE
	adrp	x8, ___tuzo_sel_update.4@PAGE
	add	x8, x8, ___tuzo_sel_update.4@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_update.4@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2736]
	str	xzr, [sp, #96]
	str	xzr, [sp, #104]
	str	x10, [sp, #96]
	str	w9, [sp, #104]
	ldr	x1, [sp, #96]
	ldr	x2, [sp, #104]
	blr	x8
	b	LBB19_21
LBB19_20:                               ; %bb21
                                        ;   in Loop: Header=BB19_4 Depth=1
	b	LBB19_21
LBB19_21:                               ; %bb22
                                        ;   in Loop: Header=BB19_4 Depth=1
	b	LBB19_4
LBB19_22:                               ; %bb23
                                        ;   in Loop: Header=BB19_4 Depth=1
	ldr	x0, [sp, #40]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_gameOver.5@PAGE
	adrp	x8, ___tuzo_sel_gameOver.5@PAGE
	add	x8, x8, ___tuzo_sel_gameOver.5@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_gameOver.5@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2672]
	str	xzr, [sp, #80]
	str	xzr, [sp, #88]
	str	x10, [sp, #80]
	str	w9, [sp, #88]
	ldr	x1, [sp, #80]
	ldr	x2, [sp, #88]
	blr	x8
	and	w8, w0, #0x1
	and	w8, w8, #0x1
	strb	w8, [sp, #183]
	b	LBB19_24
LBB19_23:                               ; %bb24
                                        ;   in Loop: Header=BB19_4 Depth=1
	mov	w8, #0                          ; =0x0
	and	w8, w8, #0x1
	and	w8, w8, #0x1
	strb	w8, [sp, #183]
	b	LBB19_24
LBB19_24:                               ; %bb25
                                        ;   in Loop: Header=BB19_4 Depth=1
	ldrb	w8, [sp, #183]
	and	w8, w8, #0x1
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB19_5
	b	LBB19_6
LBB19_25:                               ; %bb26
	ldr	x8, [sp, #248]
	str	x8, [sp]                        ; 8-byte Spill
	cbz	x8, LBB19_28
	b	LBB19_27
LBB19_26:                               ; %bb27
	b	LBB19_30
LBB19_27:                               ; %bb28
	ldr	x0, [sp]                        ; 8-byte Reload
	adrp	x9, ___tuzo_sel_release.6@PAGE
	adrp	x8, ___tuzo_sel_release.6@PAGE
	add	x8, x8, ___tuzo_sel_release.6@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_release.6@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #1856]
	str	xzr, [sp, #64]
	str	xzr, [sp, #72]
	str	x10, [sp, #64]
	str	w9, [sp, #72]
	ldr	x1, [sp, #64]
	ldr	x2, [sp, #72]
	blr	x8
	b	LBB19_29
LBB19_28:                               ; %bb29
	b	LBB19_29
LBB19_29:                               ; %bb30
	b	LBB19_30
LBB19_30:                               ; %bb31
	ldr	x0, [sp, #248]
	bl	_tuzo_release
	ldr	x0, [sp, #48]                   ; 8-byte Reload
	bl	_tuzo_autoreleasepool_pop
	mov	w0, #0                          ; =0x0
	ldp	x29, x30, [sp, #272]            ; 16-byte Folded Reload
	ldp	x28, x27, [sp, #256]            ; 16-byte Folded Reload
	add	sp, sp, #288
	ret
	.cfi_endproc
                                        ; -- End function
	.p2align	2                               ; -- Begin function __tuzo_header_inline.__darwin_fd_set
___tuzo_header_inline.__darwin_fd_set:  ; @__tuzo_header_inline.__darwin_fd_set
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	stp	x29, x30, [sp, #16]             ; 16-byte Folded Spill
	.cfi_def_cfa_offset 32
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	str	w0, [sp, #4]                    ; 4-byte Spill
	str	x1, [sp, #8]                    ; 8-byte Spill
	bl	___tuzo_header_inline.__darwin_check_fd_set
	cbnz	w0, LBB20_1
	b	LBB20_2
LBB20_1:                                ; %bb1
	ldr	x9, [sp, #8]                    ; 8-byte Reload
	ldr	w14, [sp, #4]                   ; 4-byte Reload
                                        ; implicit-def: $x8
	mov	x8, x14
	sxtw	x8, w8
	mov	w10, #4                         ; =0x4
	mov	x13, x10
	lsl	x10, x13, #3
	udiv	x8, x8, x10
	mov	x10, x8
                                        ; kill: def $w8 killed $w8 killed $x8
	ldr	w8, [x9, w8, sxtw #2]
	mov	w11, #1                         ; =0x1
                                        ; kill: def $x11 killed $w11
                                        ; implicit-def: $x12
	mov	x12, x14
	sxtw	x12, w12
	lsl	x14, x13, #3
	udiv	x13, x12, x14
	mul	x13, x13, x14
	subs	x12, x12, x13
	lsl	x11, x11, x12
                                        ; kill: def $w11 killed $w11 killed $x11
	orr	w8, w8, w11
	str	w8, [x9, w10, sxtw #2]
	b	LBB20_3
LBB20_2:                                ; %bb2
	b	LBB20_3
LBB20_3:                                ; %bb3
	ldp	x29, x30, [sp, #16]             ; 16-byte Folded Reload
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.p2align	2                               ; -- Begin function __tuzo_header_inline.__darwin_check_fd_set
___tuzo_header_inline.__darwin_check_fd_set: ; @__tuzo_header_inline.__darwin_check_fd_set
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	stp	x29, x30, [sp, #16]             ; 16-byte Folded Spill
	.cfi_def_cfa_offset 32
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	str	w0, [sp, #4]                    ; 4-byte Spill
	str	x1, [sp, #8]                    ; 8-byte Spill
	adrp	x8, ___darwin_check_fd_set_overflow@GOTPAGE
	ldr	x8, [x8, ___darwin_check_fd_set_overflow@GOTPAGEOFF]
	mov	w9, #0                          ; =0x0
	subs	x8, x8, #0
	cset	w8, eq
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB21_1
	b	LBB21_2
LBB21_1:                                ; %bb1
	ldr	x1, [sp, #8]                    ; 8-byte Reload
	ldr	w0, [sp, #4]                    ; 4-byte Reload
	mov	w2, #0                          ; =0x0
	bl	___darwin_check_fd_set_overflow
	ldp	x29, x30, [sp, #16]             ; 16-byte Folded Reload
	add	sp, sp, #32
	ret
LBB21_2:                                ; %bb2
	mov	w0, #1                          ; =0x1
	ldp	x29, x30, [sp, #16]             ; 16-byte Folded Reload
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.p2align	2                               ; -- Begin function __tuzo_block_invoke_0
___tuzo_block_invoke_0:                 ; @__tuzo_block_invoke_0
	.cfi_startproc
; %bb.0:                                ; %bb0
	ldr	w8, [x0, #32]
	mul	w0, w1, w8
	ret
	.cfi_endproc
                                        ; -- End function
.zerofill __DATA,__bss,_orig_termios,72,4 ; @orig_termios
	.section	__TEXT,__cstring,cstring_literals
l_.g1:                                  ; @.g1
	.asciz	"\033[?25h"

l_.g3:                                  ; @.g3
	.asciz	"\033[?25l"

l_.g4:                                  ; @.g4
	.asciz	"\033[2J\033[H"

	.section	__DATA,__data
	.globl	_TUZO_CLASS_$_FlappyEngine      ; @"TUZO_CLASS_$_FlappyEngine"
	.p2align	4, 0x0
_TUZO_CLASS_$_FlappyEngine:
	.quad	l_.g62
	.quad	_TUZO_CLASS_$_NPObject
	.quad	48                              ; 0x30
	.quad	_TUZO_VTABLE_$_FlappyEngine
	.quad	0
	.quad	0
	.long	0                               ; 0x0
	.space	4
	.quad	_CL_FlappyEngine$IM_dealloc$A_0
	.quad	0
	.quad	0

	.section	__TEXT,__cstring,cstring_literals
l_.g6:                                  ; @.g6
	.asciz	"alloc"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_alloc.0
___tuzo_sel_alloc.0:
	.quad	l_.g6
	.long	3132209942                      ; 0xbab1bb16
	.space	4

	.section	__TEXT,__cstring,cstring_literals
	.p2align	4, 0x0                          ; @.g8
l_.g8:
	.asciz	"initWithWidth:height:"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_initWithWidth_height_.1
___tuzo_sel_initWithWidth_height_.1:
	.quad	l_.g8
	.long	3823686856                      ; 0xe3e8d4c8
	.space	4

	.p2align	3, 0x0                          ; @__tuzo_block_descriptor_0
___tuzo_block_descriptor_0:
	.quad	0                               ; 0x0
	.quad	36                              ; 0x24

	.section	__TEXT,__cstring,cstring_literals
	.p2align	4, 0x0                          ; @.g12
l_.g12:
	.asciz	"renderWithScoreBlock:"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_renderWithScoreBlock_.2
___tuzo_sel_renderWithScoreBlock_.2:
	.quad	l_.g12
	.long	2955121372                      ; 0xb02392dc
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g14:                                 ; @.g14
	.asciz	"processInfut:"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_processInfut_.3
___tuzo_sel_processInfut_.3:
	.quad	l_.g14
	.long	2294004734                      ; 0x88bbbbfe
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g16:                                 ; @.g16
	.asciz	"update"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_update.4
___tuzo_sel_update.4:
	.quad	l_.g16
	.long	672109684                       ; 0x280f9474
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g18:                                 ; @.g18
	.asciz	"gameOver"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_gameOver.5
___tuzo_sel_gameOver.5:
	.quad	l_.g18
	.long	2424805181                      ; 0x9087973d
	.space	4

	.section	__TEXT,__cstring,cstring_literals
	.p2align	4, 0x0                          ; @.g20
l_.g20:
	.asciz	"\n===================================================\n"

	.p2align	4, 0x0                          ; @.g21
l_.g21:
	.asciz	"                    GAME OVER                      \n"

	.p2align	4, 0x0                          ; @.g22
l_.g22:
	.asciz	"===================================================\n"

	.p2align	4, 0x0                          ; @.g23
l_.g23:
	.asciz	" \360\237\222\200 \346\217\220\347\244\272\357\274\232\345\260\217\351\270\237\345\256\214\347\276\216\345\235\240\346\257\201\357\274\214\344\275\206\347\274\226\350\257\221\345\231\250\347\261\273\345\236\213\345\222\214 ARC \351\223\276\350\267\257\350\277\220\350\241\214\346\236\201\345\272\246\345\256\214\347\276\216\357\274\201\n"

l_.g24:                                 ; @.g24
	.asciz	"release"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_release.6
___tuzo_sel_release.6:
	.quad	l_.g24
	.long	272019070                       ; 0x1036ae7e
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g26:                                 ; @.g26
	.asciz	"init"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_init.7
___tuzo_sel_init.7:
	.quad	l_.g26
	.long	380752755                       ; 0x16b1d373
	.space	4

	.globl	_TUZO_CLASS_$_Bird              ; @"TUZO_CLASS_$_Bird"
	.p2align	4, 0x0
_TUZO_CLASS_$_Bird:
	.quad	l_.g57
	.quad	_TUZO_CLASS_$_NPObject
	.quad	16                              ; 0x10
	.quad	_TUZO_VTABLE_$_Bird
	.quad	0
	.quad	0
	.long	0                               ; 0x0
	.space	4
	.quad	_CL_NPObject$IM_dealloc$A_0
	.quad	0
	.quad	0

	.globl	_TUZO_CLASS_$_Pipe              ; @"TUZO_CLASS_$_Pipe"
	.p2align	4, 0x0
_TUZO_CLASS_$_Pipe:
	.quad	l_.g60
	.quad	_TUZO_CLASS_$_NPObject
	.quad	24                              ; 0x18
	.quad	_TUZO_VTABLE_$_Pipe
	.quad	0
	.quad	0
	.long	0                               ; 0x0
	.space	4
	.quad	_CL_NPObject$IM_dealloc$A_0
	.quad	0
	.quad	0

	.section	__TEXT,__cstring,cstring_literals
	.p2align	4, 0x0                          ; @.g30
l_.g30:
	.asciz	"resetWithWidth:height:"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_resetWithWidth_height_.8
___tuzo_sel_resetWithWidth_height_.8:
	.quad	l_.g30
	.long	2030000841                      ; 0x78ff5ac9
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g32:                                 ; @.g32
	.asciz	"flap"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_flap.9
___tuzo_sel_flap.9:
	.quad	l_.g32
	.long	3404381518                      ; 0xcaeabd4e
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g34:                                 ; @.g34
	.asciz	"fall"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_fall.10
___tuzo_sel_fall.10:
	.quad	l_.g34
	.long	4166649696                      ; 0xf85a0760
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g36:                                 ; @.g36
	.asciz	"moveLeft"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_moveLeft.11
___tuzo_sel_moveLeft.11:
	.quad	l_.g36
	.long	2199124917                      ; 0x8313fbb5
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g38:                                 ; @.g38
	.asciz	"y"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_y.12
___tuzo_sel_y.12:
	.quad	l_.g38
	.long	4228665076                      ; 0xfc0c4ef4
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g40:                                 ; @.g40
	.asciz	"x"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_x.13
___tuzo_sel_x.13:
	.quad	l_.g40
	.long	4245442695                      ; 0xfd0c5087
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g42:                                 ; @.g42
	.asciz	"gapY"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_gapY.14
___tuzo_sel_gapY.14:
	.quad	l_.g42
	.long	308928290                       ; 0x1269df22
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g44:                                 ; @.g44
	.asciz	"gapHeight"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_gapHeight.15
___tuzo_sel_gapHeight.15:
	.quad	l_.g44
	.long	2915129392                      ; 0xadc15830
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g46:                                 ; @.g46
	.asciz	"\033[H"

	.p2align	4, 0x0                          ; @.g47
l_.g47:
	.asciz	"         \360\237\225\212\357\270\217  MICRIT \347\273\210\347\253\257\347\254\250\351\270\237\345\205\210\351\243\236 (Flappy Bird)      \n"

l_.g48:                                 ; @.g48
	.asciz	"#"

l_.g49:                                 ; @.g49
	.asciz	">"

l_.g50:                                 ; @.g50
	.asciz	"X"

l_.g51:                                 ; @.g51
	.asciz	" "

l_.g52:                                 ; @.g52
	.asciz	"\n"

	.p2align	4, 0x0                          ; @.g53
l_.g53:
	.asciz	" [CURRENT SCORE]: %d pts | (SPACE to Flap, Q to Quit) \n"

l_.g54:                                 ; @.g54
	.asciz	"dealloc"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_dealloc.16
___tuzo_sel_dealloc.16:
	.quad	l_.g54
	.long	3650264755                      ; 0xd9929eb3
	.space	4

	.globl	_TUZO_VTABLE_$_Bird             ; @"TUZO_VTABLE_$_Bird"
	.p2align	4, 0x0
_TUZO_VTABLE_$_Bird:
	.quad	0                               ; 0x0
	.quad	0                               ; 0x0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_NPObject$IM_dealloc$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_tuzo_root$IM_description$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_Bird$IM_init$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_tuzo_root$IM_isEqual$A_1
	.quad	0
	.quad	0
	.quad	_CL_tuzo_root$IM_isKindOfClass$A_1
	.quad	_CL_tuzo_root$IM_isKindOf$A_1
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_NPObject$IM_release$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_NPObject$IM_retain$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_Bird$IM_fall$A_0
	.quad	_CL_Bird$IM_flap$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_Bird$IM_y$A_0

	.section	__TEXT,__cstring,cstring_literals
l_.g57:                                 ; @.g57
	.asciz	"Bird"

	.section	__DATA,__data
	.globl	_TUZO_VTABLE_$_Pipe             ; @"TUZO_VTABLE_$_Pipe"
	.p2align	4, 0x0
_TUZO_VTABLE_$_Pipe:
	.quad	0                               ; 0x0
	.quad	0                               ; 0x0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_NPObject$IM_dealloc$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_tuzo_root$IM_description$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_Pipe$IM_init$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_tuzo_root$IM_isEqual$A_1
	.quad	0
	.quad	0
	.quad	_CL_tuzo_root$IM_isKindOfClass$A_1
	.quad	_CL_tuzo_root$IM_isKindOf$A_1
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_NPObject$IM_release$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_NPObject$IM_retain$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_Pipe$IM_gapHeight$A_0
	.quad	_CL_Pipe$IM_gapY$A_0
	.quad	0
	.quad	_CL_Pipe$IM_moveLeft$A_0
	.quad	0
	.quad	0
	.quad	_CL_Pipe$IM_resetWithWidth$A_2$A_height
	.quad	0
	.quad	_CL_Pipe$IM_x$A_0
	.quad	0

	.section	__TEXT,__cstring,cstring_literals
l_.g60:                                 ; @.g60
	.asciz	"Pipe"

	.section	__DATA,__data
	.globl	_TUZO_VTABLE_$_FlappyEngine     ; @"TUZO_VTABLE_$_FlappyEngine"
	.p2align	4, 0x0
_TUZO_VTABLE_$_FlappyEngine:
	.quad	0                               ; 0x0
	.quad	0                               ; 0x0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_FlappyEngine$IM_dealloc$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_tuzo_root$IM_description$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_NPObject$IM_init$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_tuzo_root$IM_isEqual$A_1
	.quad	0
	.quad	0
	.quad	_CL_tuzo_root$IM_isKindOfClass$A_1
	.quad	_CL_tuzo_root$IM_isKindOf$A_1
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_NPObject$IM_release$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_NPObject$IM_retain$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_FlappyEngine$IM_gameOver$A_0
	.quad	0
	.quad	0
	.quad	_CL_FlappyEngine$IM_initWithWidth$A_2$A_height
	.quad	0
	.quad	_CL_FlappyEngine$IM_processInfut$A_1
	.quad	_CL_FlappyEngine$IM_renderWithScoreBlock$A_1
	.quad	0
	.quad	_CL_FlappyEngine$IM_update$A_0
	.quad	0
	.quad	0

	.section	__TEXT,__cstring,cstring_literals
l_.g62:                                 ; @.g62
	.asciz	"FlappyEngine"

.subsections_via_symbols

	.build_version macos, 27, 2
	.section	__TEXT,__text,regular,pure_instructions
	.globl	_CL_NPDataNode$IM_initWithKey$A_2$A_value ; -- Begin function CL_NPDataNode$IM_initWithKey$A_2$A_value
	.weak_definition	_CL_NPDataNode$IM_initWithKey$A_2$A_value
	.p2align	2
_CL_NPDataNode$IM_initWithKey$A_2$A_value: ; @"CL_NPDataNode$IM_initWithKey$A_2$A_value"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #80
	stp	x29, x30, [sp, #64]             ; 16-byte Folded Spill
	.cfi_def_cfa_offset 80
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	str	x3, [sp, #8]                    ; 8-byte Spill
	str	x4, [sp, #16]                   ; 8-byte Spill
	str	x1, [sp, #40]
	str	x2, [sp, #48]
	str	x0, [sp, #56]
	ldr	x0, [sp, #56]
	adrp	x9, ___tuzo_sel_init@PAGE
	adrp	x8, ___tuzo_sel_init@PAGE
	add	x8, x8, ___tuzo_sel_init@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_init@PAGEOFF]
	ldr	w8, [x8, #8]
	str	xzr, [sp, #24]
	str	xzr, [sp, #32]
	str	x9, [sp, #24]
	str	w8, [sp, #32]
	ldr	x1, [sp, #24]
	ldr	x2, [sp, #32]
	bl	_CL_NPObject$IM_init$A_0
	str	x0, [sp, #56]
	ldr	x8, [sp, #56]
	subs	x8, x8, #0
	cset	w8, eq
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB0_1
	b	LBB0_2
LBB0_1:                                 ; %bb1
	ldr	x8, [sp, #16]                   ; 8-byte Reload
	ldr	x9, [sp, #8]                    ; 8-byte Reload
	ldr	x10, [sp, #56]
	str	x9, [x10, #16]
	ldr	x9, [sp, #56]
	str	x8, [x9, #24]
	ldr	x8, [sp, #56]
	mov	x9, #0                          ; =0x0
	str	xzr, [x8, #32]
	b	LBB0_3
LBB0_2:                                 ; %bb2
	b	LBB0_3
LBB0_3:                                 ; %bb3
	ldr	x0, [sp, #56]
	ldp	x29, x30, [sp, #64]             ; 16-byte Folded Reload
	add	sp, sp, #80
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPDataNode$IM_dealloc$A_0    ; -- Begin function CL_NPDataNode$IM_dealloc$A_0
	.weak_definition	_CL_NPDataNode$IM_dealloc$A_0
	.p2align	2
_CL_NPDataNode$IM_dealloc$A_0:           ; @"CL_NPDataNode$IM_dealloc$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #80
	stp	x29, x30, [sp, #64]             ; 16-byte Folded Spill
	.cfi_def_cfa_offset 80
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	str	x1, [sp, #40]
	str	x2, [sp, #48]
	str	x0, [sp, #56]
	ldr	x8, [sp, #56]
	ldr	x8, [x8, #32]
	subs	x8, x8, #0
	cset	w8, eq
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB1_1
	b	LBB1_2
LBB1_1:                                 ; %bb1
	ldr	x8, [sp, #56]
	ldr	x8, [x8, #32]
	str	x8, [sp]                        ; 8-byte Spill
	cbz	x8, LBB1_4
	b	LBB1_3
LBB1_2:                                 ; %bb2
	b	LBB1_6
LBB1_3:                                 ; %bb3
	ldr	x0, [sp]                        ; 8-byte Reload
	adrp	x9, ___tuzo_sel_release@PAGE
	adrp	x8, ___tuzo_sel_release@PAGE
	add	x8, x8, ___tuzo_sel_release@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_release@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #1856]
	str	xzr, [sp, #24]
	str	xzr, [sp, #32]
	str	x10, [sp, #24]
	str	w9, [sp, #32]
	ldr	x1, [sp, #24]
	ldr	x2, [sp, #32]
	blr	x8
	b	LBB1_5
LBB1_4:                                 ; %bb4
	b	LBB1_5
LBB1_5:                                 ; %bb5
	b	LBB1_6
LBB1_6:                                 ; %bb6
	ldr	x0, [sp, #56]
	adrp	x9, ___tuzo_sel_dealloc@PAGE
	adrp	x8, ___tuzo_sel_dealloc@PAGE
	add	x8, x8, ___tuzo_sel_dealloc@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_dealloc@PAGEOFF]
	ldr	w8, [x8, #8]
	str	xzr, [sp, #8]
	str	xzr, [sp, #16]
	str	x9, [sp, #8]
	str	w8, [sp, #16]
	ldr	x1, [sp, #8]
	ldr	x2, [sp, #16]
	bl	_CL_NPObject$IM_dealloc$A_0
	ldp	x29, x30, [sp, #64]             ; 16-byte Folded Reload
	add	sp, sp, #80
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPDataNode$IM_key$A_0        ; -- Begin function CL_NPDataNode$IM_key$A_0
	.weak_definition	_CL_NPDataNode$IM_key$A_0
	.p2align	2
_CL_NPDataNode$IM_key$A_0:               ; @"CL_NPDataNode$IM_key$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x8, [sp, #24]
	ldr	x0, [x8, #16]
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPDataNode$IM_setKey$A_1     ; -- Begin function CL_NPDataNode$IM_setKey$A_1
	.weak_definition	_CL_NPDataNode$IM_setKey$A_1
	.p2align	2
_CL_NPDataNode$IM_setKey$A_1:            ; @"CL_NPDataNode$IM_setKey$A_1"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x8, [sp, #24]
	str	x3, [x8, #16]
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPDataNode$IM_value$A_0      ; -- Begin function CL_NPDataNode$IM_value$A_0
	.weak_definition	_CL_NPDataNode$IM_value$A_0
	.p2align	2
_CL_NPDataNode$IM_value$A_0:             ; @"CL_NPDataNode$IM_value$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x8, [sp, #24]
	ldr	x0, [x8, #24]
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPDataNode$IM_setValue$A_1   ; -- Begin function CL_NPDataNode$IM_setValue$A_1
	.weak_definition	_CL_NPDataNode$IM_setValue$A_1
	.p2align	2
_CL_NPDataNode$IM_setValue$A_1:          ; @"CL_NPDataNode$IM_setValue$A_1"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x8, [sp, #24]
	str	x3, [x8, #24]
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPDataNode$IM_nextNode$A_0   ; -- Begin function CL_NPDataNode$IM_nextNode$A_0
	.weak_definition	_CL_NPDataNode$IM_nextNode$A_0
	.p2align	2
_CL_NPDataNode$IM_nextNode$A_0:          ; @"CL_NPDataNode$IM_nextNode$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x8, [sp, #24]
	ldr	x0, [x8, #32]
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPDataNode$IM_setNextNode$A_1 ; -- Begin function CL_NPDataNode$IM_setNextNode$A_1
	.weak_definition	_CL_NPDataNode$IM_setNextNode$A_1
	.p2align	2
_CL_NPDataNode$IM_setNextNode$A_1:       ; @"CL_NPDataNode$IM_setNextNode$A_1"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x8, [sp, #24]
	str	x3, [x8, #32]
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPDataContainer$IM_initWithCapacity$A_1 ; -- Begin function CL_NPDataContainer$IM_initWithCapacity$A_1
	.weak_definition	_CL_NPDataContainer$IM_initWithCapacity$A_1
	.p2align	2
_CL_NPDataContainer$IM_initWithCapacity$A_1: ; @"CL_NPDataContainer$IM_initWithCapacity$A_1"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #64
	stp	x29, x30, [sp, #48]             ; 16-byte Folded Spill
	.cfi_def_cfa_offset 64
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	str	w3, [sp, #4]                    ; 4-byte Spill
	str	x1, [sp, #24]
	str	x2, [sp, #32]
	str	x0, [sp, #40]
	ldr	x0, [sp, #40]
	adrp	x9, ___tuzo_sel_init@PAGE
	adrp	x8, ___tuzo_sel_init@PAGE
	add	x8, x8, ___tuzo_sel_init@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_init@PAGEOFF]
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
	b.eq	LBB8_1
	b	LBB8_2
LBB8_1:                                 ; %bb1
	ldr	w8, [sp, #4]                    ; 4-byte Reload
	ldr	x9, [sp, #40]
	str	w8, [x9, #28]
	ldr	x8, [sp, #40]
	str	wzr, [x8, #24]
	ldr	x8, [sp, #40]
	mov	x9, #0                          ; =0x0
	mov	x10, x9
	str	xzr, [x8, #16]
	ldr	x8, [sp, #40]
	str	xzr, [x8, #32]
	b	LBB8_3
LBB8_2:                                 ; %bb2
	b	LBB8_3
LBB8_3:                                 ; %bb3
	ldr	x0, [sp, #40]
	ldp	x29, x30, [sp, #48]             ; 16-byte Folded Reload
	add	sp, sp, #64
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPDataContainer$IM_setObject$A_2$A_forKey ; -- Begin function CL_NPDataContainer$IM_setObject$A_2$A_forKey
	.weak_definition	_CL_NPDataContainer$IM_setObject$A_2$A_forKey
	.p2align	2
_CL_NPDataContainer$IM_setObject$A_2$A_forKey: ; @"CL_NPDataContainer$IM_setObject$A_2$A_forKey"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #208
	stp	x29, x30, [sp, #192]            ; 16-byte Folded Spill
	.cfi_def_cfa_offset 208
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	str	x3, [sp, #56]                   ; 8-byte Spill
	str	x4, [sp, #64]                   ; 8-byte Spill
	str	x1, [sp, #152]
	str	x2, [sp, #160]
	str	x0, [sp, #184]
	ldr	x8, [sp, #184]
	ldr	w8, [x8, #24]
	ldr	x9, [sp, #184]
	ldr	w9, [x9, #28]
	subs	w8, w8, w9
	cset	w8, lt
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB9_1
	b	LBB9_2
LBB9_1:                                 ; %bb1
	ldr	x8, [sp, #184]
	ldr	x8, [x8, #32]
	subs	x8, x8, #0
	cset	w8, eq
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB9_3
	b	LBB9_4
LBB9_2:                                 ; %bb2
	b	LBB9_9
LBB9_3:                                 ; %bb3
	ldr	x8, [sp, #184]
	ldr	x8, [x8, #32]
	str	x8, [sp, #48]                   ; 8-byte Spill
	cbz	x8, LBB9_6
	b	LBB9_5
LBB9_4:                                 ; %bb4
	b	LBB9_8
LBB9_5:                                 ; %bb5
	ldr	x0, [sp, #48]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_collectionDidReachCapacity_@PAGE
	adrp	x8, ___tuzo_sel_collectionDidReachCapacity_@PAGE
	add	x8, x8, ___tuzo_sel_collectionDidReachCapacity_@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_collectionDidReachCapacity_@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x3, [sp, #184]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2656]
	str	xzr, [sp, #136]
	str	xzr, [sp, #144]
	str	x10, [sp, #136]
	str	w9, [sp, #144]
	ldr	x1, [sp, #136]
	ldr	x2, [sp, #144]
	blr	x8
	b	LBB9_7
LBB9_6:                                 ; %bb6
	b	LBB9_7
LBB9_7:                                 ; %bb7
	b	LBB9_8
LBB9_8:                                 ; %bb8
	mov	w8, #0                          ; =0x0
	and	w0, w8, #0x1
	ldp	x29, x30, [sp, #192]            ; 16-byte Folded Reload
	add	sp, sp, #208
	ret
LBB9_9:                                 ; %bb9
	adrp	x9, ___tuzo_sel_alloc@PAGE
	adrp	x8, ___tuzo_sel_alloc@PAGE
	add	x8, x8, ___tuzo_sel_alloc@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_alloc@PAGEOFF]
	ldr	w8, [x8, #8]
	mov	x10, #0                         ; =0x0
	str	x10, [sp, #24]                  ; 8-byte Spill
	str	xzr, [sp, #120]
	str	xzr, [sp, #128]
	str	x9, [sp, #120]
	str	w8, [sp, #128]
	ldr	x1, [sp, #120]
	ldr	x2, [sp, #128]
	adrp	x0, _TUZO_CLASS_$_NPDataNode@PAGE
	add	x0, x0, _TUZO_CLASS_$_NPDataNode@PAGEOFF
	bl	_CL_NPObject$CM_alloc$A_0
	ldr	x1, [sp, #24]                   ; 8-byte Reload
	str	x0, [sp, #32]                   ; 8-byte Spill
	str	x1, [sp, #40]                   ; 8-byte Spill
	cbz	x0, LBB9_11
	b	LBB9_10
LBB9_10:                                ; %bb10
	ldr	x4, [sp, #56]                   ; 8-byte Reload
	ldr	x3, [sp, #64]                   ; 8-byte Reload
	ldr	x0, [sp, #32]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_initWithKey_value_@PAGE
	adrp	x8, ___tuzo_sel_initWithKey_value_@PAGE
	add	x8, x8, ___tuzo_sel_initWithKey_value_@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_initWithKey_value_@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2680]
	str	xzr, [sp, #104]
	str	xzr, [sp, #112]
	str	x10, [sp, #104]
	str	w9, [sp, #112]
	ldr	x1, [sp, #104]
	ldr	x2, [sp, #112]
	blr	x8
	str	x0, [sp, #168]
	b	LBB9_12
LBB9_11:                                ; %bb11
	ldr	x8, [sp, #40]                   ; 8-byte Reload
	str	xzr, [sp, #168]
	b	LBB9_12
LBB9_12:                                ; %bb12
	ldr	x8, [sp, #168]
	str	x8, [sp, #176]
	ldr	x8, [sp, #184]
	ldr	x8, [x8, #16]
	subs	x8, x8, #0
	cset	w8, eq
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB9_13
	b	LBB9_14
LBB9_13:                                ; %bb13
	ldr	x8, [sp, #176]
	str	x8, [sp, #16]                   ; 8-byte Spill
	cbz	x8, LBB9_16
	b	LBB9_15
LBB9_14:                                ; %bb14
	b	LBB9_18
LBB9_15:                                ; %bb15
	ldr	x0, [sp, #16]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_setNextNode_@PAGE
	adrp	x8, ___tuzo_sel_setNextNode_@PAGE
	add	x8, x8, ___tuzo_sel_setNextNode_@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_setNextNode_@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [sp, #184]
	ldr	x3, [x8, #16]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2744]
	str	xzr, [sp, #88]
	str	xzr, [sp, #96]
	str	x10, [sp, #88]
	str	w9, [sp, #96]
	ldr	x1, [sp, #88]
	ldr	x2, [sp, #96]
	blr	x8
	b	LBB9_17
LBB9_16:                                ; %bb16
	b	LBB9_17
LBB9_17:                                ; %bb17
	b	LBB9_18
LBB9_18:                                ; %bb18
	ldr	x9, [sp, #184]
	ldr	x8, [sp, #176]
	str	x8, [x9, #16]
	ldr	x9, [sp, #184]
	ldr	w8, [x9, #24]
	add	w8, w8, #1
	str	w8, [x9, #24]
	ldr	x8, [sp, #184]
	ldr	x8, [x8, #32]
	subs	x8, x8, #0
	cset	w8, eq
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB9_19
	b	LBB9_20
LBB9_19:                                ; %bb19
	ldr	x8, [sp, #184]
	ldr	x8, [x8, #32]
	str	x8, [sp, #8]                    ; 8-byte Spill
	cbz	x8, LBB9_22
	b	LBB9_21
LBB9_20:                                ; %bb20
	b	LBB9_24
LBB9_21:                                ; %bb21
	ldr	x4, [sp, #56]                   ; 8-byte Reload
	ldr	x0, [sp, #8]                    ; 8-byte Reload
	adrp	x9, ___tuzo_sel_collection_didAddItem_@PAGE
	adrp	x8, ___tuzo_sel_collection_didAddItem_@PAGE
	add	x8, x8, ___tuzo_sel_collection_didAddItem_@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_collection_didAddItem_@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x3, [sp, #184]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2664]
	str	xzr, [sp, #72]
	str	xzr, [sp, #80]
	str	x10, [sp, #72]
	str	w9, [sp, #80]
	ldr	x1, [sp, #72]
	ldr	x2, [sp, #80]
	blr	x8
	b	LBB9_23
LBB9_22:                                ; %bb22
	b	LBB9_23
LBB9_23:                                ; %bb23
	b	LBB9_24
LBB9_24:                                ; %bb24
	mov	w8, #1                          ; =0x1
	and	w0, w8, #0x1
	ldp	x29, x30, [sp, #192]            ; 16-byte Folded Reload
	add	sp, sp, #208
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPDataContainer$IM_objectForKey$A_1 ; -- Begin function CL_NPDataContainer$IM_objectForKey$A_1
	.weak_definition	_CL_NPDataContainer$IM_objectForKey$A_1
	.p2align	2
_CL_NPDataContainer$IM_objectForKey$A_1: ; @"CL_NPDataContainer$IM_objectForKey$A_1"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #176
	stp	x29, x30, [sp, #160]            ; 16-byte Folded Spill
	.cfi_def_cfa_offset 176
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	str	x3, [sp, #48]                   ; 8-byte Spill
	str	x1, [sp, #104]
	str	x2, [sp, #112]
	str	x0, [sp, #152]
	ldr	x8, [sp, #152]
	ldr	x8, [x8, #16]
	str	x8, [sp, #144]
	b	LBB10_1
LBB10_1:                                ; %bb1
                                        ; =>This Inner Loop Header: Depth=1
	ldr	x8, [sp, #144]
	subs	x8, x8, #0
	cset	w8, eq
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB10_2
	b	LBB10_3
LBB10_2:                                ; %bb2
                                        ;   in Loop: Header=BB10_1 Depth=1
	ldr	x8, [sp, #144]
	str	x8, [sp, #32]                   ; 8-byte Spill
	mov	x0, #0                          ; =0x0
	str	x0, [sp, #40]                   ; 8-byte Spill
	cbz	x8, LBB10_5
	b	LBB10_4
LBB10_3:                                ; %bb4
	mov	x0, #0                          ; =0x0
	ldp	x29, x30, [sp, #160]            ; 16-byte Folded Reload
	add	sp, sp, #176
	ret
LBB10_4:                                ; %bb5
                                        ;   in Loop: Header=BB10_1 Depth=1
	ldr	x0, [sp, #32]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_key@PAGE
	adrp	x8, ___tuzo_sel_key@PAGE
	add	x8, x8, ___tuzo_sel_key@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_key@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #1456]
	str	xzr, [sp, #88]
	str	xzr, [sp, #96]
	str	x10, [sp, #88]
	str	w9, [sp, #96]
	ldr	x1, [sp, #88]
	ldr	x2, [sp, #96]
	blr	x8
	str	x0, [sp, #136]
	b	LBB10_6
LBB10_5:                                ; %bb6
                                        ;   in Loop: Header=BB10_1 Depth=1
	ldr	x8, [sp, #40]                   ; 8-byte Reload
	str	xzr, [sp, #136]
	b	LBB10_6
LBB10_6:                                ; %bb7
                                        ;   in Loop: Header=BB10_1 Depth=1
	ldr	x1, [sp, #48]                   ; 8-byte Reload
	ldr	x0, [sp, #136]
	bl	_strcmp
	cbz	w0, LBB10_7
	b	LBB10_8
LBB10_7:                                ; %bb8
	ldr	x8, [sp, #144]
	str	x8, [sp, #16]                   ; 8-byte Spill
	mov	x0, #0                          ; =0x0
	str	x0, [sp, #24]                   ; 8-byte Spill
	cbz	x8, LBB10_10
	b	LBB10_9
LBB10_8:                                ; %bb9
                                        ;   in Loop: Header=BB10_1 Depth=1
	b	LBB10_12
LBB10_9:                                ; %bb10
	ldr	x0, [sp, #16]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_value@PAGE
	adrp	x8, ___tuzo_sel_value@PAGE
	add	x8, x8, ___tuzo_sel_value@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_value@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2760]
	str	xzr, [sp, #72]
	str	xzr, [sp, #80]
	str	x10, [sp, #72]
	str	w9, [sp, #80]
	ldr	x1, [sp, #72]
	ldr	x2, [sp, #80]
	blr	x8
	str	x0, [sp, #128]
	b	LBB10_11
LBB10_10:                               ; %bb11
	ldr	x8, [sp, #24]                   ; 8-byte Reload
	str	xzr, [sp, #128]
	b	LBB10_11
LBB10_11:                               ; %bb12
	ldr	x0, [sp, #128]
	ldp	x29, x30, [sp, #160]            ; 16-byte Folded Reload
	add	sp, sp, #176
	ret
LBB10_12:                               ; %bb13
                                        ;   in Loop: Header=BB10_1 Depth=1
	ldr	x8, [sp, #144]
	str	x8, [sp]                        ; 8-byte Spill
	mov	x0, #0                          ; =0x0
	str	x0, [sp, #8]                    ; 8-byte Spill
	cbz	x8, LBB10_14
	b	LBB10_13
LBB10_13:                               ; %bb14
                                        ;   in Loop: Header=BB10_1 Depth=1
	ldr	x0, [sp]                        ; 8-byte Reload
	adrp	x9, ___tuzo_sel_nextNode@PAGE
	adrp	x8, ___tuzo_sel_nextNode@PAGE
	add	x8, x8, ___tuzo_sel_nextNode@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_nextNode@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2704]
	str	xzr, [sp, #56]
	str	xzr, [sp, #64]
	str	x10, [sp, #56]
	str	w9, [sp, #64]
	ldr	x1, [sp, #56]
	ldr	x2, [sp, #64]
	blr	x8
	str	x0, [sp, #120]
	b	LBB10_15
LBB10_14:                               ; %bb15
                                        ;   in Loop: Header=BB10_1 Depth=1
	ldr	x8, [sp, #8]                    ; 8-byte Reload
	str	xzr, [sp, #120]
	b	LBB10_15
LBB10_15:                               ; %bb16
                                        ;   in Loop: Header=BB10_1 Depth=1
	ldr	x8, [sp, #120]
	str	x8, [sp, #144]
	b	LBB10_1
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPDataContainer$IM_performSelectorTest$A_1 ; -- Begin function CL_NPDataContainer$IM_performSelectorTest$A_1
	.weak_definition	_CL_NPDataContainer$IM_performSelectorTest$A_1
	.p2align	2
_CL_NPDataContainer$IM_performSelectorTest$A_1: ; @"CL_NPDataContainer$IM_performSelectorTest$A_1"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #48
	stp	x29, x30, [sp, #32]             ; 16-byte Folded Spill
	.cfi_def_cfa_offset 48
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	mov	x8, sp
	str	x3, [x8]
	adrp	x0, l_.g48@PAGE
	add	x0, x0, l_.g48@PAGEOFF
	bl	_printf
	ldp	x29, x30, [sp, #32]             ; 16-byte Folded Reload
	add	sp, sp, #48
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPDataContainer$IM_dealloc$A_0 ; -- Begin function CL_NPDataContainer$IM_dealloc$A_0
	.weak_definition	_CL_NPDataContainer$IM_dealloc$A_0
	.p2align	2
_CL_NPDataContainer$IM_dealloc$A_0:      ; @"CL_NPDataContainer$IM_dealloc$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #80
	stp	x29, x30, [sp, #64]             ; 16-byte Folded Spill
	.cfi_def_cfa_offset 80
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	str	x1, [sp, #40]
	str	x2, [sp, #48]
	str	x0, [sp, #56]
	ldr	x8, [sp, #56]
	ldr	x8, [x8, #16]
	subs	x8, x8, #0
	cset	w8, eq
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB12_1
	b	LBB12_2
LBB12_1:                                ; %bb1
	ldr	x8, [sp, #56]
	ldr	x8, [x8, #16]
	str	x8, [sp]                        ; 8-byte Spill
	cbz	x8, LBB12_4
	b	LBB12_3
LBB12_2:                                ; %bb2
	b	LBB12_6
LBB12_3:                                ; %bb3
	ldr	x0, [sp]                        ; 8-byte Reload
	adrp	x9, ___tuzo_sel_release@PAGE
	adrp	x8, ___tuzo_sel_release@PAGE
	add	x8, x8, ___tuzo_sel_release@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_release@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #1856]
	str	xzr, [sp, #24]
	str	xzr, [sp, #32]
	str	x10, [sp, #24]
	str	w9, [sp, #32]
	ldr	x1, [sp, #24]
	ldr	x2, [sp, #32]
	blr	x8
	b	LBB12_5
LBB12_4:                                ; %bb4
	b	LBB12_5
LBB12_5:                                ; %bb5
	b	LBB12_6
LBB12_6:                                ; %bb6
	ldr	x0, [sp, #56]
	adrp	x9, ___tuzo_sel_dealloc@PAGE
	adrp	x8, ___tuzo_sel_dealloc@PAGE
	add	x8, x8, ___tuzo_sel_dealloc@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_dealloc@PAGEOFF]
	ldr	w8, [x8, #8]
	str	xzr, [sp, #8]
	str	xzr, [sp, #16]
	str	x9, [sp, #8]
	str	w8, [sp, #16]
	ldr	x1, [sp, #8]
	ldr	x2, [sp, #16]
	bl	_CL_NPObject$IM_dealloc$A_0
	ldp	x29, x30, [sp, #64]             ; 16-byte Folded Reload
	add	sp, sp, #80
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPDataContainer$IM_maxCapacity$A_0 ; -- Begin function CL_NPDataContainer$IM_maxCapacity$A_0
	.weak_definition	_CL_NPDataContainer$IM_maxCapacity$A_0
	.p2align	2
_CL_NPDataContainer$IM_maxCapacity$A_0:  ; @"CL_NPDataContainer$IM_maxCapacity$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x8, [sp, #24]
	ldr	w0, [x8, #28]
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPDataContainer$IM_setMaxCapacity$A_1 ; -- Begin function CL_NPDataContainer$IM_setMaxCapacity$A_1
	.weak_definition	_CL_NPDataContainer$IM_setMaxCapacity$A_1
	.p2align	2
_CL_NPDataContainer$IM_setMaxCapacity$A_1: ; @"CL_NPDataContainer$IM_setMaxCapacity$A_1"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x8, [sp, #24]
	str	w3, [x8, #28]
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPDataContainer$IM_count$A_0 ; -- Begin function CL_NPDataContainer$IM_count$A_0
	.weak_definition	_CL_NPDataContainer$IM_count$A_0
	.p2align	2
_CL_NPDataContainer$IM_count$A_0:        ; @"CL_NPDataContainer$IM_count$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x8, [sp, #24]
	ldr	w0, [x8, #24]
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPDataContainer$IM_delegate$A_0 ; -- Begin function CL_NPDataContainer$IM_delegate$A_0
	.weak_definition	_CL_NPDataContainer$IM_delegate$A_0
	.p2align	2
_CL_NPDataContainer$IM_delegate$A_0:     ; @"CL_NPDataContainer$IM_delegate$A_0"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x8, [sp, #24]
	ldr	x0, [x8, #32]
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPDataContainer$IM_setDelegate$A_1 ; -- Begin function CL_NPDataContainer$IM_setDelegate$A_1
	.weak_definition	_CL_NPDataContainer$IM_setDelegate$A_1
	.p2align	2
_CL_NPDataContainer$IM_setDelegate$A_1:  ; @"CL_NPDataContainer$IM_setDelegate$A_1"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #32
	.cfi_def_cfa_offset 32
	str	x1, [sp, #8]
	str	x2, [sp, #16]
	str	x0, [sp, #24]
	ldr	x8, [sp, #24]
	str	x3, [x8, #32]
	add	sp, sp, #32
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPCollectionInspector$IM_initWithName$A_1 ; -- Begin function CL_NPCollectionInspector$IM_initWithName$A_1
	.weak_definition	_CL_NPCollectionInspector$IM_initWithName$A_1
	.p2align	2
_CL_NPCollectionInspector$IM_initWithName$A_1: ; @"CL_NPCollectionInspector$IM_initWithName$A_1"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #64
	stp	x29, x30, [sp, #48]             ; 16-byte Folded Spill
	.cfi_def_cfa_offset 64
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	str	x3, [sp]                        ; 8-byte Spill
	str	x1, [sp, #24]
	str	x2, [sp, #32]
	str	x0, [sp, #40]
	ldr	x0, [sp, #40]
	adrp	x9, ___tuzo_sel_init@PAGE
	adrp	x8, ___tuzo_sel_init@PAGE
	add	x8, x8, ___tuzo_sel_init@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_init@PAGEOFF]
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
	b.eq	LBB18_1
	b	LBB18_2
LBB18_1:                                ; %bb1
	ldr	x8, [sp]                        ; 8-byte Reload
	ldr	x9, [sp, #40]
	str	x8, [x9, #16]
	b	LBB18_3
LBB18_2:                                ; %bb2
	b	LBB18_3
LBB18_3:                                ; %bb3
	ldr	x0, [sp, #40]
	ldp	x29, x30, [sp, #48]             ; 16-byte Folded Reload
	add	sp, sp, #64
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPCollectionInspector$IM_collectionDidReachCapacity$A_1 ; -- Begin function CL_NPCollectionInspector$IM_collectionDidReachCapacity$A_1
	.weak_definition	_CL_NPCollectionInspector$IM_collectionDidReachCapacity$A_1
	.p2align	2
_CL_NPCollectionInspector$IM_collectionDidReachCapacity$A_1: ; @"CL_NPCollectionInspector$IM_collectionDidReachCapacity$A_1"
	.cfi_startproc
; %bb.0:                                ; %bb0
	sub	sp, sp, #160
	stp	x29, x30, [sp, #144]            ; 16-byte Folded Spill
	.cfi_def_cfa_offset 160
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	str	x1, [sp, #104]
	str	x2, [sp, #112]
	str	x0, [sp, #136]
	str	x3, [sp, #128]
	ldr	x8, [sp, #136]
	ldr	x8, [x8, #16]
	str	x8, [sp, #48]                   ; 8-byte Spill
	ldr	x8, [sp, #128]
	str	x8, [sp, #56]                   ; 8-byte Spill
	mov	w9, #0                          ; =0x0
	str	w9, [sp, #68]                   ; 4-byte Spill
	cbz	x8, LBB19_2
	b	LBB19_1
LBB19_1:                                ; %bb1
	ldr	x0, [sp, #56]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_count@PAGE
	adrp	x8, ___tuzo_sel_count@PAGE
	add	x8, x8, ___tuzo_sel_count@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_count@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #424]
	str	xzr, [sp, #88]
	str	xzr, [sp, #96]
	str	x10, [sp, #88]
	str	w9, [sp, #96]
	ldr	x1, [sp, #88]
	ldr	x2, [sp, #96]
	blr	x8
	str	w0, [sp, #124]
	b	LBB19_3
LBB19_2:                                ; %bb2
	ldr	w8, [sp, #68]                   ; 4-byte Reload
	str	w8, [sp, #124]
	b	LBB19_3
LBB19_3:                                ; %bb3
	ldr	w8, [sp, #124]
                                        ; kill: def $x8 killed $w8
	str	x8, [sp, #24]                   ; 8-byte Spill
	ldr	x8, [sp, #128]
	str	x8, [sp, #32]                   ; 8-byte Spill
	mov	w9, #0                          ; =0x0
	str	w9, [sp, #44]                   ; 4-byte Spill
	cbz	x8, LBB19_5
	b	LBB19_4
LBB19_4:                                ; %bb4
	ldr	x0, [sp, #32]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_maxCapacity@PAGE
	adrp	x8, ___tuzo_sel_maxCapacity@PAGE
	add	x8, x8, ___tuzo_sel_maxCapacity@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_maxCapacity@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2696]
	str	xzr, [sp, #72]
	str	xzr, [sp, #80]
	str	x10, [sp, #72]
	str	w9, [sp, #80]
	ldr	x1, [sp, #72]
	ldr	x2, [sp, #80]
	blr	x8
	str	w0, [sp, #120]
	b	LBB19_6
LBB19_5:                                ; %bb5
	ldr	w8, [sp, #44]                   ; 4-byte Reload
	str	w8, [sp, #120]
	b	LBB19_6
LBB19_6:                                ; %bb6
	ldr	x10, [sp, #24]                  ; 8-byte Reload
	ldr	x11, [sp, #48]                  ; 8-byte Reload
	ldr	w8, [sp, #120]
                                        ; kill: def $x8 killed $w8
	mov	x9, sp
	str	x11, [x9]
	str	x10, [x9, #8]
	str	x8, [x9, #16]
	adrp	x0, l_.g49@PAGE
	add	x0, x0, l_.g49@PAGEOFF
	bl	_printf
	ldp	x29, x30, [sp, #144]            ; 16-byte Folded Reload
	add	sp, sp, #160
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_CL_NPCollectionInspector$IM_collection$A_2$A_didAddItem ; -- Begin function CL_NPCollectionInspector$IM_collection$A_2$A_didAddItem
	.weak_definition	_CL_NPCollectionInspector$IM_collection$A_2$A_didAddItem
	.p2align	2
_CL_NPCollectionInspector$IM_collection$A_2$A_didAddItem: ; @"CL_NPCollectionInspector$IM_collection$A_2$A_didAddItem"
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
	ldr	x8, [sp, #40]
	ldr	x9, [x8, #16]
	mov	x8, sp
	str	x9, [x8]
	str	x4, [x8, #8]
	adrp	x0, l_.g54@PAGE
	add	x0, x0, l_.g54@PAGEOFF
	bl	_printf
	ldp	x29, x30, [sp, #48]             ; 16-byte Folded Reload
	add	sp, sp, #64
	ret
	.cfi_endproc
                                        ; -- End function
	.globl	_main                           ; -- Begin function main
	.p2align	2
_main:                                  ; @main
	.cfi_startproc
; %bb.0:                                ; %bb0
	stp	x28, x27, [sp, #-32]!           ; 16-byte Folded Spill
	stp	x29, x30, [sp, #16]             ; 16-byte Folded Spill
	sub	sp, sp, #608
	.cfi_def_cfa_offset 640
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	.cfi_offset w27, -24
	.cfi_offset w28, -32
	bl	_tuzo_autoreleasepool_push
	str	x0, [sp, #184]                  ; 8-byte Spill
	adrp	x0, l_.g0@PAGE
	add	x0, x0, l_.g0@PAGEOFF
	bl	_printf
	adrp	x9, ___tuzo_sel_alloc@PAGE
	adrp	x8, ___tuzo_sel_alloc@PAGE
	add	x8, x8, ___tuzo_sel_alloc@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_alloc@PAGEOFF]
	ldr	w8, [x8, #8]
	str	xzr, [sp, #504]
	str	xzr, [sp, #512]
	str	x9, [sp, #504]
	str	w8, [sp, #512]
	ldr	x1, [sp, #504]
	ldr	x2, [sp, #512]
	adrp	x0, _TUZO_CLASS_$_NPCollectionInspector@PAGE
	add	x0, x0, _TUZO_CLASS_$_NPCollectionInspector@PAGEOFF
	bl	_CL_NPObject$CM_alloc$A_0
	str	x0, [sp, #192]                  ; 8-byte Spill
	cbz	x0, LBB21_2
	b	LBB21_1
LBB21_1:                                ; %bb1
	ldr	x0, [sp, #192]                  ; 8-byte Reload
	adrp	x9, ___tuzo_sel_initWithName_@PAGE
	adrp	x8, ___tuzo_sel_initWithName_@PAGE
	add	x8, x8, ___tuzo_sel_initWithName_@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_initWithName_@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2688]
	str	xzr, [sp, #488]
	str	xzr, [sp, #496]
	str	x10, [sp, #488]
	str	w9, [sp, #496]
	ldr	x1, [sp, #488]
	ldr	x2, [sp, #496]
	adrp	x3, l_.g6@PAGE
	add	x3, x3, l_.g6@PAGEOFF
	blr	x8
	str	x0, [sp, #592]
	b	LBB21_3
LBB21_2:                                ; %bb2
	mov	x8, #0                          ; =0x0
	str	xzr, [sp, #592]
	b	LBB21_3
LBB21_3:                                ; %bb3
	ldr	x8, [sp, #592]
	str	x8, [sp, #600]
	adrp	x9, ___tuzo_sel_alloc@PAGE
	adrp	x8, ___tuzo_sel_alloc@PAGE
	add	x8, x8, ___tuzo_sel_alloc@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_alloc@PAGEOFF]
	ldr	w8, [x8, #8]
	mov	x10, #0                         ; =0x0
	str	x10, [sp, #160]                 ; 8-byte Spill
	str	xzr, [sp, #472]
	str	xzr, [sp, #480]
	str	x9, [sp, #472]
	str	w8, [sp, #480]
	ldr	x1, [sp, #472]
	ldr	x2, [sp, #480]
	adrp	x0, _TUZO_CLASS_$_NPDataContainer@PAGE
	add	x0, x0, _TUZO_CLASS_$_NPDataContainer@PAGEOFF
	bl	_CL_NPObject$CM_alloc$A_0
	ldr	x1, [sp, #160]                  ; 8-byte Reload
	str	x0, [sp, #168]                  ; 8-byte Spill
	str	x1, [sp, #176]                  ; 8-byte Spill
	cbz	x0, LBB21_5
	b	LBB21_4
LBB21_4:                                ; %bb4
	ldr	x0, [sp, #168]                  ; 8-byte Reload
	adrp	x9, ___tuzo_sel_initWithCapacity_@PAGE
	adrp	x8, ___tuzo_sel_initWithCapacity_@PAGE
	add	x8, x8, ___tuzo_sel_initWithCapacity_@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_initWithCapacity_@PAGEOFF]
	ldr	w9, [x8, #8]
	mov	w3, #2                          ; =0x2
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #1056]
	str	xzr, [sp, #456]
	str	xzr, [sp, #464]
	str	x10, [sp, #456]
	str	w9, [sp, #464]
	ldr	x1, [sp, #456]
	ldr	x2, [sp, #464]
	blr	x8
	str	x0, [sp, #576]
	b	LBB21_6
LBB21_5:                                ; %bb5
	ldr	x8, [sp, #176]                  ; 8-byte Reload
	str	xzr, [sp, #576]
	b	LBB21_6
LBB21_6:                                ; %bb6
	ldr	x8, [sp, #576]
	str	x8, [sp, #584]
	ldr	x8, [sp, #584]
	str	x8, [sp, #152]                  ; 8-byte Spill
	cbz	x8, LBB21_8
	b	LBB21_7
LBB21_7:                                ; %bb7
	ldr	x0, [sp, #152]                  ; 8-byte Reload
	adrp	x9, ___tuzo_sel_setDelegate_@PAGE
	adrp	x8, ___tuzo_sel_setDelegate_@PAGE
	add	x8, x8, ___tuzo_sel_setDelegate_@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_setDelegate_@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x3, [sp, #600]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2720]
	str	xzr, [sp, #440]
	str	xzr, [sp, #448]
	str	x10, [sp, #440]
	str	w9, [sp, #448]
	ldr	x1, [sp, #440]
	ldr	x2, [sp, #448]
	blr	x8
	b	LBB21_9
LBB21_8:                                ; %bb8
	b	LBB21_9
LBB21_9:                                ; %bb9
	adrp	x9, ___tuzo_sel_alloc@PAGE
	adrp	x8, ___tuzo_sel_alloc@PAGE
	add	x8, x8, ___tuzo_sel_alloc@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_alloc@PAGEOFF]
	ldr	w8, [x8, #8]
	mov	x10, #0                         ; =0x0
	str	x10, [sp, #128]                 ; 8-byte Spill
	str	xzr, [sp, #424]
	str	xzr, [sp, #432]
	str	x9, [sp, #424]
	str	w8, [sp, #432]
	ldr	x1, [sp, #424]
	ldr	x2, [sp, #432]
	adrp	x0, _TUZO_CLASS_$_NPObject@GOTPAGE
	ldr	x0, [x0, _TUZO_CLASS_$_NPObject@GOTPAGEOFF]
	bl	_CL_NPObject$CM_alloc$A_0
	ldr	x1, [sp, #128]                  ; 8-byte Reload
	str	x0, [sp, #136]                  ; 8-byte Spill
	str	x1, [sp, #144]                  ; 8-byte Spill
	cbz	x0, LBB21_11
	b	LBB21_10
LBB21_10:                               ; %bb10
	ldr	x0, [sp, #136]                  ; 8-byte Reload
	adrp	x9, ___tuzo_sel_init@PAGE
	adrp	x8, ___tuzo_sel_init@PAGE
	add	x8, x8, ___tuzo_sel_init@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_init@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #1000]
	str	xzr, [sp, #408]
	str	xzr, [sp, #416]
	str	x10, [sp, #408]
	str	w9, [sp, #416]
	ldr	x1, [sp, #408]
	ldr	x2, [sp, #416]
	blr	x8
	str	x0, [sp, #560]
	b	LBB21_12
LBB21_11:                               ; %bb11
	ldr	x8, [sp, #144]                  ; 8-byte Reload
	str	xzr, [sp, #560]
	b	LBB21_12
LBB21_12:                               ; %bb12
	ldr	x8, [sp, #560]
	str	x8, [sp, #568]
	adrp	x9, ___tuzo_sel_alloc@PAGE
	adrp	x8, ___tuzo_sel_alloc@PAGE
	add	x8, x8, ___tuzo_sel_alloc@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_alloc@PAGEOFF]
	ldr	w8, [x8, #8]
	mov	x10, #0                         ; =0x0
	str	x10, [sp, #104]                 ; 8-byte Spill
	str	xzr, [sp, #392]
	str	xzr, [sp, #400]
	str	x9, [sp, #392]
	str	w8, [sp, #400]
	ldr	x1, [sp, #392]
	ldr	x2, [sp, #400]
	adrp	x0, _TUZO_CLASS_$_NPObject@GOTPAGE
	ldr	x0, [x0, _TUZO_CLASS_$_NPObject@GOTPAGEOFF]
	bl	_CL_NPObject$CM_alloc$A_0
	ldr	x1, [sp, #104]                  ; 8-byte Reload
	str	x0, [sp, #112]                  ; 8-byte Spill
	str	x1, [sp, #120]                  ; 8-byte Spill
	cbz	x0, LBB21_14
	b	LBB21_13
LBB21_13:                               ; %bb13
	ldr	x0, [sp, #112]                  ; 8-byte Reload
	adrp	x9, ___tuzo_sel_init@PAGE
	adrp	x8, ___tuzo_sel_init@PAGE
	add	x8, x8, ___tuzo_sel_init@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_init@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #1000]
	str	xzr, [sp, #376]
	str	xzr, [sp, #384]
	str	x10, [sp, #376]
	str	w9, [sp, #384]
	ldr	x1, [sp, #376]
	ldr	x2, [sp, #384]
	blr	x8
	str	x0, [sp, #544]
	b	LBB21_15
LBB21_14:                               ; %bb14
	ldr	x8, [sp, #120]                  ; 8-byte Reload
	str	xzr, [sp, #544]
	b	LBB21_15
LBB21_15:                               ; %bb15
	ldr	x8, [sp, #544]
	str	x8, [sp, #552]
	adrp	x9, ___tuzo_sel_alloc@PAGE
	adrp	x8, ___tuzo_sel_alloc@PAGE
	add	x8, x8, ___tuzo_sel_alloc@PAGEOFF
	ldr	x9, [x9, ___tuzo_sel_alloc@PAGEOFF]
	ldr	w8, [x8, #8]
	mov	x10, #0                         ; =0x0
	str	x10, [sp, #80]                  ; 8-byte Spill
	str	xzr, [sp, #360]
	str	xzr, [sp, #368]
	str	x9, [sp, #360]
	str	w8, [sp, #368]
	ldr	x1, [sp, #360]
	ldr	x2, [sp, #368]
	adrp	x0, _TUZO_CLASS_$_NPObject@GOTPAGE
	ldr	x0, [x0, _TUZO_CLASS_$_NPObject@GOTPAGEOFF]
	bl	_CL_NPObject$CM_alloc$A_0
	ldr	x1, [sp, #80]                   ; 8-byte Reload
	str	x0, [sp, #88]                   ; 8-byte Spill
	str	x1, [sp, #96]                   ; 8-byte Spill
	cbz	x0, LBB21_17
	b	LBB21_16
LBB21_16:                               ; %bb16
	ldr	x0, [sp, #88]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_init@PAGE
	adrp	x8, ___tuzo_sel_init@PAGE
	add	x8, x8, ___tuzo_sel_init@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_init@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #1000]
	str	xzr, [sp, #344]
	str	xzr, [sp, #352]
	str	x10, [sp, #344]
	str	w9, [sp, #352]
	ldr	x1, [sp, #344]
	ldr	x2, [sp, #352]
	blr	x8
	str	x0, [sp, #528]
	b	LBB21_18
LBB21_17:                               ; %bb17
	ldr	x8, [sp, #96]                   ; 8-byte Reload
	str	xzr, [sp, #528]
	b	LBB21_18
LBB21_18:                               ; %bb18
	ldr	x8, [sp, #528]
	str	x8, [sp, #536]
	adrp	x0, l_.g15@PAGE
	add	x0, x0, l_.g15@PAGEOFF
	bl	_printf
	ldr	x8, [sp, #584]
	str	x8, [sp, #72]                   ; 8-byte Spill
	cbz	x8, LBB21_20
	b	LBB21_19
LBB21_19:                               ; %bb19
	ldr	x0, [sp, #72]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_setObject_forKey_@PAGE
	adrp	x8, ___tuzo_sel_setObject_forKey_@PAGE
	add	x8, x8, ___tuzo_sel_setObject_forKey_@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_setObject_forKey_@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x3, [sp, #568]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2208]
	str	xzr, [sp, #328]
	str	xzr, [sp, #336]
	str	x10, [sp, #328]
	str	w9, [sp, #336]
	ldr	x1, [sp, #328]
	ldr	x2, [sp, #336]
	adrp	x4, l_.g18@PAGE
	add	x4, x4, l_.g18@PAGEOFF
	blr	x8
	and	w8, w0, #0x1
	and	w8, w8, #0x1
	strb	w8, [sp, #527]
	b	LBB21_21
LBB21_20:                               ; %bb20
	mov	w8, #0                          ; =0x0
	and	w8, w8, #0x1
	and	w8, w8, #0x1
	strb	w8, [sp, #527]
	b	LBB21_21
LBB21_21:                               ; %bb21
	adrp	x0, l_.g19@PAGE
	add	x0, x0, l_.g19@PAGEOFF
	bl	_printf
	ldr	x8, [sp, #584]
	str	x8, [sp, #64]                   ; 8-byte Spill
	cbz	x8, LBB21_23
	b	LBB21_22
LBB21_22:                               ; %bb22
	ldr	x0, [sp, #64]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_setObject_forKey_@PAGE
	adrp	x8, ___tuzo_sel_setObject_forKey_@PAGE
	add	x8, x8, ___tuzo_sel_setObject_forKey_@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_setObject_forKey_@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x3, [sp, #552]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2208]
	str	xzr, [sp, #312]
	str	xzr, [sp, #320]
	str	x10, [sp, #312]
	str	w9, [sp, #320]
	ldr	x1, [sp, #312]
	ldr	x2, [sp, #320]
	adrp	x4, l_.g20@PAGE
	add	x4, x4, l_.g20@PAGEOFF
	blr	x8
	and	w8, w0, #0x1
	and	w8, w8, #0x1
	strb	w8, [sp, #526]
	b	LBB21_24
LBB21_23:                               ; %bb23
	mov	w8, #0                          ; =0x0
	and	w8, w8, #0x1
	and	w8, w8, #0x1
	strb	w8, [sp, #526]
	b	LBB21_24
LBB21_24:                               ; %bb24
	adrp	x0, l_.g21@PAGE
	add	x0, x0, l_.g21@PAGEOFF
	bl	_printf
	ldr	x8, [sp, #584]
	str	x8, [sp, #56]                   ; 8-byte Spill
	cbz	x8, LBB21_26
	b	LBB21_25
LBB21_25:                               ; %bb25
	ldr	x0, [sp, #56]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_setObject_forKey_@PAGE
	adrp	x8, ___tuzo_sel_setObject_forKey_@PAGE
	add	x8, x8, ___tuzo_sel_setObject_forKey_@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_setObject_forKey_@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x3, [sp, #536]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2208]
	str	xzr, [sp, #296]
	str	xzr, [sp, #304]
	str	x10, [sp, #296]
	str	w9, [sp, #304]
	ldr	x1, [sp, #296]
	ldr	x2, [sp, #304]
	adrp	x4, l_.g22@PAGE
	add	x4, x4, l_.g22@PAGEOFF
	blr	x8
	and	w8, w0, #0x1
	and	w8, w8, #0x1
	strb	w8, [sp, #524]
	b	LBB21_27
LBB21_26:                               ; %bb26
	mov	w8, #0                          ; =0x0
	and	w8, w8, #0x1
	and	w8, w8, #0x1
	strb	w8, [sp, #524]
	b	LBB21_27
LBB21_27:                               ; %bb27
	ldrb	w8, [sp, #524]
	and	w8, w8, #0x1
	and	w8, w8, #0x1
	strb	w8, [sp, #525]
	ldrb	w8, [sp, #525]
	and	w8, w8, #0x1
	mov	w9, #0                          ; =0x0
	and	w9, w9, #0x1
	subs	w8, w8, w9
	b.eq	LBB21_28
	b	LBB21_29
LBB21_28:                               ; %bb28
	adrp	x0, l_.g23@PAGE
	add	x0, x0, l_.g23@PAGEOFF
	bl	_printf
	b	LBB21_30
LBB21_29:                               ; %bb29
	b	LBB21_30
LBB21_30:                               ; %bb30
	adrp	x0, l_.g24@PAGE
	add	x0, x0, l_.g24@PAGEOFF
	bl	_printf
	ldr	x8, [sp, #584]
	str	x8, [sp, #48]                   ; 8-byte Spill
	cbz	x8, LBB21_32
	b	LBB21_31
LBB21_31:                               ; %bb31
	ldr	x0, [sp, #48]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_performSelectorTest_@PAGE
	adrp	x8, ___tuzo_sel_performSelectorTest_@PAGE
	add	x8, x8, ___tuzo_sel_performSelectorTest_@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_performSelectorTest_@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #2712]
	str	xzr, [sp, #280]
	str	xzr, [sp, #288]
	str	x10, [sp, #280]
	str	w9, [sp, #288]
	ldr	x1, [sp, #280]
	ldr	x2, [sp, #288]
	adrp	x3, l_.g27@PAGE
	add	x3, x3, l_.g27@PAGEOFF
	blr	x8
	b	LBB21_33
LBB21_32:                               ; %bb32
	b	LBB21_33
LBB21_33:                               ; %bb33
	adrp	x0, l_.g28@PAGE
	add	x0, x0, l_.g28@PAGEOFF
	bl	_printf
	ldr	x8, [sp, #568]
	str	x8, [sp, #40]                   ; 8-byte Spill
	cbz	x8, LBB21_35
	b	LBB21_34
LBB21_34:                               ; %bb34
	ldr	x0, [sp, #40]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_release@PAGE
	adrp	x8, ___tuzo_sel_release@PAGE
	add	x8, x8, ___tuzo_sel_release@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_release@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #1856]
	str	xzr, [sp, #264]
	str	xzr, [sp, #272]
	str	x10, [sp, #264]
	str	w9, [sp, #272]
	ldr	x1, [sp, #264]
	ldr	x2, [sp, #272]
	blr	x8
	b	LBB21_36
LBB21_35:                               ; %bb35
	b	LBB21_36
LBB21_36:                               ; %bb36
	ldr	x8, [sp, #552]
	str	x8, [sp, #32]                   ; 8-byte Spill
	cbz	x8, LBB21_38
	b	LBB21_37
LBB21_37:                               ; %bb37
	ldr	x0, [sp, #32]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_release@PAGE
	adrp	x8, ___tuzo_sel_release@PAGE
	add	x8, x8, ___tuzo_sel_release@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_release@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #1856]
	str	xzr, [sp, #248]
	str	xzr, [sp, #256]
	str	x10, [sp, #248]
	str	w9, [sp, #256]
	ldr	x1, [sp, #248]
	ldr	x2, [sp, #256]
	blr	x8
	b	LBB21_39
LBB21_38:                               ; %bb38
	b	LBB21_39
LBB21_39:                               ; %bb39
	ldr	x8, [sp, #536]
	str	x8, [sp, #24]                   ; 8-byte Spill
	cbz	x8, LBB21_41
	b	LBB21_40
LBB21_40:                               ; %bb40
	ldr	x0, [sp, #24]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_release@PAGE
	adrp	x8, ___tuzo_sel_release@PAGE
	add	x8, x8, ___tuzo_sel_release@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_release@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #1856]
	str	xzr, [sp, #232]
	str	xzr, [sp, #240]
	str	x10, [sp, #232]
	str	w9, [sp, #240]
	ldr	x1, [sp, #232]
	ldr	x2, [sp, #240]
	blr	x8
	b	LBB21_42
LBB21_41:                               ; %bb41
	b	LBB21_42
LBB21_42:                               ; %bb42
	ldr	x8, [sp, #584]
	str	x8, [sp, #16]                   ; 8-byte Spill
	cbz	x8, LBB21_44
	b	LBB21_43
LBB21_43:                               ; %bb43
	ldr	x0, [sp, #16]                   ; 8-byte Reload
	adrp	x9, ___tuzo_sel_release@PAGE
	adrp	x8, ___tuzo_sel_release@PAGE
	add	x8, x8, ___tuzo_sel_release@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_release@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #1856]
	str	xzr, [sp, #216]
	str	xzr, [sp, #224]
	str	x10, [sp, #216]
	str	w9, [sp, #224]
	ldr	x1, [sp, #216]
	ldr	x2, [sp, #224]
	blr	x8
	b	LBB21_45
LBB21_44:                               ; %bb44
	b	LBB21_45
LBB21_45:                               ; %bb45
	ldr	x8, [sp, #600]
	str	x8, [sp, #8]                    ; 8-byte Spill
	cbz	x8, LBB21_47
	b	LBB21_46
LBB21_46:                               ; %bb46
	ldr	x0, [sp, #8]                    ; 8-byte Reload
	adrp	x9, ___tuzo_sel_release@PAGE
	adrp	x8, ___tuzo_sel_release@PAGE
	add	x8, x8, ___tuzo_sel_release@PAGEOFF
	ldr	x10, [x9, ___tuzo_sel_release@PAGEOFF]
	ldr	w9, [x8, #8]
	ldr	x8, [x0]
	ldr	x8, [x8, #24]
	ldr	x8, [x8, #1856]
	str	xzr, [sp, #200]
	str	xzr, [sp, #208]
	str	x10, [sp, #200]
	str	w9, [sp, #208]
	ldr	x1, [sp, #200]
	ldr	x2, [sp, #208]
	blr	x8
	b	LBB21_48
LBB21_47:                               ; %bb47
	b	LBB21_48
LBB21_48:                               ; %bb48
	adrp	x0, l_.g31@PAGE
	add	x0, x0, l_.g31@PAGEOFF
	bl	_printf
	ldr	x0, [sp, #184]                  ; 8-byte Reload
	bl	_tuzo_autoreleasepool_pop
	mov	w0, #0                          ; =0x0
	add	sp, sp, #608
	ldp	x29, x30, [sp, #16]             ; 16-byte Folded Reload
	ldp	x28, x27, [sp], #32             ; 16-byte Folded Reload
	ret
	.cfi_endproc
                                        ; -- End function
	.section	__TEXT,__cstring,cstring_literals
	.p2align	4, 0x0                          ; @.g0
l_.g0:
	.asciz	">>> \345\274\200\345\247\213 NPFoundation \345\205\263\351\224\256\345\255\227\345\257\206\351\233\206\345\236\213\345\216\213\345\212\233\346\265\213\350\257\225 <<<\n\n"

	.section	__DATA,__data
	.globl	_TUZO_CLASS_$_NPCollectionInspector ; @"TUZO_CLASS_$_NPCollectionInspector"
	.p2align	4, 0x0
_TUZO_CLASS_$_NPCollectionInspector:
	.quad	l_.g60
	.quad	_TUZO_CLASS_$_NPObject
	.quad	24                              ; 0x18
	.quad	_TUZO_VTABLE_$_NPCollectionInspector
	.quad	0
	.quad	0
	.long	0                               ; 0x0
	.space	4
	.quad	_CL_NPObject$IM_dealloc$A_0
	.quad	0
	.quad	0

	.section	__TEXT,__cstring,cstring_literals
l_.g2:                                  ; @.g2
	.asciz	"alloc"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_alloc
___tuzo_sel_alloc:
	.quad	l_.g2
	.long	3132209942                      ; 0xbab1bb16
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g4:                                  ; @.g4
	.asciz	"initWithName:"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_initWithName_
___tuzo_sel_initWithName_:
	.quad	l_.g4
	.long	3825692462                      ; 0xe4076f2e
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g6:                                  ; @.g6
	.asciz	"\346\240\270\345\277\203\345\256\241\350\256\241\345\231\250"

	.section	__DATA,__data
	.globl	_TUZO_CLASS_$_NPDataContainer   ; @"TUZO_CLASS_$_NPDataContainer"
	.p2align	4, 0x0
_TUZO_CLASS_$_NPDataContainer:
	.quad	l_.g58
	.quad	_TUZO_CLASS_$_NPObject
	.quad	40                              ; 0x28
	.quad	_TUZO_VTABLE_$_NPDataContainer
	.quad	0
	.quad	0
	.long	0                               ; 0x0
	.space	4
	.quad	_CL_NPDataContainer$IM_dealloc$A_0
	.quad	0
	.quad	0

	.section	__TEXT,__cstring,cstring_literals
	.p2align	4, 0x0                          ; @.g8
l_.g8:
	.asciz	"initWithCapacity:"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_initWithCapacity_
___tuzo_sel_initWithCapacity_:
	.quad	l_.g8
	.long	871639599                       ; 0x33f42a2f
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g10:                                 ; @.g10
	.asciz	"setDelegate:"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_setDelegate_
___tuzo_sel_setDelegate_:
	.quad	l_.g10
	.long	1996329690                      ; 0x76fd92da
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g13:                                 ; @.g13
	.asciz	"init"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_init
___tuzo_sel_init:
	.quad	l_.g13
	.long	380752755                       ; 0x16b1d373
	.space	4

	.section	__TEXT,__cstring,cstring_literals
	.p2align	4, 0x0                          ; @.g15
l_.g15:
	.asciz	"--- \345\260\235\350\257\225\346\217\222\345\205\245\345\205\203\347\264\240 1 ---\n"

	.p2align	4, 0x0                          ; @.g16
l_.g16:
	.asciz	"setObject:forKey:"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_setObject_forKey_
___tuzo_sel_setObject_forKey_:
	.quad	l_.g16
	.long	1601833482                      ; 0x5f7a0a0a
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g18:                                 ; @.g18
	.asciz	"EngineToken"

	.p2align	4, 0x0                          ; @.g19
l_.g19:
	.asciz	"\n--- \345\260\235\350\257\225\346\217\222\345\205\245\345\205\203\347\264\240 2 ---\n"

l_.g20:                                 ; @.g20
	.asciz	"WeaponToken"

	.p2align	4, 0x0                          ; @.g21
l_.g21:
	.asciz	"\n--- \345\260\235\350\257\225\346\217\222\345\205\245\345\205\203\347\264\240 3 (\351\242\204\346\234\237\350\247\246\345\217\221\345\256\271\351\207\217\346\212\245\350\255\246) ---\n"

l_.g22:                                 ; @.g22
	.asciz	"ShieldToken"

	.p2align	4, 0x0                          ; @.g23
l_.g23:
	.asciz	"[\344\270\273\347\250\213\345\272\217] \345\205\203\347\264\240 3 \346\217\222\345\205\245\345\244\261\350\264\245\357\274\214\351\230\273\346\226\255\346\234\272\345\210\266\346\255\243\345\270\270\345\267\245\344\275\234\343\200\202\n"

	.p2align	4, 0x0                          ; @.g24
l_.g24:
	.asciz	"\n--- \350\277\220\350\241\214\346\227\266\351\200\211\346\213\251\345\231\250\350\247\243\346\236\220\346\265\213\350\257\225 ---\n"

	.p2align	4, 0x0                          ; @.g25
l_.g25:
	.asciz	"performSelectorTest:"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_performSelectorTest_
___tuzo_sel_performSelectorTest_:
	.quad	l_.g25
	.long	4240928363                      ; 0xfcc76e6b
	.space	4

	.section	__TEXT,__cstring,cstring_literals
	.p2align	4, 0x0                          ; @.g27
l_.g27:
	.asciz	"collectionDidReachCapacity:"

	.p2align	4, 0x0                          ; @.g28
l_.g28:
	.asciz	"\n>>> \346\255\243\345\234\250\346\214\211\345\274\225\347\224\250\350\256\241\346\225\260\351\207\212\346\224\276\345\257\271\350\261\241... <<<\n"

l_.g29:                                 ; @.g29
	.asciz	"release"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_release
___tuzo_sel_release:
	.quad	l_.g29
	.long	272019070                       ; 0x1036ae7e
	.space	4

	.section	__TEXT,__cstring,cstring_literals
	.p2align	4, 0x0                          ; @.g31
l_.g31:
	.asciz	">>> \346\211\200\346\234\211 @ \345\205\263\351\224\256\345\255\227\350\257\255\346\263\225\346\265\213\350\257\225\351\241\272\345\210\251\347\273\223\346\235\237\357\274\201 <<<\n"

l_.g32:                                 ; @.g32
	.asciz	"dealloc"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_dealloc
___tuzo_sel_dealloc:
	.quad	l_.g32
	.long	3650264755                      ; 0xd9929eb3
	.space	4

	.p2align	3, 0x0                          ; @__tuzo_sel_collectionDidReachCapacity_
___tuzo_sel_collectionDidReachCapacity_:
	.quad	l_.g27
	.long	409135549                       ; 0x1862e9bd
	.space	4

	.globl	_TUZO_CLASS_$_NPDataNode        ; @"TUZO_CLASS_$_NPDataNode"
	.p2align	4, 0x0
_TUZO_CLASS_$_NPDataNode:
	.quad	l_.g56
	.quad	_TUZO_CLASS_$_NPObject
	.quad	40                              ; 0x28
	.quad	_TUZO_VTABLE_$_NPDataNode
	.quad	0
	.quad	0
	.long	0                               ; 0x0
	.space	4
	.quad	_CL_NPDataNode$IM_dealloc$A_0
	.quad	0
	.quad	0

	.section	__TEXT,__cstring,cstring_literals
	.p2align	4, 0x0                          ; @.g36
l_.g36:
	.asciz	"initWithKey:value:"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_initWithKey_value_
___tuzo_sel_initWithKey_value_:
	.quad	l_.g36
	.long	2200563993                      ; 0x8329f119
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g38:                                 ; @.g38
	.asciz	"setNextNode:"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_setNextNode_
___tuzo_sel_setNextNode_:
	.quad	l_.g38
	.long	3168125668                      ; 0xbcd5c2e4
	.space	4

	.section	__TEXT,__cstring,cstring_literals
	.p2align	4, 0x0                          ; @.g40
l_.g40:
	.asciz	"collection:didAddItem:"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_collection_didAddItem_
___tuzo_sel_collection_didAddItem_:
	.quad	l_.g40
	.long	2789472920                      ; 0xa643fa98
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g42:                                 ; @.g42
	.asciz	"key"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_key
___tuzo_sel_key:
	.quad	l_.g42
	.long	1746258028                      ; 0x6815c86c
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g44:                                 ; @.g44
	.asciz	"value"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_value
___tuzo_sel_value:
	.quad	l_.g44
	.long	1113510858                      ; 0x425ed3ca
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g46:                                 ; @.g46
	.asciz	"nextNode"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_nextNode
___tuzo_sel_nextNode:
	.quad	l_.g46
	.long	2960809204                      ; 0xb07a5cf4
	.space	4

	.section	__TEXT,__cstring,cstring_literals
	.p2align	4, 0x0                          ; @.g48
l_.g48:
	.asciz	"[\345\256\271\345\231\250\346\227\245\345\277\227] \346\255\243\345\234\250\345\260\235\350\257\225\350\247\243\346\236\220\345\212\250\346\200\201\346\214\207\344\273\244: @selector(%s)\n"

	.p2align	4, 0x0                          ; @.g49
l_.g49:
	.asciz	"[%s \346\212\245\345\221\212] \350\255\246\345\221\212\357\274\232\345\256\271\345\231\250\345\267\262\346\273\241\357\274\201\345\275\223\345\211\215\346\225\260\351\207\217: %d, \346\234\200\345\244\247\345\256\271\351\207\217: %d\n"

l_.g50:                                 ; @.g50
	.asciz	"count"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_count
___tuzo_sel_count:
	.quad	l_.g50
	.long	967958004                       ; 0x39b1ddf4
	.space	4

	.section	__TEXT,__cstring,cstring_literals
l_.g52:                                 ; @.g52
	.asciz	"maxCapacity"

	.section	__DATA,__data
	.p2align	3, 0x0                          ; @__tuzo_sel_maxCapacity
___tuzo_sel_maxCapacity:
	.quad	l_.g52
	.long	1875375221                      ; 0x6fc7f475
	.space	4

	.section	__TEXT,__cstring,cstring_literals
	.p2align	4, 0x0                          ; @.g54
l_.g54:
	.asciz	"[%s \346\212\245\345\221\212] \346\210\220\345\212\237\346\215\225\350\216\267\345\205\245\345\272\223\344\272\213\344\273\266\357\274\214\346\226\260\345\205\203\347\264\240\345\234\260\345\235\200: %p\n"

	.section	__DATA,__data
	.globl	_TUZO_VTABLE_$_NPDataNode       ; @"TUZO_VTABLE_$_NPDataNode"
	.p2align	4, 0x0
_TUZO_VTABLE_$_NPDataNode:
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
	.quad	_CL_NPDataNode$IM_dealloc$A_0
	.quad	0
	.quad	0
	.quad	0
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
	.quad	_CL_NPDataNode$IM_key$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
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
	.quad	_CL_NPDataNode$IM_initWithKey$A_2$A_value
	.quad	0
	.quad	0
	.quad	_CL_NPDataNode$IM_nextNode$A_0
	.quad	0
	.quad	0
	.quad	_CL_NPDataNode$IM_setKey$A_1
	.quad	0
	.quad	_CL_NPDataNode$IM_setNextNode$A_1
	.quad	_CL_NPDataNode$IM_setValue$A_1
	.quad	_CL_NPDataNode$IM_value$A_0

	.section	__TEXT,__cstring,cstring_literals
l_.g56:                                 ; @.g56
	.asciz	"NPDataNode"

	.section	__DATA,__data
	.globl	_TUZO_VTABLE_$_NPDataContainer  ; @"TUZO_VTABLE_$_NPDataContainer"
	.p2align	4, 0x0
_TUZO_VTABLE_$_NPDataContainer:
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
	.quad	_CL_NPDataContainer$IM_count$A_0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_NPDataContainer$IM_dealloc$A_0
	.quad	0
	.quad	0
	.quad	0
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
	.quad	_CL_NPDataContainer$IM_initWithCapacity$A_1
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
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
	.quad	_CL_NPDataContainer$IM_objectForKey$A_1
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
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
	.quad	_CL_NPDataContainer$IM_setObject$A_2$A_forKey
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	_CL_NPDataContainer$IM_delegate$A_0
	.quad	0
	.quad	0
	.quad	_CL_NPDataContainer$IM_maxCapacity$A_0
	.quad	0
	.quad	_CL_NPDataContainer$IM_performSelectorTest$A_1
	.quad	_CL_NPDataContainer$IM_setDelegate$A_1
	.quad	0
	.quad	_CL_NPDataContainer$IM_setMaxCapacity$A_1
	.quad	0
	.quad	0
	.quad	0

	.section	__TEXT,__cstring,cstring_literals
l_.g58:                                 ; @.g58
	.asciz	"NPDataContainer"

	.section	__DATA,__data
	.globl	_TUZO_VTABLE_$_NPCollectionInspector ; @"TUZO_VTABLE_$_NPCollectionInspector"
	.p2align	4, 0x0
_TUZO_VTABLE_$_NPCollectionInspector:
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
	.quad	_CL_NPCollectionInspector$IM_collectionDidReachCapacity$A_1
	.quad	_CL_NPCollectionInspector$IM_collection$A_2$A_didAddItem
	.quad	0
	.quad	0
	.quad	_CL_NPCollectionInspector$IM_initWithName$A_1
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0
	.quad	0

	.section	__TEXT,__cstring,cstring_literals
	.p2align	4, 0x0                          ; @.g60
l_.g60:
	.asciz	"NPCollectionInspector"

.subsections_via_symbols

// allow: SIZE_OK — one function per relocated form in a single page-aligned block; the page-edge
// fixture depends on its layout, so the table is not split.
// Functions the hook tests patch. Each `_lhf_<name>_end` label marks the end of `_lhf_<name>`.
// They live in their own page-aligned section followed by a guard page, so patching them never
// makes the pages of other code non-executable.
.pushsection __TEXT,__lhfix,regular,pure_instructions
.p2align 14

// x + 7, nothing relative at the entry.
.globl _lhf_plain
_lhf_plain:
    add x0, x0, #7
    ret
.globl _lhf_plain_end
_lhf_plain_end:

// x + 100 through ADR.
.globl _lhf_adr
_lhf_adr:
    adr x1, Ladr_value
    ldr x1, [x1]
    add x0, x0, x1
    ret
.p2align 3
Ladr_value:
    .quad 100
.globl _lhf_adr_end
_lhf_adr_end:

// x + 100 through ADRP.
.globl _lhf_adrp
_lhf_adrp:
    adrp x1, _lhf_data@PAGE
    add x1, x1, _lhf_data@PAGEOFF
    ldr x1, [x1]
    add x0, x0, x1
    ret
.globl _lhf_adrp_end
_lhf_adrp_end:

// Literal loads: X, W, signed W, S, D, Q and a prefetch.
.globl _lhf_ldr_x
_lhf_ldr_x:
    ldr x1, Lldr_x_value
    add x0, x0, x1
    ret
.p2align 3
Lldr_x_value:
    .quad 100
.globl _lhf_ldr_x_end
_lhf_ldr_x_end:

.globl _lhf_ldr_w
_lhf_ldr_w:
    ldr w1, Lldr_w_value
    add x0, x0, x1
    ret
Lldr_w_value:
    .long 0xfffffffb
.globl _lhf_ldr_w_end
_lhf_ldr_w_end:

.globl _lhf_ldrsw
_lhf_ldrsw:
    ldrsw x1, Lldrsw_value
    add x0, x0, x1
    ret
Lldrsw_value:
    .long -5
.globl _lhf_ldrsw_end
_lhf_ldrsw_end:

.globl _lhf_ldr_s
_lhf_ldr_s:
    ldr s1, Lldr_s_value
    fmov w1, s1
    add x0, x0, x1
    ret
Lldr_s_value:
    .long 0x41200000
.globl _lhf_ldr_s_end
_lhf_ldr_s_end:

.globl _lhf_ldr_d
_lhf_ldr_d:
    ldr d1, Lldr_d_value
    fmov x1, d1
    add x0, x0, x1
    ret
.p2align 3
Lldr_d_value:
    .quad 0x123456789
.globl _lhf_ldr_d_end
_lhf_ldr_d_end:

.globl _lhf_ldr_q
_lhf_ldr_q:
    ldr q1, Lldr_q_value
    mov x1, v1.d[1]
    add x0, x0, x1
    ret
.p2align 4
Lldr_q_value:
    .quad 1
    .quad 0x2222
.globl _lhf_ldr_q_end
_lhf_ldr_q_end:

.globl _lhf_prfm
_lhf_prfm:
    prfm pldl1keep, Lprfm_value
    add x0, x0, #4
    ret
.p2align 3
Lprfm_value:
    .quad 0
.globl _lhf_prfm_end
_lhf_prfm_end:

// x + 3 behind B at the entry.
.globl _lhf_b
_lhf_b:
    b Lb_target
    brk #1
Lb_target:
    add x0, x0, #3
    ret
.globl _lhf_b_end
_lhf_b_end:

// 55 for 0, else x + 2.
.globl _lhf_cbz
_lhf_cbz:
    cbz x0, Lcbz_zero
    add x0, x0, #2
    ret
Lcbz_zero:
    mov x0, #55
    ret
.globl _lhf_cbz_end
_lhf_cbz_end:

.globl _lhf_cbnz
_lhf_cbnz:
    cbnz x0, Lcbnz_other
    mov x0, #55
    ret
Lcbnz_other:
    add x0, x0, #2
    ret
.globl _lhf_cbnz_end
_lhf_cbnz_end:

// x + 1 when bit 3 is clear, else x + 2.
.globl _lhf_tbz
_lhf_tbz:
    tbz x0, #3, Ltbz_clear
    add x0, x0, #2
    ret
Ltbz_clear:
    add x0, x0, #1
    ret
.globl _lhf_tbz_end
_lhf_tbz_end:

// x + 1 when bit 3 is set, else x + 2.
.globl _lhf_tbnz
_lhf_tbnz:
    tbnz x0, #3, Ltbnz_set
    add x0, x0, #2
    ret
Ltbnz_set:
    add x0, x0, #1
    ret
.globl _lhf_tbnz_end
_lhf_tbnz_end:

// x + 9 behind BTI c (hint #34), which stays in place.
.globl _lhf_bti
_lhf_bti:
    hint #34
    add x0, x0, #9
    ret
.globl _lhf_bti_end
_lhf_bti_end:

// x + 9 in a frame signed with PACIBSP (hint #27) and checked with AUTIBSP (hint #31).
.globl _lhf_pac
_lhf_pac:
    hint #27
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    add x0, x0, #9
    ldp x29, x30, [sp], #16
    hint #31
    ret
.globl _lhf_pac_end
_lhf_pac_end:

// Two eight-byte functions next to each other.
.globl _lhf_neighbor_a
_lhf_neighbor_a:
    add x0, x0, #11
    ret
.globl _lhf_neighbor_a_end
_lhf_neighbor_a_end:
.globl _lhf_neighbor_b
_lhf_neighbor_b:
    add x0, x0, #12
    ret
.globl _lhf_neighbor_b_end
_lhf_neighbor_b_end:

// 55 when Z is set on entry, else x + 2. Called through _lhf_enter_flags.
.globl _lhf_bcond
_lhf_bcond:
    b.eq Lbcond_equal
    add x0, x0, #2
    ret
Lbcond_equal:
    mov x0, #55
    ret
.globl _lhf_bcond_end
_lhf_bcond_end:

// x + 41: BL at the entry, then back to the continuation in x10. Called through _lhf_enter_x10.
.globl _lhf_bl
_lhf_bl:
    bl _lhf_helper
    add x0, x0, #1
    br x10
.globl _lhf_bl_end
_lhf_bl_end:

// x + 41: BLR x1 at the entry, then back to the continuation in x10.
.globl _lhf_blr
_lhf_blr:
    blr x1
    add x0, x0, #1
    br x10
.globl _lhf_blr_end
_lhf_blr_end:

.globl _lhf_helper
_lhf_helper:
    adrp x9, _lhf_ret_seen@PAGE
    str x30, [x9, _lhf_ret_seen@PAGEOFF]
    add x0, x0, #40
    ret

// x + 14, or 15 for 0 through a part outside the function that branches back to offset 4, the
// instruction a hook replaces behind BTI.
.globl _lhf_split_into
_lhf_split_into:
    hint #34
Lsplit_into_back:
    add x0, x0, #14
    cmp x0, #14
    b.eq Lsplit_into_cold
    ret
.globl _lhf_split_into_end
_lhf_split_into_end:
Lsplit_into_cold:
    mov x0, #1
    b Lsplit_into_back

// The same results, but the outside part branches back to the first instruction a hook leaves.
.globl _lhf_split_after
_lhf_split_after:
    cbz x0, Lsplit_after_cold
Lsplit_after_back:
    add x0, x0, #14
    ret
.globl _lhf_split_after_end
_lhf_split_after_end:
Lsplit_after_cold:
    mov x0, #1
    b Lsplit_after_back

// Calls the function whose address is x, with unwind information so that a panic passes through.
.globl _lhf_calls_argument
_lhf_calls_argument:
    .cfi_startproc
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    .cfi_def_cfa w29, 16
    .cfi_offset w30, -8
    .cfi_offset w29, -16
    blr x0
    ldp x29, x30, [sp], #16
    ret
    .cfi_endproc
.globl _lhf_calls_argument_end
_lhf_calls_argument_end:

// Refused: a single instruction, presented as two bytes long.
.globl _lhf_short
_lhf_short:
    ret
.globl _lhf_short_end
_lhf_short_end:

// Refused: the loop branches back to the entry.
.globl _lhf_loop_entry
_lhf_loop_entry:
    subs x0, x0, #1
    b.ne _lhf_loop_entry
    mov x0, #5
    ret
.globl _lhf_loop_entry_end
_lhf_loop_entry_end:

// Refused: behind BTI, a later branch lands on the replaced instruction.
.globl _lhf_mid_branch
_lhf_mid_branch:
    hint #34
Lmid_branch_loop:
    add x0, x0, #1
    cmp x0, #10
    b.lt Lmid_branch_loop
    ret
.globl _lhf_mid_branch_end
_lhf_mid_branch_end:

// Refused: BLRAAZ x1, an authenticated call, cannot be moved.
.globl _lhf_auth_call
_lhf_auth_call:
    .long 0xd63f083f
    ret
.globl _lhf_auth_call_end
_lhf_auth_call_end:

// Refused: an unknown word in the branch group later in the body.
.globl _lhf_bad
_lhf_bad:
    add x0, x0, #1
    .long 0x74000000
    ret
.globl _lhf_bad_end
_lhf_bad_end:

// Runs f(x) with the flags set to nzcv: x0 = f, x1 = x, x2 = nzcv.
.globl _lhf_enter_flags
_lhf_enter_flags:
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    mov x9, x0
    mov x0, x1
    msr nzcv, x2
    blr x9
    ldp x29, x30, [sp], #16
    ret

// Runs f(x) with x1 = helper and the continuation in x10: x0 = f, x1 = x, x2 = helper.
.globl _lhf_enter_x10
_lhf_enter_x10:
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    mov x9, x0
    mov x0, x1
    mov x1, x2
    adr x10, Lenter_x10_back
    br x9
Lenter_x10_back:
    ldp x29, x30, [sp], #16
    ret

// Detour for _lhf_bcond: keeps the flags, calls _lhf_asm_original and adds 1000.
.globl _lhf_flags_detour
_lhf_flags_detour:
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    adrp x9, _lhf_asm_original@PAGE
    ldr x9, [x9, _lhf_asm_original@PAGEOFF]
    blr x9
    add x0, x0, #1000
    ldp x29, x30, [sp], #16
    ret

// Detour for _lhf_bl and _lhf_blr: runs _lhf_asm_original with its own continuation, adds 1000.
.globl _lhf_x10_detour
_lhf_x10_detour:
    mov x12, x10
    adrp x9, _lhf_asm_original@PAGE
    ldr x9, [x9, _lhf_asm_original@PAGEOFF]
    adr x10, Lx10_detour_back
    br x9
Lx10_detour_back:
    add x0, x0, #1000
    br x12

// x + 13: BTI c is the last word of a page, the replaced instruction the first of the next.
.p2align 14
.globl _lhf_page_pad
_lhf_page_pad:
    .skip 16380
.globl _lhf_page_edge
_lhf_page_edge:
    hint #34
    add x0, x0, #13
    ret
.globl _lhf_page_edge_end
_lhf_page_edge_end:

.p2align 14
.globl _lhf_guard
_lhf_guard:
    .skip 16384
.popsection

.pushsection __DATA,__const
.p2align 3
.globl _lhf_data
_lhf_data:
    .quad 100
.popsection

.pushsection __DATA,__data
.p2align 3
.globl _lhf_ret_seen
_lhf_ret_seen:
    .quad 0
.globl _lhf_asm_original
_lhf_asm_original:
    .quad 0
.popsection

// Functions the hook tests patch. Each `lhf_<name>_end` label marks the end of `lhf_<name>`.
// They live in their own page-aligned section followed by a guard page, so patching them never
// touches the pages of other code.
.pushsection .text.lyracord_hook_fixtures,"ax",@progbits
.p2align 14

// x + 7, nothing relative at the entry.
.globl lhf_plain
lhf_plain:
    push rbp
    mov rbp, rsp
    lea rax, [rdi + 7]
    pop rbp
    ret
.globl lhf_plain_end
lhf_plain_end:

// x + 100 through a RIP-relative lea.
.globl lhf_rip_lea
lhf_rip_lea:
    lea rax, [rip + lhf_data]
    mov rax, qword ptr [rax]
    add rax, rdi
    ret
.globl lhf_rip_lea_end
lhf_rip_lea_end:

// x + 100 through a RIP-relative load.
.globl lhf_rip_load
lhf_rip_load:
    mov rax, qword ptr [rip + lhf_data]
    add rax, rdi
    ret
.globl lhf_rip_load_end
lhf_rip_load_end:

// x + 1 when the RIP-relative compare with an immediate sees 100.
.globl lhf_rip_imm
lhf_rip_imm:
    cmp qword ptr [rip + lhf_data], 100
    jne .Lrip_imm_fail
    lea rax, [rdi + 1]
    ret
.Lrip_imm_fail:
    xor eax, eax
    ret
.globl lhf_rip_imm_end
lhf_rip_imm_end:

// 55 for 0, else x + 2, with a short conditional branch at the entry.
.globl lhf_jcc_short
lhf_jcc_short:
    test rdi, rdi
    jz .Ljcc_short_zero
    lea rax, [rdi + 2]
    ret
.Ljcc_short_zero:
    mov eax, 55
    ret
.globl lhf_jcc_short_end
lhf_jcc_short_end:

// The same with a near (rel32) conditional branch.
.globl lhf_jcc_near
lhf_jcc_near:
    test rdi, rdi
    .byte 0x0f, 0x84
    .long .Ljcc_near_zero - .Ljcc_near_next
.Ljcc_near_next:
    lea rax, [rdi + 2]
    ret
.Ljcc_near_zero:
    mov eax, 55
    ret
.globl lhf_jcc_near_end
lhf_jcc_near_end:

// x + 3 behind a short jump at the entry.
.globl lhf_jmp_short
lhf_jmp_short:
    .byte 0xeb, 0x03
    .byte 0xcc, 0xcc, 0xcc
    lea rax, [rdi + 3]
    ret
.globl lhf_jmp_short_end
lhf_jmp_short_end:

// x + 4 behind a near (rel32) jump at the entry.
.globl lhf_jmp_near
lhf_jmp_near:
    .byte 0xe9
    .long .Ljmp_near_target - .Ljmp_near_next
.Ljmp_near_next:
    int3
.Ljmp_near_target:
    lea rax, [rdi + 4]
    ret
.globl lhf_jmp_near_end
lhf_jmp_near_end:

// x + 40: a relative call at the entry; the helper records its return address.
.globl lhf_call_rel
lhf_call_rel:
    call lhf_helper
    add rax, rdi
    ret
.globl lhf_call_rel_end
lhf_call_rel_end:

// x + 40 through a RIP-relative indirect call at the entry.
.globl lhf_call_rip
lhf_call_rip:
    call qword ptr [rip + lhf_helper_ptr]
    add rax, rdi
    ret
.globl lhf_call_rip_end
lhf_call_rip_end:

.globl lhf_helper
lhf_helper:
    mov rax, qword ptr [rsp]
    mov qword ptr [rip + lhf_ret_seen], rax
    mov eax, 40
    ret

// x + 9 behind an endbr64 landing pad.
.globl lhf_endbr
lhf_endbr:
    endbr64
    lea rax, [rdi + 9]
    nop
    ret
.globl lhf_endbr_end
lhf_endbr_end:

// Two five-byte functions next to each other.
.globl lhf_neighbor_a
lhf_neighbor_a:
    lea rax, [rdi + 11]
    ret
.globl lhf_neighbor_a_end
lhf_neighbor_a_end:
.globl lhf_neighbor_b
lhf_neighbor_b:
    lea rax, [rdi + 12]
    ret
.globl lhf_neighbor_b_end
lhf_neighbor_b_end:

// x + 14, or 15 for 0 through a part outside the function that jumps back to offset 7, inside the
// bytes a hook replaces behind the landing pad.
.globl lhf_split_into
lhf_split_into:
    endbr64
    mov rax, rdi
.Lsplit_into_back:
    add rax, 14
    cmp rax, 14
    je .Lsplit_into_cold
    ret
.globl lhf_split_into_end
lhf_split_into_end:
.Lsplit_into_cold:
    mov eax, 1
    jmp .Lsplit_into_back

// The same results, but the outside part jumps back to offset 5, the first byte a hook leaves.
.globl lhf_split_after
lhf_split_after:
    test rdi, rdi
    jz .Lsplit_after_cold
.Lsplit_after_back:
    lea rax, [rdi + 14]
    ret
.globl lhf_split_after_end
lhf_split_after_end:
.Lsplit_after_cold:
    mov edi, 1
    jmp .Lsplit_after_back

// Calls the function whose address is x, with unwind information so that a panic passes through.
.globl lhf_calls_argument
lhf_calls_argument:
    .cfi_startproc
    push rbp
    .cfi_def_cfa_offset 16
    .cfi_offset rbp, -16
    mov rbp, rsp
    .cfi_def_cfa_register rbp
    mov rax, rdi
    call rax
    pop rbp
    .cfi_def_cfa rsp, 8
    ret
    .cfi_endproc
.globl lhf_calls_argument_end
lhf_calls_argument_end:

// Refused: two bytes long.
.globl lhf_two_byte
lhf_two_byte:
    .byte 0x97, 0xc3
.globl lhf_two_byte_end
lhf_two_byte_end:

// Refused: the loop jumps back to the entry.
.globl lhf_loop_entry
lhf_loop_entry:
    sub rdi, 1
    jnz lhf_loop_entry
    mov eax, 5
    ret
.globl lhf_loop_entry_end
lhf_loop_entry_end:

// Refused: a later jump lands inside the replaced bytes.
.globl lhf_mid_branch
lhf_mid_branch:
    xor eax, eax
.Lmid_branch_loop:
    add rax, 1
    cmp rax, rdi
    jb .Lmid_branch_loop
    ret
.globl lhf_mid_branch_end
lhf_mid_branch_end:

// Refused: jrcxz has no long form.
.globl lhf_jrcxz
lhf_jrcxz:
    jrcxz .Ljrcxz_zero
    lea rax, [rdi + 1]
    ret
.Ljrcxz_zero:
    xor eax, eax
    ret
.globl lhf_jrcxz_end
lhf_jrcxz_end:

// Refused: a call that is not the last moved instruction.
.globl lhf_call_early
lhf_call_early:
    call rsi
    lea rax, [rdi + 1]
    ret
.globl lhf_call_early_end
lhf_call_early_end:

// Refused: 0x06 is not an instruction in 64-bit mode.
.globl lhf_bad
lhf_bad:
    .byte 0x06, 0x90, 0x90, 0x90, 0x90, 0xc3
.globl lhf_bad_end
lhf_bad_end:

// x + 13, starting two bytes before a page boundary.
.p2align 14
.globl lhf_page_pad
lhf_page_pad:
    .skip 16382, 0xcc
.globl lhf_page_edge
lhf_page_edge:
    lea rax, [rdi + 13]
    ret
.globl lhf_page_edge_end
lhf_page_edge_end:

.p2align 14
.globl lhf_guard
lhf_guard:
    .skip 16384, 0xcc
.popsection

.pushsection .rodata
.p2align 3
.globl lhf_data
lhf_data:
    .quad 100
.popsection

.pushsection .data
.p2align 3
.globl lhf_helper_ptr
lhf_helper_ptr:
    .quad lhf_helper
.globl lhf_ret_seen
lhf_ret_seen:
    .quad 0
.popsection

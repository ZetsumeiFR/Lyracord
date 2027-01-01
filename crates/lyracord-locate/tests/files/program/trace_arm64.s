; Small pieces of code for the tests of the tracer, in `src/trace/tests.rs`. None of it is ever called.

    .section __TEXT,__text,regular,pure_instructions
    shared_function _trace_reads
    ldr x0, [x0]
    ret
    shared_function _trace_reads_more
    ldr x0, [x0, #8]
    ret
    shared_function _trace_keeps
    adrp x8, _ZEROED@PAGE
    str x0, [x8, _ZEROED@PAGEOFF]
    ret
    shared_function _trace_puts
    str x1, [x0]
    ret
    shared_function _trace_ends
    brk #7
    shared_function _trace_join
    cbz w2, 1f
    mov x0, x1
1:  ldr x0, [x0, #8]
    ret
    shared_function _trace_join_of_one
    mov x8, x0
    cbz w2, 1f
    mov x8, x0
1:  ldr x0, [x8, #8]
    ret
    shared_function _trace_call
    stp x29, x30, [sp, #-32]!
    str x19, [sp, #16]
    mov x19, x0
    mov x0, x1
    bl _trace_reads
    bl _trace_reads
    ldr x0, [x19, #16]
    ldr x19, [sp, #16]
    ldp x29, x30, [sp], #32
    ret
    shared_function _trace_loop
1:  ldr x8, [x0, #8]
    subs x1, x1, #1
    b.ne 1b
    ret
    shared_function _trace_loop_that_moves
1:  ldr x8, [x0], #8
    subs x1, x1, #1
    b.ne 1b
    ret
    shared_function _trace_stack
    sub sp, sp, #32
    str x0, [sp, #8]
    ldr x8, [sp, #8]
    add x8, x8, #0x38
    ldr x0, [x8, #8]
    add sp, sp, #32
    ret
    shared_function _trace_stack_somewhere
    sub sp, sp, #48
    mov x9, sp
    str x0, [x9, x1, lsl #3]
    ldr x8, [sp, #8]
    ldr x0, [x8, #8]
    add sp, sp, #48
    ret
    shared_function _trace_given
    stp x29, x30, [sp, #-32]!
    stp xzr, x0, [sp, #16]
    add x0, sp, #16
    bl _trace_reads
    ldp x29, x30, [sp], #32
    ret
    shared_function _trace_given_more
    stp x29, x30, [sp, #-32]!
    stp xzr, x0, [sp, #16]
    add x0, sp, #16
    bl _trace_reads_more
    ldp x29, x30, [sp], #32
    ret
    shared_function _trace_given_kept
    stp x29, x30, [sp, #-32]!
    stp xzr, x0, [sp, #16]
    add x0, sp, #16
    bl _trace_keeps
    ldp x29, x30, [sp], #32
    ret
    shared_function _trace_put
    stp x29, x30, [sp, #-32]!
    mov x1, x0
    add x0, sp, #16
    bl _trace_puts
    ldr x8, [sp, #16]
    ldr x0, [x8, #8]
    ldp x29, x30, [sp], #32
    ret
    shared_function _trace_memory
    str x0, [x1, #16]
    ret
    shared_function _trace_second_half
    sub sp, sp, #32
    ldr q0, [x0]
    str q0, [sp]
    ldr x8, [sp, #8]
    ldr x0, [x8, #24]
    add sp, sp, #32
    ret
    shared_function _trace_calculated
    eor x8, x0, #1
    ldr x0, [x8]
    ret
    shared_function _trace_never_back
    stp x29, x30, [sp, #-32]!
    str x19, [sp, #16]
    mov x19, x0
    cbnz w2, 1f
    mov x19, x1
    bl _trace_ends
1:  ldr x0, [x19, #8]
    ldr x19, [sp, #16]
    ldp x29, x30, [sp], #32
    ret
    shared_function _trace_two_calls
    stp x29, x30, [sp, #-32]!
    str x19, [sp, #16]
    mov x19, x1
    bl _trace_reads
    mov x0, x19
    bl _trace_reads
    ldr x19, [sp, #16]
    ldp x29, x30, [sp], #32
    ret
    shared_function _trace_hands_on
    mov x0, x2
    b _trace_reads
    shared_function _trace_in_a_circle
    cbz w0, 1f
    stp x29, x30, [sp, #-32]!
    mov x0, x1
    mov x1, x2
    bl _trace_in_a_circle
    ldp x29, x30, [sp], #32
1:  ret
    shared_function _trace_from_stack
    ldr x0, [sp]
    ret
    shared_function _trace_fraction
    fmov x0, d1
    ret
    shared_function _trace_unknown
    .long 0x04bf5029
    ret
    shared_function _trace_puts_back
    stp x29, x30, [sp, #-48]!
    stp x19, x20, [sp, #16]
    str x21, [sp, #32]
    mov x19, x2
    mov x20, x0
    ldr x21, [x0]
    mov x0, x1
    bl _trace_reads
    mov x0, x20
    mov x2, x19
    blr x21
    ldr x21, [sp, #32]
    ldp x19, x20, [sp, #16]
    ldp x29, x30, [sp], #48
    ret
    shared_function _trace_fills
    str x0, [x8]
    ret
    shared_function _trace_large_result
    stp x29, x30, [sp, #-32]!
    add x8, sp, #16
    bl _trace_fills
    ldr x8, [sp, #16]
    ldr x0, [x8, #8]
    ldp x29, x30, [sp], #32
    ret
    shared_function _trace_shifted
    sub sp, sp, #32
    ldur q0, [x0, #4]
    str q0, [sp]
    ldur x8, [sp, #4]
    ldr x0, [x8, #24]
    add sp, sp, #32
    ret
    shared_function _trace_by_memory
    ldr x8, [x0, #8]
    str x8, [x0, #16]
    ldr x9, [x0, #16]
    ldr x9, [x9, #24]
    ldr x0, [x9, #32]
    ret
    shared_function _trace_two_registers
    ldr x8, [x1]
    ldr x9, [x8, x0]
    ldr x0, [x9, #16]
    ret
    shared_function _trace_looks
    ldr x8, [x0]
    ldr x0, [x8, #64]
    ret
    shared_function _trace_looks_beside
    ldr x8, [x0, #8]
    ldr x0, [x8, #64]
    ret
    shared_function _trace_looks_deeper
    ldr x8, [x0]
    ldr x8, [x8, #8]
    ldr x0, [x8, #64]
    ret
    shared_function _trace_leads_on
    b _trace_looks_beside
    shared_function _trace_holder
    stp x29, x30, [sp, #-16]!
    bl _trace_looks_beside
    ldp x29, x30, [sp], #16
    ret
    shared_function _trace_holder_led_on
    stp x29, x30, [sp, #-16]!
    bl _trace_leads_on
    ldp x29, x30, [sp], #16
    ret
    shared_function _trace_holder_moved
    stp x29, x30, [sp, #-16]!
    add x0, x0, #8
    bl _trace_looks
    ldp x29, x30, [sp], #16
    ret
    shared_function _trace_holder_in_holder
    stp x29, x30, [sp, #-16]!
    bl _trace_looks_deeper
    ldp x29, x30, [sp], #16
    ret
    shared_function _trace_holder_on_stack
    sub sp, sp, #32
    stp x29, x30, [sp, #16]
    str x0, [sp]
    mov x0, sp
    bl _trace_looks_deeper
    ldp x29, x30, [sp, #16]
    add sp, sp, #32
    ret
    shared_function _trace_holder_unknown
    stp x29, x30, [sp, #-16]!
    blr x1
    ldp x29, x30, [sp], #16
    ret
    shared_function _trace_holder_returned
    ret
    shared_function _trace_global
    stp x29, x30, [sp, #-16]!
    adrp x8, _ZEROED@PAGE
    ldr x8, [x8, _ZEROED@PAGEOFF]
    ldr x8, [x8, #8]
    bl _trace_reads
    ldp x29, x30, [sp], #16
    ret
    shared_function _trace_index
    ldr x0, [x1, x0]
    ret
    shared_function _trace_half
    sub sp, sp, #32
    str x0, [sp]
    str wzr, [sp]
    ldr x8, [sp]
    ldr x0, [x8, #8]
    add sp, sp, #32
    ret
    shared_function _trace_kept_before
    sub sp, sp, #48
    stp x29, x30, [sp, #16]
    str x19, [sp, #32]
    mov x19, x0
    mov x0, sp
    bl _trace_keeps
    str x19, [sp]
    mov x0, #0
    bl _trace_reads
    ldr x19, [sp, #32]
    ldp x29, x30, [sp, #16]
    add sp, sp, #48
    ret
    shared_function _trace_many_names
    .rept 130
    ldr x8, [x1]
    eor x9, x9, x8
    add x1, x1, #8
    .endr
    eor x0, x0, #1
    ldr x0, [x0]
    ret
    shared_function _trace_holder_back
    stp x29, x30, [sp, #-16]!
    bl _trace_holder_returned
    ldr x0, [x0, #8]
    ldr x0, [x0, #64]
    ldp x29, x30, [sp], #16
    ret
    shared_function _trace_back_on
    b _trace_holder_returned
    shared_function _trace_back_by_another
    stp x29, x30, [sp, #-16]!
    bl _trace_back_on
    ldr x0, [x0, #64]
    ldp x29, x30, [sp], #16
    ret
    shared_function _trace_back_unused
    stp x29, x30, [sp, #-16]!
    bl _trace_holder_returned
    mov x0, #0
    mov x1, #0
    ldp x29, x30, [sp], #16
    ret
    shared_function _trace_index_reads_stack
    sub sp, sp, #32
    str x0, [sp]
    mov x9, sp
    ldr x8, [x1, x9]
    ldr x0, [x8, #8]
    add sp, sp, #32
    ret
    shared_function _trace_index_fills_stack
    sub sp, sp, #32
    mov x9, sp
    str x0, [x1, x9]
    ldr x8, [sp]
    ldr x0, [x8, #8]
    add sp, sp, #32
    ret

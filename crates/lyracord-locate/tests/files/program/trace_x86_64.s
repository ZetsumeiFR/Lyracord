# Small pieces of code for the tests of the tracer, in `src/trace/tests.rs`. None of it is ever called.

    shared_function trace_reads
    movq (%rdi), %rax
    ret
    shared_end trace_reads
    shared_function trace_reads_more
    movq 8(%rdi), %rax
    ret
    shared_end trace_reads_more
    shared_function trace_keeps
    movq %rdi, log_a(%rip)
    ret
    shared_end trace_keeps
    shared_function trace_puts
    movq %rsi, (%rdi)
    ret
    shared_end trace_puts
    shared_function trace_ends
    pushq %rax
    ud2
    shared_end trace_ends
    shared_function trace_join
    testl %edx, %edx
    je 1f
    movq %rsi, %rdi
1:  movq 8(%rdi), %rax
    ret
    shared_end trace_join
    shared_function trace_join_of_one
    movq %rdi, %rax
    testl %edx, %edx
    je 1f
    movq %rdi, %rax
1:  movq 8(%rax), %rax
    ret
    shared_end trace_join_of_one
    shared_function trace_call
    pushq %rbx
    movq %rdi, %rbx
    movq %rsi, %rdi
    call trace_reads
    call trace_reads
    movq 16(%rbx), %rax
    popq %rbx
    ret
    shared_end trace_call
    shared_function trace_loop
1:  movq 8(%rdi), %rax
    subq $1, %rsi
    jne 1b
    ret
    shared_end trace_loop
    shared_function trace_loop_that_moves
1:  movq (%rdi), %rax
    addq $8, %rdi
    subq $1, %rsi
    jne 1b
    ret
    shared_end trace_loop_that_moves
    shared_function trace_stack
    subq $24, %rsp
    movq %rdi, 8(%rsp)
    movq 8(%rsp), %rax
    addq $0x38, %rax
    movq 8(%rax), %rax
    addq $24, %rsp
    ret
    shared_end trace_stack
    shared_function trace_stack_somewhere
    subq $40, %rsp
    movq %rdi, (%rsp,%rsi,8)
    movq 8(%rsp), %rax
    movq 8(%rax), %rax
    addq $40, %rsp
    ret
    shared_end trace_stack_somewhere
    shared_function trace_given
    subq $24, %rsp
    movq %rdi, 8(%rsp)
    movq $0, (%rsp)
    movq %rsp, %rdi
    call trace_reads
    addq $24, %rsp
    ret
    shared_end trace_given
    shared_function trace_given_more
    subq $24, %rsp
    movq %rdi, 8(%rsp)
    movq %rsp, %rdi
    call trace_reads_more
    addq $24, %rsp
    ret
    shared_end trace_given_more
    shared_function trace_given_kept
    subq $24, %rsp
    movq $0, (%rsp)
    movq %rdi, 8(%rsp)
    movq %rsp, %rdi
    call trace_keeps
    addq $24, %rsp
    ret
    shared_end trace_given_kept
    shared_function trace_put
    subq $24, %rsp
    movq %rdi, %rsi
    movq %rsp, %rdi
    call trace_puts
    movq (%rsp), %rax
    movq 8(%rax), %rax
    addq $24, %rsp
    ret
    shared_end trace_put
    shared_function trace_memory
    movq %rdi, 16(%rsi)
    ret
    shared_end trace_memory
    shared_function trace_second_half
    subq $24, %rsp
    movups (%rdi), %xmm0
    movups %xmm0, (%rsp)
    movq 8(%rsp), %rax
    movq 24(%rax), %rax
    addq $24, %rsp
    ret
    shared_end trace_second_half
    shared_function trace_calculated
    xorq $1, %rdi
    movq (%rdi), %rax
    ret
    shared_end trace_calculated
    shared_function trace_never_back
    pushq %rbx
    movq %rdi, %rbx
    testl %edx, %edx
    jne 1f
    movq %rsi, %rbx
    call trace_ends
1:  movq 8(%rbx), %rax
    popq %rbx
    ret
    shared_end trace_never_back
    shared_function trace_two_calls
    pushq %rbx
    movq %rsi, %rbx
    call trace_reads
    movq %rbx, %rdi
    call trace_reads
    popq %rbx
    ret
    shared_end trace_two_calls
    shared_function trace_hands_on
    movq %rdx, %rdi
    jmp trace_reads
    shared_end trace_hands_on
    shared_function trace_in_a_circle
    testl %edi, %edi
    je 1f
    movq %rsi, %rdi
    movq %rdx, %rsi
    pushq %rax
    call trace_in_a_circle
    popq %rax
1:  ret
    shared_end trace_in_a_circle
    shared_function trace_from_stack
    movq 8(%rsp), %rax
    ret
    shared_end trace_from_stack
    shared_function trace_fraction
    movq %xmm1, %rax
    ret
    shared_end trace_fraction
    shared_function trace_unknown
    .byte 0xc5, 0xf8, 0x90, 0x07
    ret
    shared_end trace_unknown
    shared_function trace_puts_back
    pushq %rbx
    pushq %r12
    pushq %r13
    movq %rdx, %rbx
    movq %rdi, %r12
    movq (%rdi), %r13
    movq %rsi, %rdi
    call trace_reads
    movq %r12, %rdi
    movq %rbx, %rdx
    call *%r13
    popq %r13
    popq %r12
    popq %rbx
    ret
    shared_end trace_puts_back
    shared_function trace_fills
    movq %rsi, (%rdi)
    ret
    shared_end trace_fills
    shared_function trace_large_result
    subq $24, %rsp
    movq %rdi, %rsi
    movq %rsp, %rdi
    call trace_fills
    movq (%rsp), %rax
    movq 8(%rax), %rax
    addq $24, %rsp
    ret
    shared_end trace_large_result
    shared_function trace_shifted
    subq $24, %rsp
    movups 4(%rdi), %xmm0
    movups %xmm0, (%rsp)
    movq 4(%rsp), %rax
    movq 24(%rax), %rax
    addq $24, %rsp
    ret
    shared_end trace_shifted
    shared_function trace_by_memory
    movq 8(%rdi), %rax
    movq %rax, 16(%rdi)
    movq 16(%rdi), %rcx
    movq 24(%rcx), %rcx
    movq 32(%rcx), %rax
    ret
    shared_end trace_by_memory
    shared_function trace_two_registers
    movq (%rsi), %rax
    movq (%rax,%rdi), %rcx
    movq 16(%rcx), %rax
    ret
    shared_end trace_two_registers
    shared_function trace_looks
    movq (%rdi), %rax
    movq 64(%rax), %rax
    ret
    shared_end trace_looks
    shared_function trace_looks_beside
    movq 8(%rdi), %rax
    movq 64(%rax), %rax
    ret
    shared_end trace_looks_beside
    shared_function trace_looks_deeper
    movq (%rdi), %rax
    movq 8(%rax), %rax
    movq 64(%rax), %rax
    ret
    shared_end trace_looks_deeper
    shared_function trace_leads_on
    jmp trace_looks_beside
    shared_end trace_leads_on
    shared_function trace_holder
    call trace_looks_beside
    ret
    shared_end trace_holder
    shared_function trace_holder_led_on
    call trace_leads_on
    ret
    shared_end trace_holder_led_on
    shared_function trace_holder_moved
    addq $8, %rdi
    call trace_looks
    ret
    shared_end trace_holder_moved
    shared_function trace_holder_in_holder
    call trace_looks_deeper
    ret
    shared_end trace_holder_in_holder
    shared_function trace_holder_on_stack
    subq $24, %rsp
    movq %rdi, (%rsp)
    movq %rsp, %rdi
    call trace_looks_deeper
    addq $24, %rsp
    ret
    shared_end trace_holder_on_stack
    shared_function trace_holder_unknown
    call *%rsi
    ret
    shared_end trace_holder_unknown
    shared_function trace_holder_returned
    movq %rdi, %rax
    ret
    shared_end trace_holder_returned
    shared_function trace_global
    movq log_a(%rip), %rax
    movq 8(%rax), %rax
    call trace_reads
    ret
    shared_end trace_global
    shared_function trace_index
    movq (%rsi,%rdi), %rax
    ret
    shared_end trace_index
    shared_function trace_half
    subq $24, %rsp
    movq %rdi, (%rsp)
    movl $0, (%rsp)
    movq (%rsp), %rax
    movq 8(%rax), %rax
    addq $24, %rsp
    ret
    shared_end trace_half
    shared_function trace_kept_before
    pushq %rbx
    subq $16, %rsp
    movq %rdi, %rbx
    movq %rsp, %rdi
    call trace_keeps
    movq %rbx, (%rsp)
    movq $0, %rdi
    call trace_reads
    addq $16, %rsp
    popq %rbx
    ret
    shared_end trace_kept_before
    shared_function trace_many_names
    .rept 130
    movq (%rsi), %rax
    xorq %rax, %rcx
    addq $8, %rsi
    .endr
    xorq $1, %rdi
    movq (%rdi), %rax
    ret
    shared_end trace_many_names
    shared_function trace_holder_back
    call trace_holder_returned
    movq 8(%rax), %rax
    movq 64(%rax), %rax
    ret
    shared_end trace_holder_back
    shared_function trace_back_on
    jmp trace_holder_returned
    shared_end trace_back_on
    shared_function trace_back_by_another
    call trace_back_on
    movq 64(%rax), %rax
    ret
    shared_end trace_back_by_another
    shared_function trace_back_unused
    call trace_holder_returned
    movq $0, %rax
    movq $0, %rdx
    ret
    shared_end trace_back_unused
    shared_function trace_index_reads_stack
    subq $24, %rsp
    movq %rdi, (%rsp)
    movq %rsp, %rcx
    movq (%rsi,%rcx), %rax
    movq 8(%rax), %rax
    addq $24, %rsp
    ret
    shared_end trace_index_reads_stack
    shared_function trace_index_fills_stack
    subq $24, %rsp
    movq %rsp, %rcx
    movq %rdi, (%rsi,%rcx)
    movq (%rsp), %rax
    movq 8(%rax), %rax
    addq $24, %rsp
    ret
    shared_end trace_index_fills_stack

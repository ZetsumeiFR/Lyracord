# The shapes of what the sites share, as in the client for Linux. None of it is ever called.

    .macro shared_function name
    .section .text.\name,"ax",@progbits
    .p2align 4
    .globl \name
    .hidden \name
    .type \name, @function
\name:
    .cfi_startproc
    .endm
    .macro shared_end name
    .cfi_endproc
    .size \name, .-\name
    .endm

# The allocator: the system's, one layer that counts, and the two functions that everything calls.
    shared_function shared_system_allocate
    cmpq $17, %rsi
    jae 1f
    movq %rdx, %rdi
    jmp *malloc@GOTPCREL(%rip)
1:  pushq %rbx
    call *posix_memalign@GOTPCREL(%rip)
    popq %rbx
    ret
    shared_end shared_system_allocate
    shared_function shared_counter
    leaq log_a(%rip), %rax
    ret
    shared_end shared_counter
    shared_function shared_counted_allocate
    pushq %rbx
    movq %rdx, %rbx
    call shared_system_allocate
    call shared_counter
    lock addq %rbx, (%rax)
    popq %rbx
    ret
    shared_end shared_counted_allocate
    shared_function shared_allocate
    pushq %rbx
    testq %rdi, %rdi
    movq %rdi, %rdx
    leaq log_a(%rip), %rdi
    call shared_counted_allocate
    popq %rbx
    ret
    shared_end shared_allocate
    shared_function shared_counted_release
    pushq %rbx
    movq %rcx, %rbx
    movq %rsi, %rdi
    call *free@GOTPCREL(%rip)
    call shared_counter
    lock subq %rbx, (%rax)
    popq %rbx
    ret
    shared_end shared_counted_release
    shared_function shared_release
    pushq %rbx
    testq %rdi, %rdi
    movq %rsi, %rcx
    movq %rdi, %rsi
    leaq log_a(%rip), %rdi
    call shared_counted_release
    popq %rbx
    ret
    shared_end shared_release
# The same for a few callers, as the compiler makes it for one kind of value.
    shared_function shared_rare_release
    pushq %rbx
    movq %rsi, %rcx
    movq %rdi, %rsi
    leaq log_a(%rip), %rdi
    call shared_counted_release
    popq %rbx
    ret
    shared_end shared_rare_release
    shared_function shared_allocates
    .rept 1000
    call shared_allocate
    .endr
    ret
    shared_end shared_allocates
    shared_function shared_allocates_too
    call shared_allocate
    ret
    shared_end shared_allocates_too
# It also calls the inner one, as where the compiler put the outer one into its caller.
    shared_function shared_releases
    .rept 1000
    call shared_release
    .endr
    call shared_counted_release
    call shared_rare_release
    ret
    shared_end shared_releases
# A second allocation, once `getpid` is renamed to `malloc`.
    shared_function shared_own_memory
    pushq %rbx
    call *getpid@GOTPCREL(%rip)
    call *posix_memalign@GOTPCREL(%rip)
    popq %rbx
    ret
    shared_end shared_own_memory

# Instructions without an effect keep room for others, which the tests put there.
# The dispatcher: a table of methods, the platform that makes it, its queue, and what becomes of a task.
    .section .rodata.shared_texts,"a",@progbits
    .globl SHARED_BLOCKING
    .hidden SHARED_BLOCKING
SHARED_BLOCKING:
    .ascii "blocking sender returned without value"
    .globl SHARED_OTHER_BLOCKING
    .hidden SHARED_OTHER_BLOCKING
SHARED_OTHER_BLOCKING:
    .ascii "Blocking sender returned without value"
    .globl SHARED_REDRAW
    .hidden SHARED_REDRAW
SHARED_REDRAW:
    .ascii "mana-gpui: app-wide redraw"
    .globl SHARED_OTHER_REDRAW
    .hidden SHARED_OTHER_REDRAW
SHARED_OTHER_REDRAW:
    .ascii "Mana-gpui: app-wide redraw"
# It adds a task (rdx) to the queue of an urgency (esi), of which the first one is refused.
    shared_function shared_send
    pushq %rbx
    subq $16, %rsp
    movq %rdx, 8(%rsp)
    movl %esi, %ebx
    movzbl %bl, %eax
    leaq .Lshared_urgencies(%rip), %rcx
    movslq (%rcx,%rax,4), %rax
    addq %rcx, %rax
    jmp *%rax
.Lshared_refused:
    call shared_log
    ud2
.Lshared_taken:
    movq 8(%rsp), %rsi
    .byte 0x0f, 0x1f, 0x44, 0, 0
    movq %rsi, 16(%rdi)
    movq %rsi, %rax
    addq $16, %rsp
    popq %rbx
    ret
    leaq 8(%rsp), %rdi
    call shared_drop
    ud2
    shared_end shared_send
    .section .rodata.shared_urgencies,"a",@progbits
    .p2align 2
.Lshared_urgencies:
    .globl SHARED_URGENCIES
    .hidden SHARED_URGENCIES
SHARED_URGENCIES:
    .long .Lshared_refused - .Lshared_urgencies
    .long .Lshared_taken - .Lshared_urgencies
    .globl SHARED_NORMAL
    .hidden SHARED_NORMAL
SHARED_NORMAL:
    .long .Lshared_taken - .Lshared_urgencies
    .long .Lshared_taken - .Lshared_urgencies
# Other data that code uses ends the table, wherever the linker puts both.
.Lshared_behind:
    .long 1
    shared_function shared_gives_up
    leaq .Lshared_behind(%rip), %rsi
    leaq SHARED_BLOCKING(%rip), %rdi
    ud2
    shared_end shared_gives_up
    shared_function shared_in_background
    pushq %rax
    call shared_send
    popq %rax
    call shared_gives_up
    shared_end shared_in_background
    shared_function shared_wake
    ret
    shared_end shared_wake
    shared_function shared_for_interface
    pushq %rbx
    testq %rdi, %rdi
    movq %rsi, %rax
    movq 48(%rdi), %rdi
    movl %edx, %esi
    movq %rax, %rdx
    call shared_send
    .byte 0x0f, 0x1f, 0x44, 0, 0
    popq %rbx
    jmp shared_wake
    shared_end shared_for_interface
    shared_function shared_run
    movq (%rdi), %rax
    jmpq *32(%rax)
    shared_end shared_run
# The address of the task is where the argument points to, as in the whole queue.
    shared_function shared_drop
    pushq %rbx
    movq (%rdi), %rbx
    lock orq $8, 8(%rbx)
    .byte 0x66, 0x2e, 0x0f, 0x1f, 0x84, 0, 0, 0, 0, 0
    movq (%rbx), %rax
    movq 40(%rax), %rsi
    movq %rbx, %rdi
    call *16(%rax)
    lock subq $256, 8(%rbx)
    jne 1f
    movq (%rbx), %rax
    movq %rbx, %rdi
    .byte 0x0f, 0x1f, 0x40, 1
    call *24(%rax)
    .byte 0x0f, 0x1f, 0x40, 0
1:  popq %rbx
    ret
    shared_end shared_drop
    shared_function shared_noted
    movq (%rdi), %rax
    ret
    shared_end shared_noted
# What the event loop knows by its address, and the same for the other threads, which is called.
    shared_function shared_handler
    pushq %r14
    subq $16, %rsp
    movq 8(%rdi), %r14
    movq %r14, 8(%rsp)
    .byte 0x66, 0x2e, 0x0f, 0x1f, 0x84, 0, 0, 0, 0, 0
    movq 40(%r14), %rdx
    movq 48(%r14), %rdi
    movl 56(%r14), %esi
    call shared_wake
    movq %r14, %rdi
    call shared_run
    .byte 0x66, 0x0f, 0x1f, 0x84, 0, 0, 0, 0, 0
    call shared_noted
    addq $16, %rsp
    popq %r14
    ret
    leaq 8(%rsp), %rdi
    call shared_drop
    ud2
    shared_end shared_handler
    shared_function shared_worker
    pushq %r14
    subq $16, %rsp
    movq 8(%rdi), %r14
    movq %r14, 8(%rsp)
    .byte 0x66, 0x2e, 0x0f, 0x1f, 0x84, 0, 0, 0, 0, 0
    movq 40(%r14), %rdx
    movq 48(%r14), %rdi
    movl 56(%r14), %esi
    call shared_wake
    movq %r14, %rdi
    call shared_run
    .byte 0x66, 0x0f, 0x1f, 0x84, 0, 0, 0, 0, 0
    call shared_noted
    addq $16, %rsp
    popq %r14
    ret
    leaq 8(%rsp), %rdi
    call shared_drop
    ud2
    shared_end shared_worker
    shared_function shared_hand_over
    pushq %rbx
    movq %rdi, %rbx
    testq %rdi, %rdi
    lock incq (%rsi)
    movq %rsi, (%rbx)
    movq %rdx, 8(%rbx)
    popq %rbx
    ret
    shared_end shared_hand_over
    shared_function shared_platform
    pushq %rbx
    subq $32, %rsp
    leaq SHARED_HANDLERS(%rip), %rax
    movq %rax, (%rsp)
    call shared_worker
    movl $96, %edi
    movl $8, %esi
    call shared_allocate
    movq %rax, %rbx
    leaq SHARED_METHODS(%rip), %rdx
    leaq 8(%rsp), %rdi
    movq %rbx, %rsi
    call shared_hand_over
    leaq SHARED_METHODS(%rip), %rdx
    call shared_wake
    addq $32, %rsp
    popq %rbx
    ret
    shared_end shared_platform
    shared_function shared_other_gives_up
    leaq SHARED_OTHER_BLOCKING(%rip), %rdi
    ud2
    shared_end shared_other_gives_up
    shared_function shared_other_background
    call shared_other_gives_up
    shared_end shared_other_background
    .section .data.rel.ro.shared_methods,"aw",@progbits
    .p2align 3
SHARED_HANDLERS:
    .quad shared_counter, 24, 8, shared_handler
    .globl SHARED_METHODS
    .hidden SHARED_METHODS
SHARED_METHODS:
    .quad shared_counter, 80, 8, shared_log
    .globl SHARED_METHOD
    .hidden SHARED_METHOD
SHARED_METHOD:
    .quad shared_in_background
    .globl SHARED_NEXT_METHOD
    .hidden SHARED_NEXT_METHOD
SHARED_NEXT_METHOD:
    .quad shared_for_interface, shared_other_background

# The list of effects: one function that adds any, one that adds the refresh, and the redraw.
    shared_function shared_grow
    movq (%rdi), %rax
    leaq log_b(%rip), %rcx
    ret
    shared_end shared_grow
    shared_function shared_refresh
    pushq %rbx
    testq %rdi, %rdi
    leaq 288(%rdi), %rdi
    call shared_grow
    popq %rbx
    ret
    shared_end shared_refresh
    shared_function shared_queue
    pushq %rbx
    movq %rdi, %rbx
    testq %rdi, %rdi
    movq %rsi, %rax
    testl %eax, %eax
    je 1f
    leaq 288(%rbx), %rdi
    call shared_grow
1:  popq %rbx
    ret
    shared_end shared_queue
    shared_function shared_defer
    pushq %rbx
    call shared_queue
    popq %rbx
    ret
    shared_end shared_defer
    shared_function shared_log
    ret
    shared_end shared_log
    shared_function shared_redraw
    pushq %rbx
    leaq SHARED_REDRAW(%rip), %rcx
    call shared_log
    call shared_refresh
    call shared_defer
    popq %rbx
    ret
    shared_end shared_redraw
    shared_function shared_queues
    .rept 1000
    call shared_queue
    .endr
    ret
    shared_end shared_queues
    shared_function shared_other_redraw
    leaq SHARED_OTHER_REDRAW(%rip), %rcx
    ret
    shared_end shared_other_redraw

; The shapes of what the sites share, as in the client for macOS. None of it is ever called.

    .macro shared_function
    .p2align 2
    .globl $0
$0:
    .endmacro

    .section __TEXT,__text,regular,pure_instructions

; The allocator: the system's, one layer that counts, and the two functions that everything calls.
    shared_function _shared_system_allocate
    cmp x1, #17
    b.hs 1f
    mov x0, x2
    b _malloc
1:
    stp x29, x30, [sp, #-16]!
    bl _posix_memalign
    ldp x29, x30, [sp], #16
    ret
    shared_function _shared_counter
    adrp x0, _ZEROED@PAGE
    add x0, x0, _ZEROED@PAGEOFF
    ret
    shared_function _shared_counted_allocate
    stp x20, x19, [sp, #-32]!
    stp x29, x30, [sp, #16]
    mov x19, x2
    bl _shared_system_allocate
    bl _shared_counter
    ldr x8, [x0]
    add x8, x8, x19
    str x8, [x0]
    ldp x29, x30, [sp, #16]
    ldp x20, x19, [sp], #32
    ret
    shared_function _shared_allocate
    stp x29, x30, [sp, #-16]!
    cmp x0, #0
    mov x2, x0
    adrp x0, _ZEROED@PAGE
    add x0, x0, _ZEROED@PAGEOFF
    bl _shared_counted_allocate
    ldp x29, x30, [sp], #16
    ret
    shared_function _shared_counted_release
    stp x20, x19, [sp, #-32]!
    stp x29, x30, [sp, #16]
    mov x19, x3
    mov x0, x1
    bl _free
    bl _shared_counter
    ldr x8, [x0]
    sub x8, x8, x19
    str x8, [x0]
    ldp x29, x30, [sp, #16]
    ldp x20, x19, [sp], #32
    ret
    shared_function _shared_release
    stp x29, x30, [sp, #-16]!
    cmp x0, #0
    mov x3, x1
    mov x1, x0
    adrp x0, _ZEROED@PAGE
    add x0, x0, _ZEROED@PAGEOFF
    bl _shared_counted_release
    ldp x29, x30, [sp], #16
    ret
; The same for a few callers, as the compiler makes it for one kind of value.
    shared_function _shared_rare_release
    stp x29, x30, [sp, #-16]!
    mov x3, x1
    mov x1, x0
    adrp x0, _ZEROED@PAGE
    add x0, x0, _ZEROED@PAGEOFF
    bl _shared_counted_release
    ldp x29, x30, [sp], #16
    ret
    shared_function _shared_allocates
    stp x29, x30, [sp, #-16]!
    .rept 1000
    bl _shared_allocate
    .endr
    ldp x29, x30, [sp], #16
    ret
    shared_function _shared_allocates_too
    stp x29, x30, [sp, #-16]!
    bl _shared_allocate
    ldp x29, x30, [sp], #16
    ret
; It also calls the inner one, as where the compiler put the outer one into its caller.
    shared_function _shared_releases
    stp x29, x30, [sp, #-16]!
    .rept 1000
    bl _shared_release
    .endr
    bl _shared_counted_release
    bl _shared_rare_release
    ldp x29, x30, [sp], #16
    ret
; A second allocation, once `getpid` is renamed to `malloc`.
    shared_function _shared_own_memory
    stp x29, x30, [sp, #-16]!
    bl _getpid
    bl _posix_memalign
    ldp x29, x30, [sp], #16
    ret

; Hints without an effect keep room for other instructions, which the tests put there.
; The dispatcher: a table of methods, of which the second one uses the queue of the main thread.
    .section __TEXT,__const
    .globl _SHARED_BLOCKING
_SHARED_BLOCKING:
    .ascii "RealtimeAudio priority should use spawn_realtime, not dispatch"
    .globl _SHARED_OTHER_BLOCKING
_SHARED_OTHER_BLOCKING:
    .ascii "realtimeAudio priority should use spawn_realtime, not dispatch"
    .globl _SHARED_REDRAW
_SHARED_REDRAW:
    .ascii "mana-gpui: app-wide redraw"
    .globl _SHARED_OTHER_REDRAW
_SHARED_OTHER_REDRAW:
    .ascii "Mana-gpui: app-wide redraw"
    .section __TEXT,__text,regular,pure_instructions
    shared_function _shared_send
    mov w0, #1
    ret
    shared_function _shared_gives_up
    brk #1
    shared_function _shared_in_background
    stp x29, x30, [sp, #-16]!
    bl _shared_send
    adrp x0, _SHARED_BLOCKING@PAGE
    add x0, x0, _SHARED_BLOCKING@PAGEOFF
    ldp x29, x30, [sp], #16
    ret
    shared_function _shared_wake
    mov w0, #2
    ret
    shared_function _shared_for_interface
    str x1, [sp, #-16]!
    ldr x1, [sp]
    hint #0x35
    add sp, sp, #16
    adrp x0, __dispatch_main_q@GOTPAGE
    ldr x0, [x0, __dispatch_main_q@GOTPAGEOFF]
    adrp x2, _shared_handler@PAGE
    add x2, x2, _shared_handler@PAGEOFF
    b _dispatch_async_f
    shared_function _shared_run
    ldr x8, [x0]
    ldr x1, [x8, #32]
    br x1
; The address of the task is where the argument points to.
    shared_function _shared_drop
    stp x20, x19, [sp, #-32]!
    stp x29, x30, [sp, #16]
    ldr x19, [x0]
    ldr x8, [x19, #8]
    orr x8, x8, #8
    str x8, [x19, #8]
    hint #0x36
    hint #0x37
    hint #0x38
    mov x20, x19
    ldr x8, [x20], #8
    ldr x9, [x8, #16]
    ldr x1, [x8, #40]
    mov x0, x19
    blr x9
    ldr x8, [x20]
    sub x8, x8, #256
    str x8, [x20]
    cbnz x8, 1f
    ldr x8, [x19]
    ldr x1, [x8, #24]
    hint #0x3a
    mov x0, x19
    blr x1
    hint #0x39
1:
    ldp x29, x30, [sp, #16]
    ldp x20, x19, [sp], #32
    ret
    shared_function _shared_noted
    ldr x0, [x0]
    ret
; What the system calls with a task.
    shared_function _shared_handler
    stp x20, x19, [sp, #-48]!
    stp x29, x30, [sp, #16]
    mov x19, x0
    str x0, [sp, #32]
    hint #0x30
    hint #0x31
    hint #0x32
    ldp x2, x0, [x19, #40]
    ldr w1, [x19, #56]
    bl _shared_wake
    mov x0, x19
    bl _shared_run
    hint #0x33
    hint #0x34
    bl _shared_noted
    ldp x29, x30, [sp, #16]
    ldp x20, x19, [sp], #48
    ret
    add x0, sp, #32
    bl _shared_drop
    brk #1
    shared_function _shared_hand_over
    mov w0, #3
    ret
    shared_function _shared_platform
    adrp x0, _SHARED_METHODS@PAGE
    add x0, x0, _SHARED_METHODS@PAGEOFF
    ret
    shared_function _shared_other_gives_up
    brk #2
    shared_function _shared_other_background
    adrp x0, _SHARED_OTHER_BLOCKING@PAGE
    add x0, x0, _SHARED_OTHER_BLOCKING@PAGEOFF
    ret
    .section __DATA,__const
    .p2align 3
    .globl _SHARED_METHODS
_SHARED_METHODS:
    .quad _shared_counter, 0, 1, _shared_log
    .globl _SHARED_METHOD
    .alt_entry _SHARED_METHOD
_SHARED_METHOD:
    .quad _shared_in_background
    .globl _SHARED_NEXT_METHOD
    .alt_entry _SHARED_NEXT_METHOD
_SHARED_NEXT_METHOD:
    .quad _shared_for_interface, _shared_other_background
    .section __TEXT,__text,regular,pure_instructions

; The list of effects: one function that adds any, one that adds the refresh, and the redraw.
    shared_function _shared_grow
    ldr x0, [x0]
    ret
    shared_function _shared_refresh
    stp x29, x30, [sp, #-16]!
    cmp x0, #0
    add x0, x0, #288
    bl _shared_grow
    ldp x29, x30, [sp], #16
    ret
    shared_function _shared_queue
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    cmp x0, #0
    cbz w1, 1f
    add x0, x0, #288
    bl _shared_grow
1:  ldp x29, x30, [sp], #16
    ret
    shared_function _shared_defer
    stp x29, x30, [sp, #-16]!
    bl _shared_queue
    ldp x29, x30, [sp], #16
    ret
    shared_function _shared_log
    mov w0, #6
    ret
    shared_function _shared_redraw
    stp x29, x30, [sp, #-16]!
    adrp x0, _SHARED_REDRAW@PAGE
    add x0, x0, _SHARED_REDRAW@PAGEOFF
    bl _shared_log
    bl _shared_refresh
    bl _shared_defer
    ldp x29, x30, [sp], #16
    ret
    shared_function _shared_queues
    stp x29, x30, [sp, #-16]!
    .rept 1000
    bl _shared_queue
    .endr
    ldp x29, x30, [sp], #16
    ret
    shared_function _shared_other_redraw
    adrp x0, _SHARED_OTHER_REDRAW@PAGE
    add x0, x0, _SHARED_OTHER_REDRAW@PAGEOFF
    ret

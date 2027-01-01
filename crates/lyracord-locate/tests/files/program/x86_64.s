# split and split_marked are what gcc 15.2 makes of this C, with -O2 -fPIC -fno-tree-ch -fno-tracer,
# a profile (-fprofile-use) in which the value is never negative, and -fcf-protection=none, or =full
# for the marked one. Only the names of labels were changed.
#
#     int split(int value) {
#         if (value < 0) log_a = value;
#         log_b = value; log_b = value * 3; log_b = value * 5; log_b = value * 7; log_b = value ^ 11;
#         return value * 9;
#     }
#
# table and table_marked are what it makes of a loop around a switch, with -O2 -fPIC: the entry, the
# table and the cold part have gcc's form, but cases were taken out by hand.

    .section .bss.fixture_logs,"aw",@nobits
    .p2align 2
    .globl log_a
    .hidden log_a
log_a:
    .zero 4
    .globl log_b
    .hidden log_b
log_b:
    .zero 4

    .macro function name, section=.text
    .section \section,"ax",@progbits
    .p2align 4
    .globl \name
    .hidden \name
    .type \name, @function
\name:
    .cfi_startproc
    .endm
    .macro finish name
    .cfi_endproc
    .size \name, .-\name
    .endm

# The cold part comes back to offset 8.
    function split, .text.hot
    testl %edi, %edi
    js .Lsplit_3
.Lsplit_2:
    movq log_b@GOTPCREL(%rip), %rdx
    leal (%rdi,%rdi,2), %eax
    leal 0(,%rdi,8), %ecx
    subl %edi, %ecx
    movl %edi, (%rdx)
    movl %eax, (%rdx)
    leal (%rdi,%rdi,4), %eax
    movl %eax, (%rdx)
    leal (%rdi,%rdi,8), %eax
    movl %ecx, (%rdx)
    movl %edi, %ecx
    xorl $11, %ecx
    movl %ecx, (%rdx)
    ret
    finish split
    function split_cold, .text.unlikely
.Lsplit_3:
    movq log_a@GOTPCREL(%rip), %rax
    movl %edi, (%rax)
    jmp .Lsplit_2
    finish split_cold

# The same with a landing pad: the cold part comes back to offset 12.
    function split_marked, .text.hot
    endbr64
    testl %edi, %edi
    js .Lsplit_marked_3
.Lsplit_marked_2:
    movq log_b@GOTPCREL(%rip), %rdx
    leal (%rdi,%rdi,2), %eax
    leal 0(,%rdi,8), %ecx
    subl %edi, %ecx
    movl %edi, (%rdx)
    movl %eax, (%rdx)
    leal (%rdi,%rdi,4), %eax
    movl %eax, (%rdx)
    leal (%rdi,%rdi,8), %eax
    movl %ecx, (%rdx)
    movl %edi, %ecx
    xorl $11, %ecx
    movl %ecx, (%rdx)
    ret
    finish split_marked
    function split_marked_cold, .text.unlikely
.Lsplit_marked_3:
    movq log_a@GOTPCREL(%rip), %rax
    movl %edi, (%rax)
    jmp .Lsplit_marked_2
    finish split_marked_cold

    .macro switch name
.L\name\()_10:
    addq $1, %rdi
    cmpb $3, -1(%rdi)
    ja .L\name\()_18
    movzbl -1(%rdi), %eax
    movslq (%rdx,%rax,4), %rax
    addq %rdx, %rax
    jmp *%rax
    .section .rodata.\name,"a",@progbits
    .p2align 2
.L\name\()_before:
    .long 1073741824
.L\name\()_13:
    .long .L\name\()_17-.L\name\()_13
    .long .L\name\()_10-.L\name\()_13
    .long .L\name\()_16-.L\name\()_13
    .long .L\name\()_10-.L\name\()_13
    .text
.L\name\()_17:
    movq log_a@GOTPCREL(%rip), %rax
    movl $1, (%rax)
    movl $7, %eax
    ret
.L\name\()_16:
    movq log_b@GOTPCREL(%rip), %rax
    movl $2, (%rax)
    movl $9, %eax
    ret
    finish \name
    function \name\()_cold, .text.unlikely
.L\name\()_18:
    xorl %eax, %eax
    ret
    finish \name\()_cold
    .endm

# The jump table leads back to offset 7, right after the lea.
    function table
    leaq .Ltable_13(%rip), %rdx
    switch table

# The same with a landing pad: offset 11.
    function table_marked
    endbr64
    leaq .Ltable_marked_13(%rip), %rdx
    switch table_marked

# What gcc makes of this C with -O2 -fno-move-loop-invariants -fPIC -fcf-protection=none, unchanged but
# for the names of labels. The entry is the head of the loop, and three table entries lead to it.
#
#     int entry_table(const unsigned char *p) {
#         for (;;) switch (*p++) {
#             case 1: case 4: case 7: continue;
#             case 2: log_a = 2; return 5;
#             case 3: log_b = 3; return 11;
#             case 5: log_a = 5; return 17;
#             case 6: log_b = 6; return 23;
#             default: return 0;
#         }
#     }
    function entry_table
.Lentry_2:
    addq $1, %rdi
    cmpb $7, -1(%rdi)
    ja .Lentry_9
    movzbl -1(%rdi), %eax
    leaq .Lentry_4(%rip), %rdx
    movslq (%rdx,%rax,4), %rax
    addq %rdx, %rax
    jmp *%rax
    .section .rodata.entry_table,"a",@progbits
    .p2align 2
.Lentry_4:
    .long .Lentry_9-.Lentry_4
    .long .Lentry_2-.Lentry_4
    .long .Lentry_8-.Lentry_4
    .long .Lentry_7-.Lentry_4
    .long .Lentry_2-.Lentry_4
    .long .Lentry_6-.Lentry_4
    .long .Lentry_5-.Lentry_4
    .long .Lentry_2-.Lentry_4
    .text
    .p2align 4,,10
.Lentry_5:
    movq log_b@GOTPCREL(%rip), %rax
    movl $6, (%rax)
    movl $23, %eax
    ret
    .p2align 4,,10
.Lentry_8:
    movq log_a@GOTPCREL(%rip), %rax
    movl $2, (%rax)
    movl $5, %eax
    ret
    .p2align 4,,10
.Lentry_7:
    movq log_b@GOTPCREL(%rip), %rax
    movl $3, (%rax)
    movl $11, %eax
    ret
    .p2align 4,,10
.Lentry_6:
    movq log_a@GOTPCREL(%rip), %rax
    movl $5, (%rax)
    movl $17, %eax
    ret
.Lentry_9:
    xorl %eax, %eax
    ret
    finish entry_table

# From here on written by hand.

# Refers to the text in two places.
    function sends
    leaq SEND_TEXT(%rip), %rax
    call clean
    leaq SEND_TEXT(%rip), %rcx
    xorq %rcx, %rax
    ret
    finish sends
    .section .rodata.send_text,"a",@progbits
    .globl SEND_TEXT
    .hidden SEND_TEXT
SEND_TEXT:
    .ascii "lyracord fixture: sends."

# Jumps to its own entry through the address it takes of it.
    function names_itself
    nop
    leaq names_itself(%rip), %rax
    jmpq *%rax
    finish names_itself

# Calls itself, by name and through the slot of the loader.
    function recurses
    subl $1, %edi
    js .Lrecurses
    call recurses
    call *recurses@GOTPCREL(%rip)
.Lrecurses:
    ret
    finish recurses

# Entered at its entry through a table of another function.
    function dispatched
    leal (%rdi,%rdi,2), %eax
    leal 9(%rax), %eax
    leal 9(%rax), %eax
    ret
    finish dispatched
    function dispatches
    leaq .Ldispatches(%rip), %rdx
    movslq (%rdx,%rdi,4), %rax
    addq %rdx, %rax
    jmp *%rax
    ret
    finish dispatches
    .section .rodata.dispatches,"a",@progbits
    .p2align 2
.Ldispatches:
    .long dispatched-.Ldispatches
    .long clean-.Ldispatches

# Another function calls its second instruction.
    function called_inside
    nop
    leal (%rdi,%rdi,2), %eax
    leal 9(%rax), %eax
    leal 9(%rax), %eax
    ret
    finish called_inside

# Another function jumps to its byte 8 and its byte 9: only the first one matters.
    function edge
    leal (%rdi,%rdi,2), %eax
    leal 9(%rax), %eax
    nop
    nop
    nop
    leal 9(%rax), %eax
    ret
    finish edge
    function behind_edge
    nop
    nop
    nop
    leal (%rdi,%rdi,2), %eax
    leal 9(%rax), %eax
    nop
    leal 9(%rax), %eax
    ret
    finish behind_edge
    function uses_insides
    call called_inside+1
    call uses_before
    call other_user
    call uses_last
    call read_mark
    call before_switches
    testl %eax, %eax
    je edge+8
    jne behind_edge+10
    jmp behind_edge+9
    finish uses_insides

# The last of many entries leads behind the entry, and the table is far from the start of its section.
    function long_table
    nop
.Llong_table_in:
    leaq .Llong_table(%rip), %rdx
    movslq (%rdx,%rdi,4), %rax
    addq %rdx, %rax
    jmp *%rax
.Llong_table_out:
    ret
    finish long_table
    .section .rodata.long_table,"a",@progbits
    .p2align 2
    .zero 12000
.Llong_table:
    .rept 20000
    .long .Llong_table_out-.Llong_table
    .endr
    .long .Llong_table_in-.Llong_table

# A table in writable data, which is another segment than constants.
    function data_table
    nop
.Ldata_table_in:
    leaq .Ldata_table(%rip), %rdx
    movslq (%rdx,%rdi,4), %rax
    addq %rdx, %rax
    jmp *%rax
.Ldata_table_out:
    ret
    finish data_table
    .section .data.data_table,"aw",@progbits
    .p2align 2
.Ldata_table:
    .long .Ldata_table_out-.Ldata_table
    .long .Ldata_table_in-.Ldata_table


# Only the table leads to the cold part, which goes back to the entry.
    function cold_by_table
.Lcold_by_table:
    leaq .Lcold_by_table_t(%rip), %rdx
    movslq (%rdx,%rdi,4), %rax
    addq %rdx, %rax
    jmp *%rax
.Lcold_by_table_out:
    ret
    finish cold_by_table
    function cold_by_table_cold, .text.unlikely
.Lcold_by_table_cold:
    negl %edi
    jmp .Lcold_by_table
    finish cold_by_table_cold
    .section .rodata.cold_by_table,"a",@progbits
    .p2align 2
.Lcold_by_table_t:
    .long .Lcold_by_table_out-.Lcold_by_table_t
    .long .Lcold_by_table_cold-.Lcold_by_table_t

# The cold part has the table that leads back to the entry.
    function cold_with_table
.Lcold_with_table:
    subl $1, %edi
    js .Lcold_with_table_cold
    ret
    finish cold_with_table
    function cold_with_table_cold, .text.unlikely
.Lcold_with_table_cold:
    leaq .Lcold_with_table_t(%rip), %rdx
    movslq (%rdx,%rdi,4), %rax
    addq %rdx, %rax
    jmp *%rax
.Lcold_with_table_out:
    ret
    finish cold_with_table_cold
    .section .rodata.cold_with_table,"a",@progbits
    .p2align 2
.Lcold_with_table_t:
    .long .Lcold_with_table_out-.Lcold_with_table_t
    .long .Lcold_with_table-.Lcold_with_table_t

# A cold part leads to another one, which goes back to the entry.
    function cold_behind_cold
.Lcold_behind_cold:
    subl $1, %edi
    js .Lcold_behind_cold_1
    ret
    finish cold_behind_cold
    function cold_behind_cold_1, .text.unlikely
.Lcold_behind_cold_1:
    subl $1, %esi
    js .Lcold_behind_cold_2
    ret
    finish cold_behind_cold_1
    function cold_behind_cold_2, .text.unlikely
.Lcold_behind_cold_2:
    negl %edi
    jmp .Lcold_behind_cold
    finish cold_behind_cold_2

# A table of whole pointers holds the entry.
    function pointer_table
    leaq .Lpointer_table(%rip), %rdx
    jmp *(%rdx,%rdi,8)
.Lpointer_table_out:
    leal 5(%rdi), %eax
    ret
    finish pointer_table
    .section .data.rel.ro.pointer_table,"aw",@progbits
    .p2align 3
.Lpointer_table:
    .quad .Lpointer_table_out
    .quad pointer_table

# Tables that count from an address in the function, with entries before it: to the entry, and to the
# second instruction.
    .macro separate name, target
    function \name
    nop
.L\name\()_in:
    leaq .L\name\()_t(%rip), %rdx
    leaq .L\name\()_base(%rip), %rcx
    cmpl $1, %edi
    ja .L\name\()_base
    movl %edi, %eax
    movslq (%rdx,%rax,4), %rax
    addq %rcx, %rax
    jmp *%rax
.L\name\()_base:
    ret
    finish \name
    .section .rodata.\name,"a",@progbits
    .p2align 2
.L\name\()_before:
    .long 1073741824
.L\name\()_t:
    .long .L\name\()_base-.L\name\()_base
    .long \target-.L\name\()_base
    .endm
    separate base_to_entry, base_to_entry
    separate base_to_inside, .Lbase_to_inside_in
    separate base_to_rest, .Lbase_to_rest_base
# A real program has data of other code between its tables. Here it has to keep them apart.
    function uses_before
    leaq .Ltable_before(%rip), %rax
    movq .Llabels_in_object_list(%rip), %rax
    movq .Lcold_by_table_named_pointer(%rip), %rax
    movq .Lcold_named_pointer(%rip), %rax
    leaq .Lmarked_before(%rip), %rax
    leaq .Ltable_marked_before(%rip), %rax
    leaq .Lbase_to_entry_before(%rip), %rax
    leaq .Lbase_to_inside_before(%rip), %rax
    leaq .Lbase_to_rest_before(%rip), %rax
    ret
    finish uses_before

# The table counts from an address that somebody else gives.
    function unknown_base
    leaq .Lunknown_base(%rip), %rdx
    movslq (%rdx,%rdi,4), %rax
    addq %rsi, %rax
    jmp *%rax
    ret
    finish unknown_base
    .section .rodata.unknown_base,"a",@progbits
    .p2align 2
.Lunknown_base:
    .long 0
    .long 4

# Ends by calling a function it was given, or one from an object.
    function calls_back
    leal 1(%rsi), %esi
    leal 2(%rsi), %esi
    leal 3(%rsi), %esi
    jmp *%rdi
    finish calls_back
    function calls_method
    movq (%rdi), %rax
    leal 2(%rsi), %esi
    leal 3(%rsi), %esi
    jmp *24(%rax)
    finish calls_method

# Jumps by name to its own entry and behind it.
    function loops_inside
    nop
.Lloops_inside:
    subl $1, %edi
    js loops_inside
    jne .Lloops_inside
    ret
    finish loops_inside

# The next four functions are what gcc 15.2 makes of this C with -O1 -fPIC -fcf-protection=none,
# unchanged but for the names of labels. The first label is the entry each time.
#
#     int labels_from_one(const unsigned char *p, int n) {
#         static void *const table[] = {&&more, &&add, &&done};
#     more: goto *table[*p++ - 1L];
#     add:  n += 3; goto more;
#     done: return n;
#     }
#
# labels_second and labels_first do the same with a table of {number, label} and {label, number},
# distances_apart with one of {32-bit distance from `done`, number}.
    function labels_from_one
.Llabels_from_one_more:
    movq %rdi, %rdx
    addq $1, %rdi
    leaq .Llabels_from_one_t(%rip), %rax
    movzbl (%rdx), %edx
    jmp *-8(%rax,%rdx,8)
.Llabels_from_one_add:
    addl $3, %esi
    jmp .Llabels_from_one_more
.Llabels_from_one_done:
    movl %esi, %eax
    ret
    finish labels_from_one
    .section .data.rel.ro.labels_from_one,"aw",@progbits
    .p2align 3
.Llabels_from_one_t:
    .quad .Llabels_from_one_more
    .quad .Llabels_from_one_add
    .quad .Llabels_from_one_done

    function labels_second
.Llabels_second_more:
    movq %rdi, %rdx
    addq $1, %rdi
    leaq .Llabels_second_t(%rip), %rax
    movzbl (%rdx), %edx
    salq $4, %rdx
    jmp *8(%rax,%rdx)
.Llabels_second_add:
    addl $3, %esi
    jmp .Llabels_second_more
.Llabels_second_done:
    movl %esi, %eax
    ret
    finish labels_second
    .section .data.rel.ro.labels_second,"aw",@progbits
    .p2align 3
.Llabels_second_t:
    .quad 5
    .quad .Llabels_second_more
    .quad 6
    .quad .Llabels_second_add
    .quad 7
    .quad .Llabels_second_done

    function labels_first
.Llabels_first_more:
    movq %rdi, %rdx
    addq $1, %rdi
    leaq .Llabels_first_t(%rip), %rax
    movzbl (%rdx), %edx
    salq $4, %rdx
    jmp *(%rax,%rdx)
.Llabels_first_add:
    addl $3, %esi
    jmp .Llabels_first_more
.Llabels_first_done:
    movl %esi, %eax
    ret
    finish labels_first
    .section .data.rel.ro.labels_first,"aw",@progbits
    .p2align 3
.Llabels_first_t:
    .quad .Llabels_first_done
    .quad 5
    .quad .Llabels_first_add
    .quad 6
    .quad .Llabels_first_more
    .quad 7

    function distances_apart
.Ldistances_apart_more:
    movq %rdi, %rax
    addq $1, %rdi
    movzbl (%rax), %edx
    leaq .Ldistances_apart_t(%rip), %rax
    movslq (%rax,%rdx,8), %rdx
    leaq .Ldistances_apart_done(%rip), %rax
    addq %rax, %rdx
    jmp *%rdx
.Ldistances_apart_add:
    addl $3, %esi
    jmp .Ldistances_apart_more
.Ldistances_apart_done:
    movl %esi, %eax
    ret
    finish distances_apart
    .section .rodata.distances_apart,"a",@progbits
    .p2align 2
.Ldistances_apart_t:
    .long 0
    .long 1073741824
    .long .Ldistances_apart_add-.Ldistances_apart_done
    .long 1073741824
    .long .Ldistances_apart_more-.Ldistances_apart_done
    .long 1073741824

# From here on written by hand again. Each jump lacks one fact about its table.

# The first word read is no entry: the index counts from 1.
    function distances_from_one
    leaq .Ldistances_from_one_t-4(%rip), %rdx
    movslq (%rdx,%rdi,4), %rax
    addq %rdx, %rax
    jmp *%rax
.Ldistances_from_one_out:
    ret
    finish distances_from_one
    .section .rodata.distances_from_one,"a",@progbits
    .p2align 2
    .long 1073741824
.Ldistances_from_one_t:
    .long .Ldistances_from_one_out-.Ldistances_from_one_t+4
    .long distances_from_one-.Ldistances_from_one_t+4

# The distances have no sign, so they lead elsewhere than signed ones do.
    function without_sign
    leaq .Lwithout_sign_t(%rip), %rdx
    movl (%rdx,%rdi,4), %eax
    addq %rdx, %rax
    jmp *%rax
.Lwithout_sign_out:
    ret
    finish without_sign
    .section .rodata.without_sign,"a",@progbits
    .p2align 2
.Lwithout_sign_t:
    .long .Lwithout_sign_out-.Lwithout_sign_t
    .long .Lwithout_sign_out-.Lwithout_sign_t

# The table counts from the start of one of two other functions. Only one of them can be seen from the jump.
    function foreign_base
    leaq .Lforeign_base_t(%rip), %rdx
    leaq clean(%rip), %rcx
    testl %esi, %esi
    je .Lforeign_base_on
    leaq sends(%rip), %rcx
.Lforeign_base_on:
    movslq (%rdx,%rdi,4), %rax
    addq %rcx, %rax
    jmp *%rax
.Lforeign_base_out:
    ret
    finish foreign_base
    .section .rodata.foreign_base,"a",@progbits
    .p2align 2
.Lforeign_base_t:
    .long .Lforeign_base_out-sends
    .long foreign_base-clean

# The target is calculated without a table.
    function calculated
    leaq .Lcalculated_out(%rip), %rax
    shlq $4, %rdi
    subq %rdi, %rax
    jmp *%rax
.Lcalculated_out:
    ret
    finish calculated

# The target is calculated, saved on the stack, and loaded again.
    function saved_target
    leaq .Lsaved_target_t(%rip), %rdx
    leaq .Lsaved_target_out(%rip), %rcx
    movslq (%rdx,%rdi,4), %rax
    addq %rcx, %rax
    movq %rax, -8(%rsp)
    leal 3(%rsi), %esi
    movq -8(%rsp), %rax
    jmp *%rax
.Lsaved_target_out:
    ret
    finish saved_target
    .section .rodata.saved_target,"a",@progbits
    .p2align 2
.Lsaved_target_t:
    .long .Lsaved_target_out-.Lsaved_target_out
    .long .Lsaved_target_out-.Lsaved_target_out

# Two tables share the last two instructions, as gcc does to save space. Only one of them can be seen
# from there.
    function shared_end
    testl %esi, %esi
    je .Lshared_end_2
    movq (%rcx,%rdi,8), %rax
    movq %r8, %rdx
    jmp .Lshared_end_jump
.Lshared_end_2:
    leaq .Lshared_end_t(%rip), %rdx
    movslq (%rdx,%rdi,4), %rax
.Lshared_end_jump:
    addq %rdx, %rax
    jmp *%rax
.Lshared_end_out:
    ret
    finish shared_end
    .section .rodata.shared_end,"a",@progbits
    .p2align 2
.Lshared_end_t:
    .long .Lshared_end_out-.Lshared_end_t
    .long .Lshared_end_out-.Lshared_end_t

# The cold part is named by a pointer too. Its table counts from an address in it and leads back to the
# entry.
    function cold_named, .text.unlikely
.Lcold_named:
    subl $1, %edi
    js cold_named_cold
    ret
    finish cold_named
    function cold_named_cold, .text.unlikely
    leaq .Lcold_named_t(%rip), %rdx
    leaq .Lcold_named_out(%rip), %rcx
    movslq (%rdx,%rdi,4), %rax
    addq %rcx, %rax
    jmp *%rax
    .skip 16, 0x90
.Lcold_named_out:
    ret
    finish cold_named_cold
    .section .rodata.cold_named,"a",@progbits
    .p2align 2
.Lcold_named_t:
    .long .Lcold_named_out-.Lcold_named_out
    .long .Lcold_named-.Lcold_named_out
    .section .data.rel.ro.cold_named,"aw",@progbits
    .p2align 3
.Lcold_named_pointer:
    .quad cold_named_cold

# The next two are what gcc 15.2 makes of this C with -O2 -fno-gcse -fPIC -fcf-protection=none, unchanged
# but for the names of labels. The entry is a target of both.
#
#     int place_by_difference(const unsigned char *p, int n) {
#         static const void *const t[] = {&&done, &&add, &&more, &&more};
#     more:;
#         const void *const *q = t + 3; q -= *p++; goto **q;
#     add: n += 3; goto more;
#     done: return n;
#     }
#     int marked_entry(const unsigned char *p, int n) {
#         static const int t[] = {&&add - &&done, INT_MIN, &&more - &&done, &&done - &&done, &&mix - &&done};
#     more:;
#         int d = t[*p++]; if (d == INT_MIN) return -1; goto *(&&done + d);
#     add: n += 3; goto more;
#     mix: n ^= 5; goto more;
#     done: return n;
#     }
    function place_by_difference
.Lplace_2:
    movq %rdi, %rax
    leaq 24+.Lplace_t(%rip), %rdx
    addq $1, %rdi
    movzbl (%rax), %ecx
    salq $3, %rcx
    subq %rcx, %rdx
    jmp *(%rdx)
.Lplace_4:
    movl %esi, %eax
    ret
.Lplace_3:
    addl $3, %esi
    jmp .Lplace_2
    finish place_by_difference
    .section .data.rel.ro.place,"aw",@progbits
    .p2align 3
.Lplace_t:
    .quad .Lplace_4
    .quad .Lplace_3
    .quad .Lplace_2
    .quad .Lplace_2
    function marked_entry
.Lmarked_7:
    movq %rdi, %rax
    addq $1, %rdi
    movzbl (%rax), %edx
    leaq .Lmarked_t(%rip), %rax
    movslq (%rax,%rdx,4), %rdx
    cmpl $-2147483648, %edx
    je .Lmarked_12
    leaq .Lmarked_9(%rip), %rax
    addq %rax, %rdx
    jmp *%rdx
.Lmarked_9:
    movl %esi, %eax
    ret
.Lmarked_11:
    xorl $5, %esi
    jmp .Lmarked_7
.Lmarked_10:
    addl $3, %esi
    jmp .Lmarked_7
.Lmarked_12:
    movl $-1, %eax
    ret
    finish marked_entry
    .section .rodata.marked,"a",@progbits
    .p2align 2
.Lmarked_before:
    .long 1073741824
.Lmarked_t:
    .long .Lmarked_10-.Lmarked_9
    .long -2147483648
    .long .Lmarked_7-.Lmarked_9
    .long 0
    .long .Lmarked_11-.Lmarked_9

# By hand again. What the closed list accepts, each followed by forms that lack one fact.

# A label behind the first bytes that only the jump uses.
    function jumps_to_label
    leal 1(%rsi), %esi
    leal 2(%rsi), %esi
    leaq .Ljumps_to_label(%rip), %rax
    movq %rax, %rcx
    jmp *%rcx
.Ljumps_to_label:
    ret
    finish jumps_to_label

# A slot of another library.
    function calls_import
    leal 1(%rsi), %esi
    leal 2(%rsi), %esi
    leal 3(%rsi), %esi
    jmp *getpid@GOTPCREL(%rip)
    finish calls_import

# The method of a boxed object: both pointers come out of an argument.
    function calls_boxed
    movq 8(%rdi), %rax
    movq (%rdi), %rdi
    leal 3(%rsi), %esi
    jmp *24(%rax)
    finish calls_boxed

# What a call gave back.
    function calls_result
    pushq %rbx
    call clean
    popq %rbx
    leal 3(%rsi), %esi
    jmp *%rax
    finish calls_result

# An argument that was on the stack in between.
    function calls_saved
    movq %rdi, -8(%rsp)
    leal 3(%rsi), %esi
    movq -8(%rsp), %rax
    jmp *%rax
    finish calls_saved

# An argument with something added.
    function calls_moved
    leal 1(%rsi), %esi
    leal 2(%rsi), %esi
    leaq 4(%rdi), %rax
    jmp *%rax
    finish calls_moved

# An argument on one path, something else on the other.
    function calls_either
    movq %rdi, %rax
    testl %esi, %esi
    je .Lcalls_either
    leaq clean(%rip), %rax
.Lcalls_either:
    leal 3(%rsi), %esi
    jmp *%rax
    finish calls_either

# An argument, in a function that gives one of its labels away.
    function calls_back_with_label
    leal 1(%rsi), %esi
    leal 2(%rsi), %esi
    leaq .Lcalls_back_with_label(%rip), %rax
    movq %rax, 8(%rdi)
    movq (%rdi), %rcx
    jmp *%rcx
.Lcalls_back_with_label:
    ret
    finish calls_back_with_label

# A target out of a table is kept in an object, and a pointer comes out of it.
    function keeps_target
    leaq .Lkeeps_target_t(%rip), %rdx
    testl %esi, %esi
    je .Lkeeps_target
    movslq (%rdx,%rsi,4), %rax
    addq %rdx, %rax
    movq %rax, 8(%rdi)
    jmp *%rax
.Lkeeps_target:
    movq 8(%rdi), %rcx
    jmp *%rcx
.Lkeeps_target_out:
    ret
    finish keeps_target
    .section .rodata.keeps_target,"a",@progbits
    .p2align 2
.Lkeeps_target_t:
    .long .Lkeeps_target_out-.Lkeeps_target_t
    .long .Lkeeps_target_out-.Lkeeps_target_t

# The sum multiplies the distance.
    function wrong_unit
    leaq .Lwrong_unit_t(%rip), %rdx
    leaq .Lwrong_unit_out(%rip), %rcx
    movslq (%rdx,%rdi,4), %rax
    leaq (%rcx,%rax,4), %rax
    jmp *%rax
.Lwrong_unit_out:
    ret
    finish wrong_unit
    .section .rodata.wrong_unit,"a",@progbits
    .p2align 2
.Lwrong_unit_t:
    .long 0
    .long 0

# The first word leads into the middle of a function that others call.
    function table_into_other
    leaq .Ltable_into_other_t(%rip), %rdx
    movslq (%rdx,%rdi,4), %rax
    addq %rdx, %rax
    jmp *%rax
.Ltable_into_other_out:
    ret
    finish table_into_other
    .section .rodata.table_into_other,"a",@progbits
    .p2align 2
.Ltable_into_other_t:
    .long uses_before+7-.Ltable_into_other_t
    .long .Ltable_into_other_out-.Ltable_into_other_t

# The sum and the jump stand right behind the load, but are reached from elsewhere.
    function behind_a_jump
    leaq .Lbehind_a_jump_t(%rip), %rdx
    testl %esi, %esi
    je .Lbehind_a_jump_sum
    movslq (%rdx,%rdi,4), %rax
    jmp .Lbehind_a_jump_out
.Lbehind_a_jump_sum:
    addq %rdx, %rax
    jmp *%rax
.Lbehind_a_jump_out:
    ret
    finish behind_a_jump
    .section .rodata.behind_a_jump,"a",@progbits
    .p2align 2
.Lbehind_a_jump_t:
    .long .Lbehind_a_jump_out-.Lbehind_a_jump_t
    .long .Lbehind_a_jump_out-.Lbehind_a_jump_t

# A byte that is no instruction.
    function unknown_instruction
    leaq .Lunknown_instruction_t(%rip), %rdx
    movslq (%rdx,%rdi,4), %rax
    .byte 0x06
    addq %rdx, %rax
    jmp *%rax
.Lunknown_instruction_out:
    ret
    finish unknown_instruction
    .section .rodata.unknown_instruction,"a",@progbits
    .p2align 2
.Lunknown_instruction_t:
    .long .Lunknown_instruction_out-.Lunknown_instruction_t
    .long .Lunknown_instruction_out-.Lunknown_instruction_t

# The code forms an address in the middle of the table, and the entry of the function stands before it.
    function middle_of_table
    leaq .Lmiddle_of_table_t+8(%rip), %rdx
    leaq .Lmiddle_of_table_out(%rip), %rcx
    movslq (%rdx,%rdi,4), %rax
    addq %rcx, %rax
    jmp *%rax
.Lmiddle_of_table_out:
    ret
    finish middle_of_table
    .section .rodata.middle_of_table,"a",@progbits
    .p2align 2
.Lmiddle_of_table_t:
    .long middle_of_table-.Lmiddle_of_table_out
    .long 1073741824
    .long 0
    .long 0

# A pointer out of an object can be one of the labels that a list in data holds.
    function labels_in_object
    movq (%rdi), %rax
    leal 2(%rsi), %esi
    leal 3(%rsi), %esi
    jmp *(%rax)
.Llabels_in_object:
    ret
    finish labels_in_object
    .section .data.rel.ro.labels_in_object,"aw",@progbits
    .p2align 3
.Llabels_in_object_list:
    .quad labels_in_object
    .quad .Llabels_in_object

# Two functions use one table.
    function table_of_others
    leaq .Ltable_of_others_t(%rip), %rdx
    leaq .Ltable_of_others_out(%rip), %rcx
    movslq (%rdx,%rdi,4), %rax
    addq %rcx, %rax
    jmp *%rax
.Ltable_of_others_out:
    ret
    finish table_of_others
    function other_user
    leaq .Ltable_of_others_t(%rip), %rax
    ret
    finish other_user
    .section .rodata.table_of_others,"a",@progbits
    .p2align 2
.Ltable_of_others_t:
    .long 0
    .long 0

# Only the table leads to the cold part, which a pointer names too, and which goes back to the entry.
    function cold_by_table_named, .text.unlikely
.Lcold_by_table_named:
    leaq .Lcold_by_table_named_t(%rip), %rdx
    leaq .Lcold_by_table_named_out(%rip), %rcx
    movslq (%rdx,%rdi,4), %rax
    addq %rcx, %rax
    jmp *%rax
.Lcold_by_table_named_out:
    ret
    finish cold_by_table_named
    function cold_by_table_named_cold, .text.unlikely
    negl %edi
    jmp .Lcold_by_table_named
    finish cold_by_table_named_cold
    .section .rodata.cold_by_table_named,"a",@progbits
    .p2align 2
.Lcold_by_table_named_t:
    .long 0
    .long cold_by_table_named_cold-.Lcold_by_table_named_out
    .section .data.rel.ro.cold_by_table_named,"aw",@progbits
    .p2align 3
.Lcold_by_table_named_pointer:
    .quad cold_by_table_named_cold

# No path leads to the second half, as to a landing pad.
    function unreached_jump
    leal 1(%rsi), %esi
    leal 2(%rsi), %esi
    leal 3(%rsi), %esi
    ret
    jmp *%rax
    finish unreached_jump

# Jumps between two instructions, where another one hides: jmp *%rax.
    function jumps_between
    leal 1(%rsi), %esi
    leal 2(%rsi), %esi
    leal 3(%rsi), %esi
    jmp .Ljumps_between+1
.Ljumps_between:
    movl $0x9090e0ff, %eax
    ret
    finish jumps_between

# Jumps to code that no function table lists, and that jumps on.
    function jumps_outside
    leal 1(%rsi), %esi
    leal 2(%rsi), %esi
    leal 3(%rsi), %esi
    jmp .Ljumps_outside
    finish jumps_outside
    .p2align 4
.Ljumps_outside:
    jmp *%rax
    .p2align 4

# What gcc 15.2 makes of this C with -O2 -fno-gcse, shortened. The helper is made for its one caller and forms
# the place in the table itself. The third entry leads into the first bytes.
#
#     static __attribute__((noinline)) int read_middle(const int *q, int n) { w = n; return ext(q, n) + w; }
#     int middle_given_away(const unsigned char *p, int acc) {
#         static const int t[] = {&&c - &&b, &&d - &&b, &&a - &&b, &&b - &&b};
#     a: goto *(&&b + t[*p++]);
#     b: acc += 3; goto *(&&b + t[*p++]);
#     c: return acc;
#     d: return read_middle(t + 2, acc) + 1;
#     }
    function read_middle
    movl %edi, %esi
    leaq 8+.Lgiven_t(%rip), %rdi
    movl (%rdi), %eax
    addl %esi, %eax
    ret
    finish read_middle
    function middle_given_away
    subq $8, %rsp
.Lgiven_5:
    movzbl (%rdi), %ecx
    leaq .Lgiven_t(%rip), %rax
    addq $1, %rdi
    movslq (%rax,%rcx,4), %rax
    leaq .Lgiven_6(%rip), %rcx
    addq %rcx, %rax
    jmp *%rax
.Lgiven_10:
    movl %esi, %edi
    call read_middle
    addq $8, %rsp
    addl $1, %eax
    ret
.Lgiven_8:
    movl %esi, %eax
    addq $8, %rsp
    ret
    nop
.Lgiven_6:
    addl $3, %esi
    jmp .Lgiven_5
    finish middle_given_away
    .section .rodata.given,"a",@progbits
    .p2align 2
.Lgiven_t:
    .long .Lgiven_8-.Lgiven_6
    .long .Lgiven_10-.Lgiven_6
    .long .Lgiven_5-.Lgiven_6
    .long 0

# The place that a helper gets holds no entry but a mark, and the entry behind it leads into the first bytes.
    function mark_given_away
    subq $8, %rsp
.Lmark_given_away_more:
    movzbl (%rdi), %ecx
    leaq .Lmark_given_away_t(%rip), %rdx
    leaq .Lmark_given_away_done(%rip), %r8
    addq $1, %rdi
    movslq (%rdx,%rcx,4), %rax
    cmpl $1073741824, %eax
    je .Lmark_given_away_done
    addq %r8, %rax
    jmp *%rax
.Lmark_given_away_done:
    movl %esi, %eax
    addq $8, %rsp
    ret
    finish mark_given_away
    function read_mark
    leaq 4+.Lmark_given_away_t(%rip), %rdi
    movl (%rdi), %eax
    ret
    finish read_mark
    .section .rodata.mark_given_away,"a",@progbits
    .p2align 2
.Lmark_given_away_t:
    .long 0
    .long 1073741824
    .long .Lmark_given_away_more-.Lmark_given_away_done

# Two switches without a check, as Rust makes them when a type has no other values. That another switch jumps
# through a table of its own right behind the first one proves where that one ends.
    .macro switch_of_all name, index
    function \name
    movl (%rdi), %eax
    leaq .L\name\()_t(%rip), %rdx
    movslq (%rdx,%rax,4), %rax
    addq %rdx, %rax
    jmp *%rax
.L\name\()_out:
    ret
    finish \name
    .section .rodata.switches_of_all,"a",@progbits
    .p2align 2
.L\name\()_t:
    .long .L\name\()_out-.L\name\()_t
    .long .L\name\()_out-.L\name\()_t
    .endm
    function before_switches
    leaq .Lbefore_switches(%rip), %rax
    ret
    finish before_switches
    .section .rodata.switches_of_all,"a",@progbits
    .p2align 2
.Lbefore_switches:
    .long 1073741824
    switch_of_all first_switch
    switch_of_all second_switch

# Switches whose tables have four entries. Other code uses the address of the last one and means what stands
# behind the table: gcc 15.2 turns list[i - 1] in a loop into leaq -4+list(%rip), with -O1, -O2 and -O3. Only
# a check of the index proves that the table does not end there. A fifth entry would lead to the entry.
    .macro select name
    leaq .L\name\()_t(%rip), %rdx
    movslq (%rdx,%rax,4), %rax
    addq %rdx, %rax
    jmp *%rax
.L\name\()_out:
    ret
    .skip 16, 0xcc
    finish \name
    .section .rodata.\name,"a",@progbits
    .p2align 2
.L\name\()_t:
    .rept 3
    .long .L\name\()_out-.L\name\()_t
    .endr
.L\name\()_last:
    .long .L\name\()_out-.L\name\()_t
    .long \name-.L\name\()_t
    .long 1073741824
    .endm
# The index is checked, and the check holds for all of it.
    function checked_index
    cmpl $3, %edi
    ja .Lchecked_index_out
    movl %edi, %eax
    select checked_index
# The check lets the fifth entry through.
    function checked_too_far
    cmpl $5, %edi
    ja .Lchecked_too_far_out
    movl %edi, %eax
    select checked_too_far
# The upper half of the index is not checked.
    function checked_low_half
    cmpl $3, %edi
    ja .Lchecked_low_half_out
    movq %rdi, %rax
    select checked_low_half
# The check takes the index for a number with a sign.
    function checked_with_sign
    cmpl $3, %edi
    jg .Lchecked_with_sign_out
    movl %edi, %eax
    select checked_with_sign
# Another path goes around the check.
    function checked_on_one_path
    testl %esi, %esi
    je .Lchecked_on_one_path_in
    cmpl $3, %edi
    ja .Lchecked_on_one_path_out
.Lchecked_on_one_path_in:
    movl %edi, %eax
    select checked_on_one_path
# The index changes behind the check.
    function checked_before_change
    cmpl $3, %edi
    ja .Lchecked_before_change_out
    incl %edi
    movl %edi, %eax
    select checked_before_change
# The index changes between the check and the branch, by an instruction that leaves the result alone.
    function checked_before_copy
    cmpl $3, %edi
    movl %esi, %edi
    ja .Lchecked_before_copy_out
    movl %edi, %eax
    select checked_before_copy
# Something else is checked.
    function checked_other
    cmpl $3, %esi
    ja .Lchecked_other_out
    movl %edi, %eax
    select checked_other
# The branch uses another comparison.
    function checked_without_branch
    cmpl $3, %edi
    testl %esi, %esi
    ja .Lchecked_without_branch_out
    movl %edi, %eax
    select checked_without_branch
# No check: that the index is a byte says nothing about the table.
    function unchecked_index
    movzbl %dil, %eax
    nop
    select unchecked_index
    function uses_last
    leaq .Lchecked_index_last(%rip), %rax
    leaq .Lchecked_too_far_last(%rip), %rax
    leaq .Lchecked_low_half_last(%rip), %rax
    leaq .Lchecked_with_sign_last(%rip), %rax
    leaq .Lchecked_on_one_path_last(%rip), %rax
    leaq .Lchecked_before_change_last(%rip), %rax
    leaq .Lchecked_other_last(%rip), %rax
    leaq .Lchecked_before_copy_last(%rip), %rax
    leaq .Lchecked_without_branch_last(%rip), %rax
    leaq .Lunchecked_index_last(%rip), %rax
    ret
    finish uses_last

# A landing pad, and a cold part that comes back right after it.
    function marked_loop
    endbr64
.Lmarked_loop:
    subl $1, %edi
    js .Lmarked_loop_cold
    leal (%rdi,%rdi,2), %eax
    ret
    finish marked_loop
    function marked_loop_cold, .text.unlikely
.Lmarked_loop_cold:
    negl %edi
    jmp .Lmarked_loop
    finish marked_loop_cold

# A cold part that goes back to the entry itself.
    function loops_to_entry
.Lloops_to_entry:
    subl $1, %edi
    js .Lloops_to_entry_cold
    leal (%rdi,%rdi,2), %eax
    ret
    finish loops_to_entry
    function loops_to_entry_cold, .text.unlikely
.Lloops_to_entry_cold:
    negl %edi
    jmp .Lloops_to_entry
    finish loops_to_entry_cold

# Its second instruction is entered through a pointer in data.
    function pointed
    nop
    leal (%rdi,%rdi,2), %eax
    leal 9(%rax), %eax
    ret
    finish pointed
    .section .data.rel.ro.fixture_pointed,"aw",@progbits
    .p2align 3
    .globl pointer_inside
    .hidden pointer_inside
pointer_inside:
    .quad pointed + 1

# Takes the address of its own second instruction.
    function addressed
    nop
.Laddressed:
    leaq .Laddressed(%rip), %rax
    jmpq *%rax
    leaq pointer_inside(%rip), %rax
    ret
    finish addressed

# Ends before the ninth byte. The function behind it starts at offset 4.
    function short
    movl %edi, %eax
    nop
    ret
    finish short
    .globl behind_short
    .hidden behind_short
    .type behind_short, @function
behind_short:
    .cfi_startproc
    leal 5(%rdi), %eax
    leal 5(%rax), %eax
    ret
    finish behind_short

# Called and jumped to at its entry only, and read as data once.
    function clean
    leal (%rdi,%rdi,2), %eax
    leal 9(%rax), %eax
    leal 9(%rax), %eax
    ret
    finish clean
    function uses_clean
    call clean
    call behind_short
    movl clean+4(%rip), %eax
    testl %eax, %eax
    je clean
    jmp clean
    finish uses_clean

    .text
    .purgem function
    .purgem finish
    .purgem switch
    .purgem separate

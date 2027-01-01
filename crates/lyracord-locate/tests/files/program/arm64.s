; Written by hand with the same shapes as x86_64.s. Offsets are in instructions of four bytes.

    .macro function
    .p2align 2
    .globl $0
$0:
    .endmacro

    .section __TEXT,__text,regular,pure_instructions

; The cold part comes back to offset 8.
    function _split
    tbz w0, #31, Lsplit_2
    b _split_cold
Lsplit_2:
    add w0, w0, w0, lsl #1
    add w0, w0, #9
    ret
    function _split_cold
    neg w0, w0
    b Lsplit_2

; The same with a landing pad: offset 12.
    function _split_marked
    hint #34
    tbz w0, #31, Lsplit_marked_2
    b _split_marked_cold
Lsplit_marked_2:
    add w0, w0, w0, lsl #1
    ret
    function _split_marked_cold
    neg w0, w0
    b Lsplit_marked_2

; A table of 32-bit distances leads back to offset 8.
    function _table
    adrp x9, Ltable_13@PAGE
    add x9, x9, Ltable_13@PAGEOFF
Ltable_10:
    ldrb w8, [x0], #1
    and x8, x8, #1
    ldrsw x8, [x9, x8, lsl #2]
    add x8, x8, x9
    br x8
Ltable_17:
    mov w0, #7
    ret
    .section __TEXT,__const
    .p2align 2
Ltable_13:
    .long Ltable_17-Ltable_13
    .long Ltable_10-Ltable_13
    .section __TEXT,__text,regular,pure_instructions

; The same with a landing pad: offset 12.
    function _table_marked
    hint #34
    adrp x9, Ltable_marked_13@PAGE
    add x9, x9, Ltable_marked_13@PAGEOFF
Ltable_marked_10:
    ldrb w8, [x0], #1
    and x8, x8, #1
    ldrsw x8, [x9, x8, lsl #2]
    add x8, x8, x9
    br x8
Ltable_marked_17:
    mov w0, #7
    ret
    .section __TEXT,__const
    .p2align 2
Ltable_marked_13:
    .long Ltable_marked_17-Ltable_marked_13
    .long Ltable_marked_10-Ltable_marked_13
    .section __TEXT,__text,regular,pure_instructions

; The entry is the head of the loop, and a table of 32-bit distances leads to it.
    function _entry_table
Lentry_2:
    ldrb w8, [x0], #1
    and x8, x8, #1
    adrp x9, Lentry_4@PAGE
    add x9, x9, Lentry_4@PAGEOFF
    ldrsw x8, [x9, x8, lsl #2]
    add x8, x8, x9
    br x8
Lentry_9:
    mov w0, #7
    ret
    .section __TEXT,__const
    .p2align 2
Lentry_4:
    .long Lentry_9-Lentry_4
    .long Lentry_2-Lentry_4
    .section __TEXT,__text,regular,pure_instructions

; Refers to the text in two places.
    function _sends
    adrp x0, _SEND_TEXT@PAGE
    add x0, x0, _SEND_TEXT@PAGEOFF
    bl _clean
    adrp x1, _SEND_TEXT@PAGE
    add x1, x1, _SEND_TEXT@PAGEOFF
    eor x0, x0, x1
    ret
    .section __TEXT,__const
    .globl _SEND_TEXT
_SEND_TEXT:
    .ascii "lyracord fixture: sends."
    .section __TEXT,__text,regular,pure_instructions

; A small jump table that counts from the entry and leads to it.
    function _names_itself
Lnames_itself:
    adrp x10, Lnames_itself_t@PAGE
    add x10, x10, Lnames_itself_t@PAGEOFF
    adr x9, Lnames_itself
    cmp w0, #1
    b.hi Lnames_itself_out
    ldrb w8, [x10, w0, uxtw]
    add x9, x9, x8, lsl #2
    br x9
Lnames_itself_out:
    ret
    .section __TEXT,__const
Lnames_itself_t:
    .byte (Lnames_itself_out-Lnames_itself)>>2, 0
    .p2align 2
    .section __TEXT,__text,regular,pure_instructions

; Calls itself.
    function _recurses
    subs w0, w0, #1
    b.mi Lrecurses
    bl _recurses
Lrecurses:
    ret

; Entered at its entry through a table of another function.
    function _dispatched
    add w0, w0, w0, lsl #1
    add w0, w0, #9
    add w0, w0, #9
    ret
    function _dispatches
    adrp x9, Ldispatches@PAGE
    add x9, x9, Ldispatches@PAGEOFF
    ldrsw x8, [x9, x0, lsl #2]
    add x8, x8, x9
    br x8
    bl _byte_table
    bl _far_halves
    bl _byte_to_piece
    bl _place_by_product
    bl _place_by_entry
    adrp x9, _cold_named_pointer@PAGE
    ldr x9, [x9, _cold_named_pointer@PAGEOFF]
    .section __TEXT,__const
    .p2align 2
Ldispatches:
    .long _dispatched-Ldispatches
    .long _clean-Ldispatches
    .section __TEXT,__text,regular,pure_instructions

; Another function calls its second instruction.
    function _called_inside
    nop
Lcalled_inside:
    add w0, w0, #9
    add w0, w0, #9
    ret

; Another function jumps to its byte 8.
    function _edge
    nop
    nop
Ledge:
    add w0, w0, #9
    ret

; Another function jumps to its byte 12, which no hook replaces.
    function _behind_edge
    nop
    nop
    nop
Lbehind_edge:
    add w0, w0, #9
    ret
    function _uses_insides
    bl Lcalled_inside
    bl _uses_before
    bl _other_user
    bl _uses_last
    bl _read_mark
    bl _before_switches
    bl _checked_bytes
    bl _unchecked_bytes
    adrp x9, _labels_in_object_list@PAGE
    ldr x9, [x9, _labels_in_object_list@PAGEOFF]
    adrp x9, _cold_by_table_named_pointer@PAGE
    ldr x9, [x9, _cold_by_table_named_pointer@PAGEOFF]
    cbz w0, Luses_insides
    b Ledge
Luses_insides:
    b Lbehind_edge

; The last of many entries leads behind the entry, and the table is far from the start of its section.
    function _long_table
    nop
Llong_table_in:
    adrp x9, Llong_table@PAGE
    add x9, x9, Llong_table@PAGEOFF
    ldrsw x8, [x9, x0, lsl #2]
    add x8, x8, x9
    br x8
Llong_table_out:
    ret
    .section __TEXT,__const
    .p2align 2
    .zero 12000
Llong_table:
    .rept 20000
    .long Llong_table_out-Llong_table
    .endr
    .long Llong_table_in-Llong_table
    .section __TEXT,__text,regular,pure_instructions

; A table in writable data, which is another segment than constants.
    function _data_table
    nop
Ldata_table_in:
    adrp x9, Ldata_table@PAGE
    add x9, x9, Ldata_table@PAGEOFF
    ldrsw x8, [x9, x0, lsl #2]
    add x8, x8, x9
    br x8
Ldata_table_out:
    ret
    .section __DATA,__data
    .p2align 2
Ldata_table:
    .long Ldata_table_out-Ldata_table
    .long Ldata_table_in-Ldata_table
    .section __TEXT,__text,regular,pure_instructions

; Only the table leads to the cold part, which goes back to the entry.
    function _cold_by_table
    and x8, x0, #1
    adrp x9, Lcold_by_table_t@PAGE
    add x9, x9, Lcold_by_table_t@PAGEOFF
    ldrsw x8, [x9, x8, lsl #2]
    add x8, x8, x9
    br x8
Lcold_by_table_out:
    ret
    function _cold_by_table_cold
Lcold_by_table_cold:
    neg w0, w0
    b _cold_by_table
    .section __TEXT,__const
    .p2align 2
Lcold_by_table_t:
    .long Lcold_by_table_out-Lcold_by_table_t
    .long Lcold_by_table_cold-Lcold_by_table_t
    .section __TEXT,__text,regular,pure_instructions

; The cold part has the table that leads back to the entry.
    function _cold_with_table
Lcold_with_table:
    tbz w0, #31, Lcold_with_table_on
    b _cold_with_table_cold
Lcold_with_table_on:
    ret
    function _cold_with_table_cold
    adrp x9, Lcold_with_table_t@PAGE
    add x9, x9, Lcold_with_table_t@PAGEOFF
    ldrsw x8, [x9, x0, lsl #2]
    add x8, x8, x9
    br x8
Lcold_with_table_out:
    ret
    .section __TEXT,__const
    .p2align 2
Lcold_with_table_t:
    .long Lcold_with_table_out-Lcold_with_table_t
    .long Lcold_with_table-Lcold_with_table_t
    .section __TEXT,__text,regular,pure_instructions

; A cold part leads to another one, which goes back to the entry.
    function _cold_behind_cold
    tbz w0, #31, Lcold_behind_cold_on
    b _cold_behind_cold_1
Lcold_behind_cold_on:
    ret
    function _cold_behind_cold_1
    tbz w1, #31, Lcold_behind_cold_1_on
    b _cold_behind_cold_2
Lcold_behind_cold_1_on:
    ret
    function _cold_behind_cold_2
    neg w0, w0
    b _cold_behind_cold

; A table of whole pointers holds the entry.
    function _pointer_table
    adrp x9, Lpointer_table@PAGE
    add x9, x9, Lpointer_table@PAGEOFF
    ldr x8, [x9, x0, lsl #3]
    br x8
Lpointer_table_out:
    ret
    .section __DATA,__const
    .p2align 3
Lpointer_table:
    .quad Lpointer_table_out
    .quad _pointer_table
    .section __TEXT,__text,regular,pure_instructions

; Tables that count from an address in the function, with entries before it: to the entry, and to the
; second instruction.
    function _base_to_entry
Lbase_to_entry_entry:
    nop
Lbase_to_entry_in:
    adrp x9, Lbase_to_entry_t@PAGE
    add x9, x9, Lbase_to_entry_t@PAGEOFF
    adr x10, Lbase_to_entry_base
    cmp w0, #1
    b.hi Lbase_to_entry_base
    ldrsw x8, [x9, w0, uxtw #2]
    add x8, x10, x8
    br x8
Lbase_to_entry_base:
    ret
    .section __TEXT,__const
    .p2align 2
Lbase_to_entry_before:
    .long 1073741824
Lbase_to_entry_t:
    .long Lbase_to_entry_base-Lbase_to_entry_base
    .long Lbase_to_entry_entry-Lbase_to_entry_base
    .section __TEXT,__text,regular,pure_instructions

    function _base_to_inside
Lbase_to_inside_entry:
    nop
Lbase_to_inside_in:
    adrp x9, Lbase_to_inside_t@PAGE
    add x9, x9, Lbase_to_inside_t@PAGEOFF
    adr x10, Lbase_to_inside_base
    cmp w0, #1
    b.hi Lbase_to_inside_base
    ldrsw x8, [x9, w0, uxtw #2]
    add x8, x10, x8
    br x8
Lbase_to_inside_base:
    ret
    .section __TEXT,__const
    .p2align 2
Lbase_to_inside_before:
    .long 1073741824
Lbase_to_inside_t:
    .long Lbase_to_inside_base-Lbase_to_inside_base
    .long Lbase_to_inside_in-Lbase_to_inside_base
    .section __TEXT,__text,regular,pure_instructions

    function _base_to_rest
Lbase_to_rest_entry:
    nop
Lbase_to_rest_in:
    adrp x9, Lbase_to_rest_t@PAGE
    add x9, x9, Lbase_to_rest_t@PAGEOFF
    adr x10, Lbase_to_rest_base
    cmp w0, #1
    b.hi Lbase_to_rest_base
    ldrsw x8, [x9, w0, uxtw #2]
    add x8, x10, x8
    br x8
Lbase_to_rest_base:
    ret
    .section __TEXT,__const
    .p2align 2
Lbase_to_rest_before:
    .long 1073741824
Lbase_to_rest_t:
    .long Lbase_to_rest_base-Lbase_to_rest_base
    .long Lbase_to_rest_base-Lbase_to_rest_base
    .section __TEXT,__text,regular,pure_instructions

; The tables have the same form, so data of other code has to keep them apart.
    function _uses_before
    adrp x0, Laddressed_before@PAGE
    add x0, x0, Laddressed_before@PAGEOFF
    adrp x0, Laddressed_behind@PAGE
    add x0, x0, Laddressed_behind@PAGEOFF
    adrp x0, Lbyte_table_behind@PAGE
Luses_before_inside:
    add x0, x0, Lbyte_table_behind@PAGEOFF
    adrp x0, Lbase_to_entry_before@PAGE
    add x0, x0, Lbase_to_entry_before@PAGEOFF
    adrp x0, Lbase_to_inside_before@PAGE
    add x0, x0, Lbase_to_inside_before@PAGEOFF
    adrp x0, Lbase_to_rest_before@PAGE
    add x0, x0, Lbase_to_rest_before@PAGEOFF
    ret

; The table counts from an address that somebody else gives.
    function _unknown_base
    adrp x9, Lunknown_base_t@PAGE
    add x9, x9, Lunknown_base_t@PAGEOFF
    ldrsw x8, [x9, x0, lsl #2]
    add x8, x8, x1
    br x8
    .section __TEXT,__const
    .p2align 2
Lunknown_base_t:
    .long 0
    .long 4
    .section __TEXT,__text,regular,pure_instructions

; Small tables count upwards from an address behind the first bytes.
    function _byte_table
    cmp w0, #3
    b.hi Lbyte_table_base
    adrp x9, Lbyte_table@PAGE
    add x9, x9, Lbyte_table@PAGEOFF
    adr x10, Lbyte_table_base
    ldrb w8, [x9, w0, uxtw]
    add x10, x10, x8, lsl #2
    br x10
Lbyte_table_base:
    ret
    ret
    .section __TEXT,__const
Lbyte_table:
    .byte 0, 1, 0, 1
Lbyte_table_behind:
    .long 1073741824
    .p2align 2
    .section __TEXT,__text,regular,pure_instructions

; The two halves of the table's address are on different sides of a place where a branch arrives, and
; the first one is copied. The table leads to the entry.
    function _far_halves
    adrp x11, Lfar_halves_t@PAGE
    mov x9, x11
    cbz w1, Lfar_halves
    add w1, w1, #1
Lfar_halves:
    add x9, x9, Lfar_halves_t@PAGEOFF
    ldrsw x8, [x9, x0, lsl #2]
    add x8, x8, x9
    br x8
Lfar_halves_out:
    ret
    .section __TEXT,__const
    .p2align 2
Lfar_halves_t:
    .long Lfar_halves_out-Lfar_halves_t
    .long _far_halves-Lfar_halves_t
    .section __TEXT,__text,regular,pure_instructions

; Ends by calling a function it was given, or one from an object.
    function _calls_back
    add w1, w1, #1
    add w1, w1, #2
    add w1, w1, #3
    br x0
    function _calls_method
    ldr x8, [x0]
    ldr x2, [x8, #24]
    add w1, w1, #3
    br x2

; Jumps by name to its own entry and behind it.
    function _loops_inside
Lloops_inside_entry:
    nop
Lloops_inside:
    subs w0, w0, #1
    b.mi Lloops_inside_entry
    b.ne Lloops_inside
    ret

; Written by hand like the C functions of the same names in x86_64.s.
    function _labels_from_one
Llabels_from_one_more:
    adrp x9, Llabels_from_one_t@PAGE-8
    add x9, x9, Llabels_from_one_t@PAGEOFF-8
    ldrb w8, [x0], #1
    ldr x8, [x9, x8, lsl #3]
    br x8
Llabels_from_one_add:
    add w1, w1, #3
    b Llabels_from_one_more
Llabels_from_one_done:
    mov w0, w1
    ret
    .section __DATA,__const
    .p2align 3
    .quad 0
Llabels_from_one_t:
    .quad Llabels_from_one_more
    .quad Llabels_from_one_add
    .quad Llabels_from_one_done
    .section __TEXT,__text,regular,pure_instructions

    function _labels_second
Llabels_second_more:
    adrp x9, Llabels_second_t@PAGE
    add x9, x9, Llabels_second_t@PAGEOFF
    ldrb w8, [x0], #1
    add x9, x9, x8, lsl #4
    ldr x8, [x9, #8]
    br x8
Llabels_second_add:
    add w1, w1, #3
    b Llabels_second_more
Llabels_second_done:
    mov w0, w1
    ret
    .section __DATA,__const
    .p2align 3
    .quad 0
Llabels_second_t:
    .quad 5
    .quad Llabels_second_more
    .quad 6
    .quad Llabels_second_add
    .quad 7
    .quad Llabels_second_done
    .section __TEXT,__text,regular,pure_instructions

    function _labels_first
Llabels_first_more:
    adrp x9, Llabels_first_t@PAGE
    add x9, x9, Llabels_first_t@PAGEOFF
    ldrb w8, [x0], #1
    lsl x8, x8, #4
    ldr x8, [x9, x8]
    br x8
Llabels_first_add:
    add w1, w1, #3
    b Llabels_first_more
Llabels_first_done:
    mov w0, w1
    ret
    .section __DATA,__const
    .p2align 3
    .quad 0
Llabels_first_t:
    .quad Llabels_first_done
    .quad 5
    .quad Llabels_first_add
    .quad 6
    .quad Llabels_first_more
    .quad 7
    .section __TEXT,__text,regular,pure_instructions


    function _distances_apart
Ldistances_apart_more:
    adrp x9, Ldistances_apart_t@PAGE
    add x9, x9, Ldistances_apart_t@PAGEOFF
    adr x10, Ldistances_apart_done
    ldrb w8, [x0], #1
    lsl x8, x8, #3
    ldrsw x8, [x9, x8]
    add x8, x10, x8
    br x8
Ldistances_apart_done:
    ret
    .section __TEXT,__const
    .p2align 2
Ldistances_apart_t:
    .long 0
    .long 1073741824
    .long Ldistances_apart_more-Ldistances_apart_done
    .long 1073741824
    .section __TEXT,__text,regular,pure_instructions

; Each jump lacks one fact about its table.

; The first word read is no entry: the index counts from 1.
    function _distances_from_one
    adrp x9, Ldistances_from_one_t@PAGE-4
    add x9, x9, Ldistances_from_one_t@PAGEOFF-4
    ldrsw x8, [x9, x0, lsl #2]
    add x8, x8, x9
    br x8
Ldistances_from_one_out:
    ret
    .section __TEXT,__const
    .p2align 2
    .long 1073741824
Ldistances_from_one_t:
    .long Ldistances_from_one_out-Ldistances_from_one_t+4
    .long _distances_from_one-Ldistances_from_one_t+4
    .section __TEXT,__text,regular,pure_instructions

; The distances have no sign, so they lead elsewhere than signed ones do.
    function _without_sign
    adrp x9, Lwithout_sign_t@PAGE
    add x9, x9, Lwithout_sign_t@PAGEOFF
    adr x10, Lwithout_sign_out
    ldr w8, [x9, x0, lsl #2]
    add x8, x10, x8
    br x8
Lwithout_sign_out:
    ret
    .section __TEXT,__const
    .p2align 2
Lwithout_sign_t:
    .long 0
    .long 0
    .section __TEXT,__text,regular,pure_instructions

; The table counts from the start of one of two other functions. Only one of them can be seen from the jump.
    function _foreign_base
    adrp x9, Lforeign_base_t@PAGE
    add x9, x9, Lforeign_base_t@PAGEOFF
    adrp x10, _clean@PAGE
    add x10, x10, _clean@PAGEOFF
    cbz w1, Lforeign_base_on
    adrp x10, _sends@PAGE
    add x10, x10, _sends@PAGEOFF
Lforeign_base_on:
    ldrsw x8, [x9, x0, lsl #2]
    add x8, x10, x8
    br x8
Lforeign_base_out:
    ret
    .section __TEXT,__const
    .p2align 2
Lforeign_base_t:
    .long Lforeign_base_out-_sends
    .long _foreign_base-_clean
    .section __TEXT,__text,regular,pure_instructions

; The target is calculated without a table.
    function _calculated
    nop
    nop
    nop
    adr x8, Lcalculated_out
    sub x8, x8, x0, lsl #2
    br x8
Lcalculated_out:
    ret

; The target is calculated, saved on the stack, and loaded again.
    function _saved_target
    adrp x9, Lsaved_target_t@PAGE
    add x9, x9, Lsaved_target_t@PAGEOFF
    adr x10, Lsaved_target_out
    ldrsw x8, [x9, x0, lsl #2]
    add x8, x10, x8
    str x8, [sp, #-16]
    add w1, w1, #3
    ldur x8, [sp, #-16]
    br x8
Lsaved_target_out:
    ret
    .section __TEXT,__const
    .p2align 2
Lsaved_target_t:
    .long 0
    .long 0
    .section __TEXT,__text,regular,pure_instructions

; Two tables share the last two instructions. Only one of them can be seen from there.
    function _shared_end
    cbz w1, Lshared_end_2
    ldr x8, [x3, x0, lsl #3]
    mov x9, x4
    b Lshared_end_jump
Lshared_end_2:
    adrp x9, Lshared_end_t@PAGE
    add x9, x9, Lshared_end_t@PAGEOFF
    ldrsw x8, [x9, x0, lsl #2]
Lshared_end_jump:
    add x8, x8, x9
    br x8
Lshared_end_out:
    ret
    .section __TEXT,__const
    .p2align 2
Lshared_end_t:
    .long Lshared_end_out-Lshared_end_t
    .long Lshared_end_out-Lshared_end_t
    .section __TEXT,__text,regular,pure_instructions

; The cold part is named by a pointer too. Its table counts from an address in it and leads back to the
; entry.
    function _cold_named
Lcold_named:
    tbz w0, #31, Lcold_named_on
    b _cold_named_cold
Lcold_named_on:
    ret
    function _cold_named_cold
    adrp x9, Lcold_named_t@PAGE
    add x9, x9, Lcold_named_t@PAGEOFF
    adr x10, Lcold_named_out
    ldrsw x8, [x9, x0, lsl #2]
    add x8, x10, x8
    br x8
Lcold_named_out:
    ret
    .section __TEXT,__const
    .p2align 2
Lcold_named_t:
    .long Lcold_named_out-Lcold_named_out
    .long Lcold_named-Lcold_named_out
    .section __TEXT,__text,regular,pure_instructions
    .section __DATA,__const
    .p2align 3
    .globl _cold_named_pointer
_cold_named_pointer:
    .quad _cold_named_cold
    .section __TEXT,__text,regular,pure_instructions

; A small table leads to the piece right behind the function, which goes back to the entry.
    function _byte_to_piece
    adrp x9, Lbyte_to_piece_t@PAGE
    add x9, x9, Lbyte_to_piece_t@PAGEOFF
    adr x10, Lbyte_to_piece_base
    ldrb w8, [x9, x0]
    add x10, x10, x8, lsl #2
    br x10
Lbyte_to_piece_base:
    ret
    ret
    ret
    ret
    ret
    ret
    ret
    ret
    function _byte_to_piece_cold
    .no_dead_strip _byte_to_piece_cold
    neg w0, w0
    b _byte_to_piece
    .section __TEXT,__const
Lbyte_to_piece_t:
    .byte 0, 8
    .p2align 2
    .section __TEXT,__text,regular,pure_instructions

; A place in a table of labels that is calculated: by a difference, by a product for structures of 24 bytes,
; and with an index that came out of another table. The entry is a label each time.
    function _place_by_difference
Lplace_by_difference_more:
    adrp x9, Lplace_by_difference_t@PAGE
    add x9, x9, Lplace_by_difference_t@PAGEOFF
    ldrb w8, [x0], #1
    sub x9, x9, x8, lsl #3
    ldr x8, [x9, #24]
    br x8
Lplace_by_difference_add:
    add w1, w1, #3
    b Lplace_by_difference_more
Lplace_by_difference_done:
    mov w0, w1
    ret
    .section __DATA,__const
    .p2align 3
Lplace_by_difference_t:
    .quad Lplace_by_difference_done
    .quad Lplace_by_difference_add
    .quad Lplace_by_difference_more
    .quad Lplace_by_difference_more
    .section __TEXT,__text,regular,pure_instructions
    function _place_by_product
Lplace_by_product_more:
    adrp x9, Lplace_by_product_t@PAGE
    add x9, x9, Lplace_by_product_t@PAGEOFF
    ldrb w8, [x0], #1
    mov w10, #24
    madd x9, x8, x10, x9
    ldr x8, [x9, #16]
    br x8
Lplace_by_product_add:
    add w1, w1, #3
    b Lplace_by_product_more
Lplace_by_product_done:
    mov w0, w1
    ret
    .section __DATA,__const
    .p2align 3
Lplace_by_product_t:
    .quad 1, 2, Lplace_by_product_done
    .quad 1, 2, Lplace_by_product_add
    .quad 1, 2, Lplace_by_product_more
    .section __TEXT,__text,regular,pure_instructions
    function _place_by_entry
Lplace_by_entry_more:
    adrp x9, Lplace_by_entry_t@PAGE
    add x9, x9, Lplace_by_entry_t@PAGEOFF
    ldrb w8, [x0], #1
    ldrb w8, [x2, x8]
    add x9, x9, x8, lsl #3
    ldr x8, [x9]
    br x8
Lplace_by_entry_add:
    add w1, w1, #3
    b Lplace_by_entry_more
Lplace_by_entry_done:
    mov w0, w1
    ret
    .section __DATA,__const
    .p2align 3
Lplace_by_entry_t:
    .quad Lplace_by_entry_done
    .quad Lplace_by_entry_add
    .quad Lplace_by_entry_more
    .section __TEXT,__text,regular,pure_instructions

; An entry that marks an error stands before the one that leads to the entry of the function.
    function _marked_entry
Lmarked_entry_more:
    adrp x9, Lmarked_entry_t@PAGE
    add x9, x9, Lmarked_entry_t@PAGEOFF
    adr x10, Lmarked_entry_done
    ldrb w8, [x0], #1
    ldrsw x8, [x9, x8, lsl #2]
    tbnz w8, #30, Lmarked_entry_done
    add x8, x10, x8
    br x8
Lmarked_entry_add:
    add w1, w1, #3
    b Lmarked_entry_more
Lmarked_entry_done:
    mov w0, w1
    ret
    .section __TEXT,__const
    .p2align 2
Lmarked_entry_t:
    .long Lmarked_entry_add-Lmarked_entry_done
    .long 1073741824
    .long Lmarked_entry_more-Lmarked_entry_done
    .long 0
    .section __TEXT,__text,regular,pure_instructions

; What the closed list accepts, each followed by forms that lack one fact.

; A label behind the first bytes that only the jump uses.
    function _jumps_to_label
    nop
    nop
    adr x8, Ljumps_to_label
    mov x9, x8
    br x9
Ljumps_to_label:
    ret

; A slot of another library.
    function _calls_import
    nop
    nop
    adrp x16, _getpid@GOTPAGE
    ldr x16, [x16, _getpid@GOTPAGEOFF]
    br x16

; The method of a boxed object: both pointers come out of an argument.
    function _calls_boxed
    ldp x0, x8, [x0]
    ldr x2, [x8, #24]
    add w1, w1, #3
    br x2

; What a call gave back.
    function _calls_result
    stp x29, x30, [sp, #-16]!
    bl _clean
    ldp x29, x30, [sp], #16
    br x0

; An argument that was on the stack in between.
    function _calls_saved
    str x0, [sp, #-16]
    add w1, w1, #3
    ldur x8, [sp, #-16]
    br x8

; An argument with something added.
    function _calls_moved
    nop
    nop
    add x8, x0, #4
    br x8

; An argument on one path, something else on the other.
    function _calls_either
    mov x8, x0
    cbz w1, Lcalls_either
    adrp x8, _clean@PAGE
    add x8, x8, _clean@PAGEOFF
Lcalls_either:
    add w1, w1, #3
    br x8

; An argument, in a function that gives one of its labels away.
    function _calls_back_with_label
    nop
    nop
    adr x8, Lcalls_back_with_label
    str x8, [x0, #8]
    ldr x9, [x0]
    br x9
Lcalls_back_with_label:
    ret

; A target out of a table is kept in an object, and a pointer comes out of it.
    function _keeps_target
    adrp x9, Lkeeps_target_t@PAGE
    add x9, x9, Lkeeps_target_t@PAGEOFF
    cbz w1, Lkeeps_target
    ldrsw x8, [x9, x1, lsl #2]
    add x8, x8, x9
    str x8, [x0, #8]
    br x8
Lkeeps_target:
    ldr x10, [x0, #8]
    br x10
Lkeeps_target_out:
    ret
    .section __TEXT,__const
    .p2align 2
Lkeeps_target_t:
    .long Lkeeps_target_out-Lkeeps_target_t
    .long Lkeeps_target_out-Lkeeps_target_t
    .section __TEXT,__text,regular,pure_instructions

; The sum multiplies the distance.
    function _wrong_unit
    adrp x9, Lwrong_unit_t@PAGE
    add x9, x9, Lwrong_unit_t@PAGEOFF
    adr x10, Lwrong_unit_out
    ldrsw x8, [x9, x0, lsl #2]
    add x8, x10, x8, lsl #2
    br x8
Lwrong_unit_out:
    ret
    .section __TEXT,__const
    .p2align 2
Lwrong_unit_t:
    .long 0
    .long 0
    .section __TEXT,__text,regular,pure_instructions

; The first word leads into the middle of a function that others call.
    function _table_into_other
    adrp x9, Ltable_into_other_t@PAGE
    add x9, x9, Ltable_into_other_t@PAGEOFF
    ldrsw x8, [x9, x0, lsl #2]
    add x8, x8, x9
    br x8
Ltable_into_other_out:
    ret
    .section __TEXT,__const
    .p2align 2
Ltable_into_other_t:
    .long Luses_before_inside-Ltable_into_other_t
    .long Ltable_into_other_out-Ltable_into_other_t
    .section __TEXT,__text,regular,pure_instructions

; The sum and the jump stand right behind the load, but are reached from elsewhere.
    function _behind_a_jump
    adrp x9, Lbehind_a_jump_t@PAGE
    add x9, x9, Lbehind_a_jump_t@PAGEOFF
    cbz w1, Lbehind_a_jump_sum
    ldrsw x8, [x9, x0, lsl #2]
    b Lbehind_a_jump_out
Lbehind_a_jump_sum:
    add x8, x8, x9
    br x8
Lbehind_a_jump_out:
    ret
    .section __TEXT,__const
    .p2align 2
Lbehind_a_jump_t:
    .long Lbehind_a_jump_out-Lbehind_a_jump_t
    .long Lbehind_a_jump_out-Lbehind_a_jump_t
    .section __TEXT,__text,regular,pure_instructions

; An instruction that is not known, and that changes the register of the table: rdvl x9, #1.
    function _unknown_instruction
    adrp x9, Lunknown_instruction_t@PAGE
    add x9, x9, Lunknown_instruction_t@PAGEOFF
    .long 0x04bf5029
    ldrsw x8, [x9, x0, lsl #2]
    add x8, x8, x9
    br x8
Lunknown_instruction_out:
    ret
    .section __TEXT,__const
    .p2align 2
Lunknown_instruction_t:
    .long Lunknown_instruction_out-Lunknown_instruction_t
    .long Lunknown_instruction_out-Lunknown_instruction_t
    .section __TEXT,__text,regular,pure_instructions

; The code forms an address in the middle of the table, and the entry of the function stands before it.
    function _middle_of_table
Lmiddle_of_table:
    adrp x9, Lmiddle_of_table_t@PAGE+8
    add x9, x9, Lmiddle_of_table_t@PAGEOFF+8
    adr x10, Lmiddle_of_table_out
    ldrsw x8, [x9, x0, lsl #2]
    add x8, x10, x8
    br x8
Lmiddle_of_table_out:
    ret
    .section __TEXT,__const
    .p2align 2
Lmiddle_of_table_t:
    .long Lmiddle_of_table-Lmiddle_of_table_out
    .long 1073741824
    .long 0
    .long 0
    .section __TEXT,__text,regular,pure_instructions

; A pointer out of an object can be one of the labels that a list in data holds.
    function _labels_in_object
    nop
    ldr x8, [x0]
    ldr x9, [x8]
    br x9
Llabels_in_object:
    ret
    .section __DATA,__const
    .p2align 3
    .globl _labels_in_object_list
_labels_in_object_list:
    .quad _labels_in_object
    .quad Llabels_in_object
    .section __TEXT,__text,regular,pure_instructions

; Two functions use one table.
    function _table_of_others
    adrp x9, Ltable_of_others_t@PAGE
    add x9, x9, Ltable_of_others_t@PAGEOFF
    adr x10, Ltable_of_others_out
    ldrsw x8, [x9, x0, lsl #2]
    add x8, x10, x8
    br x8
Ltable_of_others_out:
    ret
    function _other_user
    adrp x0, Ltable_of_others_t@PAGE
    add x0, x0, Ltable_of_others_t@PAGEOFF
    ret
    .section __TEXT,__const
    .p2align 2
Ltable_of_others_t:
    .long 0
    .long 0
    .section __TEXT,__text,regular,pure_instructions

; Only the table leads to the cold part, which a pointer names too, and which goes back to the entry.
    function _cold_by_table_named
    adrp x9, Lcold_by_table_named_t@PAGE
    add x9, x9, Lcold_by_table_named_t@PAGEOFF
    adr x10, Lcold_by_table_named_out
    ldrsw x8, [x9, x0, lsl #2]
    add x8, x10, x8
    br x8
Lcold_by_table_named_out:
    ret
    function _cold_by_table_named_cold
Lcold_by_table_named_cold:
    neg w0, w0
    b _cold_by_table_named
    .section __TEXT,__const
    .p2align 2
Lcold_by_table_named_t:
    .long 0
    .long Lcold_by_table_named_cold-Lcold_by_table_named_out
    .section __TEXT,__text,regular,pure_instructions
    .section __DATA,__const
    .p2align 3
    .globl _cold_by_table_named_pointer
_cold_by_table_named_pointer:
    .quad _cold_by_table_named_cold
    .section __TEXT,__text,regular,pure_instructions

; No path leads to the second half, as to a landing pad.
    function _unreached_jump
    nop
    nop
    nop
    ret
    br x8

; What x86_64.s hides between two instructions, or outside every function, can only stand openly here.
    function _jumps_between
    nop
    nop
    nop
    br x8
    function _jumps_outside
    nop
    nop
    nop
    b Ljumps_outside
Ljumps_outside:
    br x8

; A helper uses a place in the middle of the table, and the entry there leads into the first bytes.
    function _read_middle
    adrp x8, Lmiddle_given_away_t@PAGE+8
    add x8, x8, Lmiddle_given_away_t@PAGEOFF+8
    ldr w8, [x8]
    add w0, w0, w8
    ret
    function _middle_given_away
    nop
Lmiddle_given_away_more:
    adrp x9, Lmiddle_given_away_t@PAGE
    add x9, x9, Lmiddle_given_away_t@PAGEOFF
    adr x10, Lmiddle_given_away_add
    ldrb w8, [x0], #1
    ldrsw x8, [x9, x8, lsl #2]
    add x8, x10, x8
    br x8
Lmiddle_given_away_add:
    add w1, w1, #3
    b Lmiddle_given_away_more
Lmiddle_given_away_read:
    mov w0, w1
    bl _read_middle
    ret
Lmiddle_given_away_done:
    mov w0, w1
    ret
    .section __TEXT,__const
    .p2align 2
Lmiddle_given_away_t:
    .long Lmiddle_given_away_done-Lmiddle_given_away_add
    .long Lmiddle_given_away_read-Lmiddle_given_away_add
    .long Lmiddle_given_away_more-Lmiddle_given_away_add
    .long 0
    .section __TEXT,__text,regular,pure_instructions

; The place that a helper gets holds no entry but a mark, and the entry behind it leads into the first bytes.
    function _mark_given_away
    nop
Lmark_given_away_more:
    adrp x9, Lmark_given_away_t@PAGE
    add x9, x9, Lmark_given_away_t@PAGEOFF
    adr x10, Lmark_given_away_done
    ldrb w8, [x0], #1
    ldrsw x8, [x9, x8, lsl #2]
    tbnz w8, #30, Lmark_given_away_done
    add x8, x10, x8
    br x8
Lmark_given_away_done:
    mov w0, w1
    ret
    function _read_mark
    adrp x8, Lmark_given_away_t@PAGE+4
    add x8, x8, Lmark_given_away_t@PAGEOFF+4
    ldr w0, [x8]
    ret
    .section __TEXT,__const
    .p2align 2
Lmark_given_away_t:
    .long 0
    .long 1073741824
    .long Lmark_given_away_more-Lmark_given_away_done
    .section __TEXT,__text,regular,pure_instructions

; Two switches without a check, as Rust makes them when a type has no other values. That another switch jumps
; through a table of its own right behind the first one proves where that one ends.
    function _before_switches
    adrp x0, Lbefore_switches@PAGE
    add x0, x0, Lbefore_switches@PAGEOFF
    ret
    .section __TEXT,__const
    .p2align 2
Lbefore_switches:
    .long 1073741824
    .section __TEXT,__text,regular,pure_instructions
    function _first_switch
Lfirst_switch_entry:
    ldr w8, [x0]
    adrp x9, Lfirst_switch_t@PAGE
    add x9, x9, Lfirst_switch_t@PAGEOFF
    ldrsw x8, [x9, x8, lsl #2]
    add x8, x8, x9
    br x8
Lfirst_switch_out:
    ret
    .section __TEXT,__const
    .p2align 2
Lfirst_switch_t:
    .long Lfirst_switch_out-Lfirst_switch_t
    .long Lfirst_switch_out-Lfirst_switch_t
    .section __TEXT,__text,regular,pure_instructions
    function _second_switch
Lsecond_switch_entry:
    ldr w8, [x0]
    adrp x9, Lsecond_switch_t@PAGE
    add x9, x9, Lsecond_switch_t@PAGEOFF
    ldrsw x8, [x9, x8, lsl #2]
    add x8, x8, x9
    br x8
Lsecond_switch_out:
    ret
    .section __TEXT,__const
    .p2align 2
Lsecond_switch_t:
    .long Lsecond_switch_out-Lsecond_switch_t
    .long Lsecond_switch_out-Lsecond_switch_t
    .section __TEXT,__text,regular,pure_instructions

; Switches whose tables have four entries. Other code uses the address of the last one and means what stands
; behind the table, as compilers do for list[i - 1]. Only a check of the index proves that the table does not
; end there. A fifth entry would lead to the entry.
; The index is checked, and the check holds for all of it.
    function _checked_index
Lchecked_index_entry:
    cmp w0, #3
    b.hi Lchecked_index_out
    mov w8, w0
    adrp x9, Lchecked_index_t@PAGE
    add x9, x9, Lchecked_index_t@PAGEOFF
    ldrsw x8, [x9, x8, lsl #2]
    add x8, x8, x9
    br x8
Lchecked_index_out:
    ret
    .space 16
    .section __TEXT,__const
    .p2align 2
Lchecked_index_t:
    .long Lchecked_index_out-Lchecked_index_t
    .long Lchecked_index_out-Lchecked_index_t
    .long Lchecked_index_out-Lchecked_index_t
Lchecked_index_last:
    .long Lchecked_index_out-Lchecked_index_t
    .long Lchecked_index_entry-Lchecked_index_t
    .long 1073741824
    .section __TEXT,__text,regular,pure_instructions
; The check lets the fifth entry through.
    function _checked_too_far
Lchecked_too_far_entry:
    cmp w0, #5
    b.hi Lchecked_too_far_out
    mov w8, w0
    adrp x9, Lchecked_too_far_t@PAGE
    add x9, x9, Lchecked_too_far_t@PAGEOFF
    ldrsw x8, [x9, x8, lsl #2]
    add x8, x8, x9
    br x8
Lchecked_too_far_out:
    ret
    .space 16
    .section __TEXT,__const
    .p2align 2
Lchecked_too_far_t:
    .long Lchecked_too_far_out-Lchecked_too_far_t
    .long Lchecked_too_far_out-Lchecked_too_far_t
    .long Lchecked_too_far_out-Lchecked_too_far_t
Lchecked_too_far_last:
    .long Lchecked_too_far_out-Lchecked_too_far_t
    .long Lchecked_too_far_entry-Lchecked_too_far_t
    .long 1073741824
    .section __TEXT,__text,regular,pure_instructions
; The upper half of the index is not checked.
    function _checked_low_half
Lchecked_low_half_entry:
    cmp w0, #3
    b.hi Lchecked_low_half_out
    mov x8, x0
    adrp x9, Lchecked_low_half_t@PAGE
    add x9, x9, Lchecked_low_half_t@PAGEOFF
    ldrsw x8, [x9, x8, lsl #2]
    add x8, x8, x9
    br x8
Lchecked_low_half_out:
    ret
    .space 16
    .section __TEXT,__const
    .p2align 2
Lchecked_low_half_t:
    .long Lchecked_low_half_out-Lchecked_low_half_t
    .long Lchecked_low_half_out-Lchecked_low_half_t
    .long Lchecked_low_half_out-Lchecked_low_half_t
Lchecked_low_half_last:
    .long Lchecked_low_half_out-Lchecked_low_half_t
    .long Lchecked_low_half_entry-Lchecked_low_half_t
    .long 1073741824
    .section __TEXT,__text,regular,pure_instructions
; The check takes the index for a number with a sign.
    function _checked_with_sign
Lchecked_with_sign_entry:
    cmp w0, #3
    b.gt Lchecked_with_sign_out
    mov w8, w0
    adrp x9, Lchecked_with_sign_t@PAGE
    add x9, x9, Lchecked_with_sign_t@PAGEOFF
    ldrsw x8, [x9, x8, lsl #2]
    add x8, x8, x9
    br x8
Lchecked_with_sign_out:
    ret
    .space 16
    .section __TEXT,__const
    .p2align 2
Lchecked_with_sign_t:
    .long Lchecked_with_sign_out-Lchecked_with_sign_t
    .long Lchecked_with_sign_out-Lchecked_with_sign_t
    .long Lchecked_with_sign_out-Lchecked_with_sign_t
Lchecked_with_sign_last:
    .long Lchecked_with_sign_out-Lchecked_with_sign_t
    .long Lchecked_with_sign_entry-Lchecked_with_sign_t
    .long 1073741824
    .section __TEXT,__text,regular,pure_instructions
; Another path goes around the check.
    function _checked_on_one_path
Lchecked_on_one_path_entry:
    cbz w1, Lchecked_on_one_path_in
    cmp w0, #3
    b.hi Lchecked_on_one_path_out
Lchecked_on_one_path_in:
    mov w8, w0
    adrp x9, Lchecked_on_one_path_t@PAGE
    add x9, x9, Lchecked_on_one_path_t@PAGEOFF
    ldrsw x8, [x9, x8, lsl #2]
    add x8, x8, x9
    br x8
Lchecked_on_one_path_out:
    ret
    .space 16
    .section __TEXT,__const
    .p2align 2
Lchecked_on_one_path_t:
    .long Lchecked_on_one_path_out-Lchecked_on_one_path_t
    .long Lchecked_on_one_path_out-Lchecked_on_one_path_t
    .long Lchecked_on_one_path_out-Lchecked_on_one_path_t
Lchecked_on_one_path_last:
    .long Lchecked_on_one_path_out-Lchecked_on_one_path_t
    .long Lchecked_on_one_path_entry-Lchecked_on_one_path_t
    .long 1073741824
    .section __TEXT,__text,regular,pure_instructions
; The index changes behind the check.
    function _checked_before_change
Lchecked_before_change_entry:
    cmp w0, #3
    b.hi Lchecked_before_change_out
    add w0, w0, #1
    mov w8, w0
    adrp x9, Lchecked_before_change_t@PAGE
    add x9, x9, Lchecked_before_change_t@PAGEOFF
    ldrsw x8, [x9, x8, lsl #2]
    add x8, x8, x9
    br x8
Lchecked_before_change_out:
    ret
    .space 16
    .section __TEXT,__const
    .p2align 2
Lchecked_before_change_t:
    .long Lchecked_before_change_out-Lchecked_before_change_t
    .long Lchecked_before_change_out-Lchecked_before_change_t
    .long Lchecked_before_change_out-Lchecked_before_change_t
Lchecked_before_change_last:
    .long Lchecked_before_change_out-Lchecked_before_change_t
    .long Lchecked_before_change_entry-Lchecked_before_change_t
    .long 1073741824
    .section __TEXT,__text,regular,pure_instructions
; The index changes between the check and the branch, by an instruction that leaves the result alone.
    function _checked_before_copy
Lchecked_before_copy_entry:
    cmp w0, #3
    mov w0, w1
    b.hi Lchecked_before_copy_out
    mov w8, w0
    adrp x9, Lchecked_before_copy_t@PAGE
    add x9, x9, Lchecked_before_copy_t@PAGEOFF
    ldrsw x8, [x9, x8, lsl #2]
    add x8, x8, x9
    br x8
Lchecked_before_copy_out:
    ret
    .space 16
    .section __TEXT,__const
    .p2align 2
Lchecked_before_copy_t:
    .long Lchecked_before_copy_out-Lchecked_before_copy_t
    .long Lchecked_before_copy_out-Lchecked_before_copy_t
    .long Lchecked_before_copy_out-Lchecked_before_copy_t
Lchecked_before_copy_last:
    .long Lchecked_before_copy_out-Lchecked_before_copy_t
    .long Lchecked_before_copy_entry-Lchecked_before_copy_t
    .long 1073741824
    .section __TEXT,__text,regular,pure_instructions
; Something else is checked.
    function _checked_other
Lchecked_other_entry:
    cmp w1, #3
    b.hi Lchecked_other_out
    mov w8, w0
    adrp x9, Lchecked_other_t@PAGE
    add x9, x9, Lchecked_other_t@PAGEOFF
    ldrsw x8, [x9, x8, lsl #2]
    add x8, x8, x9
    br x8
Lchecked_other_out:
    ret
    .space 16
    .section __TEXT,__const
    .p2align 2
Lchecked_other_t:
    .long Lchecked_other_out-Lchecked_other_t
    .long Lchecked_other_out-Lchecked_other_t
    .long Lchecked_other_out-Lchecked_other_t
Lchecked_other_last:
    .long Lchecked_other_out-Lchecked_other_t
    .long Lchecked_other_entry-Lchecked_other_t
    .long 1073741824
    .section __TEXT,__text,regular,pure_instructions
; The branch uses another comparison.
    function _checked_without_branch
Lchecked_without_branch_entry:
    cmp w0, #3
    cmp w1, w2
    b.hi Lchecked_without_branch_out
    mov w8, w0
    adrp x9, Lchecked_without_branch_t@PAGE
    add x9, x9, Lchecked_without_branch_t@PAGEOFF
    ldrsw x8, [x9, x8, lsl #2]
    add x8, x8, x9
    br x8
Lchecked_without_branch_out:
    ret
    .space 16
    .section __TEXT,__const
    .p2align 2
Lchecked_without_branch_t:
    .long Lchecked_without_branch_out-Lchecked_without_branch_t
    .long Lchecked_without_branch_out-Lchecked_without_branch_t
    .long Lchecked_without_branch_out-Lchecked_without_branch_t
Lchecked_without_branch_last:
    .long Lchecked_without_branch_out-Lchecked_without_branch_t
    .long Lchecked_without_branch_entry-Lchecked_without_branch_t
    .long 1073741824
    .section __TEXT,__text,regular,pure_instructions
; No check: that the index is a byte says nothing about the table.
    function _unchecked_index
Lunchecked_index_entry:
    and w8, w0, #0xff
    nop
    adrp x9, Lunchecked_index_t@PAGE
    add x9, x9, Lunchecked_index_t@PAGEOFF
    ldrsw x8, [x9, x8, lsl #2]
    add x8, x8, x9
    br x8
Lunchecked_index_out:
    ret
    .space 16
    .section __TEXT,__const
    .p2align 2
Lunchecked_index_t:
    .long Lunchecked_index_out-Lunchecked_index_t
    .long Lunchecked_index_out-Lunchecked_index_t
    .long Lunchecked_index_out-Lunchecked_index_t
Lunchecked_index_last:
    .long Lunchecked_index_out-Lunchecked_index_t
    .long Lunchecked_index_entry-Lunchecked_index_t
    .long 1073741824
    .section __TEXT,__text,regular,pure_instructions
; The same with entries of one byte.
    function _checked_bytes
Lchecked_bytes_entry:
    cmp w0, #3
    b.hi Lchecked_bytes_out
    mov w8, w0
    adrp x9, Lchecked_bytes_t@PAGE
    add x9, x9, Lchecked_bytes_t@PAGEOFF
    adr x10, Lchecked_bytes_out
    ldrb w8, [x9, x8]
    add x10, x10, x8, lsl #2
    br x10
Lchecked_bytes_out:
    ret
    ret
    .section __TEXT,__const
    .p2align 2
Lchecked_bytes_t:
    .byte 0, 1, 0
Lchecked_bytes_last:
    .byte 1
    .section __TEXT,__text,regular,pure_instructions
    function _unchecked_bytes
Lunchecked_bytes_entry:
    and w8, w0, #0xff
    adrp x9, Lunchecked_bytes_t@PAGE
    add x9, x9, Lunchecked_bytes_t@PAGEOFF
    adr x10, Lunchecked_bytes_out
    ldrb w8, [x9, x8]
    add x10, x10, x8, lsl #2
    br x10
Lunchecked_bytes_out:
    ret
    ret
    .section __TEXT,__const
    .p2align 2
Lunchecked_bytes_t:
    .byte 0, 1, 0
Lunchecked_bytes_last:
    .byte 1
    .section __TEXT,__text,regular,pure_instructions
    function _uses_last
    adrp x0, Lchecked_index_last@PAGE
    add x0, x0, Lchecked_index_last@PAGEOFF
    adrp x0, Lchecked_too_far_last@PAGE
    add x0, x0, Lchecked_too_far_last@PAGEOFF
    adrp x0, Lchecked_low_half_last@PAGE
    add x0, x0, Lchecked_low_half_last@PAGEOFF
    adrp x0, Lchecked_with_sign_last@PAGE
    add x0, x0, Lchecked_with_sign_last@PAGEOFF
    adrp x0, Lchecked_on_one_path_last@PAGE
    add x0, x0, Lchecked_on_one_path_last@PAGEOFF
    adrp x0, Lchecked_before_change_last@PAGE
    add x0, x0, Lchecked_before_change_last@PAGEOFF
    adrp x0, Lchecked_before_copy_last@PAGE
    add x0, x0, Lchecked_before_copy_last@PAGEOFF
    adrp x0, Lchecked_other_last@PAGE
    add x0, x0, Lchecked_other_last@PAGEOFF
    adrp x0, Lchecked_without_branch_last@PAGE
    add x0, x0, Lchecked_without_branch_last@PAGEOFF
    adrp x0, Lunchecked_index_last@PAGE
    add x0, x0, Lunchecked_index_last@PAGEOFF
    adrp x0, Lchecked_bytes_last@PAGE
    add x0, x0, Lchecked_bytes_last@PAGEOFF
    adrp x0, Lunchecked_bytes_last@PAGE
    add x0, x0, Lunchecked_bytes_last@PAGEOFF
    ret

; A landing pad, and a cold part that comes back right after it.
    function _marked_loop
    hint #34
Lmarked_loop:
    subs w0, w0, #1
    b.pl Lmarked_loop_on
    b _marked_loop_cold
Lmarked_loop_on:
    add w0, w0, w0, lsl #1
    ret
    function _marked_loop_cold
    neg w0, w0
    b Lmarked_loop

; A cold part that goes back to the entry itself.
    function _loops_to_entry
    subs w0, w0, #1
    b.pl Lloops_to_entry_on
    b _loops_to_entry_cold
Lloops_to_entry_on:
    add w0, w0, w0, lsl #1
    ret
    function _loops_to_entry_cold
    neg w0, w0
    b _loops_to_entry

; Its second instruction is entered through a pointer in data.
    function _pointed
    nop
    add w0, w0, w0, lsl #1
    add w0, w0, #9
    ret
    .section __DATA,__const
    .p2align 3
    .globl _pointer_inside
_pointer_inside:
    .quad _pointed + 4
    .section __TEXT,__text,regular,pure_instructions

; A small jump table counts from the second instruction and leads to it.
    function _addressed
    nop
Laddressed:
    adrp x10, Laddressed_t@PAGE
    add x10, x10, Laddressed_t@PAGEOFF
    adr x8, Laddressed
    cmp w0, #1
    b.hi Laddressed_out
    ldrh w9, [x10, w0, uxtw #1]
    add x8, x8, x9, lsl #2
    br x8
    adrp x0, _pointer_inside@PAGE
    add x0, x0, _pointer_inside@PAGEOFF
Laddressed_out:
    ret
    .section __TEXT,__const
    .p2align 1
Laddressed_before:
    .short 0xffff
Laddressed_t:
    .short (Laddressed_out-Laddressed)>>2, 0
Laddressed_behind:
    .long 1073741824
    .section __TEXT,__text,regular,pure_instructions

; Ends before the ninth byte. The function behind it starts at offset 4.
    function _short
    ret
    function _behind_short
    add w0, w0, #5
    add w0, w0, #5
    ret

; Called and jumped to at its entry only, and read as data once.
    function _clean
    add w0, w0, w0, lsl #1
Lclean_inside:
    add w0, w0, #9
    add w0, w0, #9
    ret
    function _uses_clean
    bl _clean
    bl _behind_short
    ldr w0, Lclean_inside
    cbz w0, Luses_clean
    b _clean
Luses_clean:
    b _clean

    .purgem function
    .section __TEXT,__text,regular,pure_instructions

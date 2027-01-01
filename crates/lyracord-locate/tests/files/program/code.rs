//! Functions whose exact bytes matter. None of them is ever called.

use core::arch::global_asm;

#[cfg(target_arch = "x86_64")]
global_asm!(include_str!("x86_64.s"), options(att_syntax, raw));
#[cfg(target_arch = "aarch64")]
global_asm!(include_str!("arm64.s"), options(raw));

macro_rules! functions {
    ($($name:ident)*) => {
        unsafe extern "C" {
            $(pub fn $name();)*
        }
        pub const ALL: [unsafe extern "C" fn(); [$(stringify!($name)),*].len()] = [$($name),*];
    };
}

functions! {
    split table split_marked table_marked marked_loop loops_to_entry pointed addressed short
    clean uses_clean sends entry_table names_itself recurses dispatched dispatches called_inside edge
    behind_edge uses_insides long_table data_table
    cold_by_table cold_with_table cold_behind_cold pointer_table base_to_entry base_to_inside
    base_to_rest unknown_base calls_back calls_method loops_inside
    labels_from_one labels_second labels_first distances_apart distances_from_one without_sign
    foreign_base calculated saved_target shared_end cold_named place_by_difference marked_entry
    jumps_to_label calls_import calls_boxed calls_result calls_saved calls_moved calls_either
    calls_back_with_label keeps_target wrong_unit table_into_other behind_a_jump
    unknown_instruction middle_of_table labels_in_object table_of_others cold_by_table_named
    unreached_jump jumps_between jumps_outside
    mark_given_away first_switch second_switch
    middle_given_away checked_index checked_too_far checked_low_half
    checked_with_sign checked_on_one_path checked_before_change
    checked_before_copy
    checked_other checked_without_branch unchecked_index
}

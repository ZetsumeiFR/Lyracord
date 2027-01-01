//! What the sites share, in the shapes that the client has. None of it is ever called.

use core::arch::global_asm;

#[cfg(target_arch = "x86_64")]
global_asm!(
    include_str!("shared_x86_64.s"),
    include_str!("trace_x86_64.s"),
    options(att_syntax, raw)
);
#[cfg(target_arch = "aarch64")]
global_asm!(
    include_str!("shared_arm64.s"),
    include_str!("trace_arm64.s"),
    options(raw)
);

macro_rules! functions {
    ($($name:ident)*) => {
        unsafe extern "C" {
            $(pub fn $name();)*
        }
        pub const ALL: [unsafe extern "C" fn(); [$(stringify!($name)),*].len()] = [$($name),*];
    };
}

// The roots. The others are kept by these, and a pointer to a method would be a second table of methods.
functions! {
    shared_allocates shared_allocates_too shared_releases shared_own_memory shared_platform shared_run
    shared_redraw shared_queues shared_other_redraw
    // For the tests of the tracer.
    trace_reads trace_reads_more trace_keeps trace_puts trace_ends trace_join trace_join_of_one
    trace_call trace_loop trace_loop_that_moves trace_stack trace_stack_somewhere trace_given
    trace_given_more trace_given_kept trace_put trace_memory trace_second_half trace_calculated
    trace_never_back trace_two_calls trace_hands_on trace_in_a_circle trace_from_stack
    trace_fraction trace_unknown trace_puts_back trace_fills
    trace_large_result trace_shifted trace_by_memory trace_two_registers
    trace_looks trace_looks_beside trace_looks_deeper trace_leads_on trace_holder
    trace_holder_led_on trace_holder_moved trace_holder_in_holder trace_holder_on_stack
    trace_holder_unknown trace_holder_returned trace_holder_back
    trace_back_on trace_back_by_another trace_back_unused trace_index_reads_stack
    trace_index_fills_stack trace_global trace_index trace_half trace_kept_before
    trace_many_names
}

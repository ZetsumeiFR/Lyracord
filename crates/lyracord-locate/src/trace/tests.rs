//! The tracer on small pieces of code for both processors, in `tests/files/program/trace_*.s`.

use lyracord_image::{Address, Image};

/// Compiles the program, as the tests of the locators do.
#[path = "../../../lyracord-image/tests/files/support.rs"]
#[allow(dead_code, reason = "the other tests use the rest")]
mod support;

use self::support::{Fixture, fixtures};
use super::followed::{Followed, Lost, Why};
use super::{Access, To, Trace, Value, arguments_used, follow};
use crate::Search;

const NUMBER: [&str; 1] = ["trace_reads"];

struct Program<'image> {
    fixture: &'static Fixture,
    search: Search<'image>,
}

impl Program<'_> {
    fn function(&self, name: &str) -> lyracord_image::Function {
        let start = self.fixture.address(name);
        self.search
            .image()
            .function_at(start)
            .expect("is a function")
    }

    fn trace(&self, name: &str) -> std::rc::Rc<Trace> {
        Trace::new(&self.search, self.function(name))
    }

    /// What is read behind a value, or why that is not known.
    fn read(&self, name: &str, value: Value) -> Result<Vec<u64>, Why> {
        let trace = self.trace(name);
        let uses = trace.uses_of(&self.search, value);
        uses.map(|uses| {
            let distance = |access: &Access| access.distance.expect("is a constant");
            uses.accesses.iter().map(distance).collect()
        })
        .or_else(|lost| lost.why)
    }
}

/// Asks the same of each program: the code for both processors does the same.
fn each(ask: impl Fn(&Program<'_>)) {
    assert!(fixtures().len() >= 2, "no format could be built");
    for (variant, fixture) in fixtures() {
        println!("{variant:?}");
        let image: Image = fixture.image();
        let search = Search::new(&image);
        ask(&Program { fixture, search });
    }
}

fn argument(number: u8) -> Value {
    Value::of_argument(number)
}

#[test]
fn where_paths_with_different_values_meet_both_are_lost() {
    each(|program| {
        for number in [0, 1] {
            let read = program.read("trace_join", argument(number));
            assert_eq!(read, Err(Why::Address), "{number}");
        }
        assert_eq!(program.read("trace_join", argument(3)), Ok(vec![]));
        // The same on both is known.
        assert_eq!(program.read("trace_join_of_one", argument(0)), Ok(vec![8]));
    });
}

#[test]
fn a_call_leaves_only_what_it_has_to_keep() {
    each(|program| {
        assert_eq!(program.read("trace_call", argument(0)), Ok(vec![16]));
        let trace = program.trace("trace_call");
        let [first, second] = &trace.calls[..] else {
            panic!("two calls: {:?}", trace.calls);
        };
        assert_eq!(first.arguments[0], argument(1));
        // What is there now is the result on one processor and left over on the other.
        let left = second.arguments[0];
        assert!(
            left == Value::Left || left.result_of() == Some(first.at),
            "{left:?}"
        );
        assert_eq!(second.arguments[3], Value::Left);
        assert_ne!(first.arguments[3], Value::Left);
    });
}

#[test]
fn a_loop_is_followed_until_nothing_changes() {
    each(|program| {
        assert_eq!(program.read("trace_loop", argument(0)), Ok(vec![8]));
        let moves = program.read("trace_loop_that_moves", argument(0));
        assert_eq!(moves, Err(Why::Address));
    });
}

#[test]
fn what_lies_on_the_stack_is_not_lost() {
    each(|program| {
        assert_eq!(program.read("trace_stack", argument(0)), Ok(vec![0x40]));
        // At a place that is not known it can be anywhere.
        let somewhere = program.read("trace_stack_somewhere", argument(0));
        assert_eq!(somewhere, Err(Why::Address));
    });
}

#[test]
fn a_function_that_gets_an_address_on_the_stack_is_asked_what_it_does() {
    each(|program| {
        // It reads the place beside the value.
        assert_eq!(program.read("trace_given", argument(0)), Ok(vec![]));
        for name in ["trace_given_more", "trace_given_kept"] {
            let read = program.read(name, argument(0));
            assert!(
                matches!(read, Err(Why::Stack | Why::Memory)),
                "{name}: {read:?}"
            );
        }
        // What it puts there is one of the things that it got.
        for name in ["trace_put", "trace_large_result"] {
            let read = program.read(name, argument(0));
            assert_eq!(read, Err(Why::Address), "{name}");
        }
    });
}

#[test]
fn what_goes_to_memory_is_told() {
    each(|program| {
        let trace = program.trace("trace_memory");
        let uses = trace.uses_of(&program.search, argument(0));
        let Followed::Whole(uses) = uses else {
            panic!("{uses:?}");
        };
        let stored: Vec<_> = uses.stored.iter().map(|stored| stored.value).collect();
        assert_eq!(stored, [argument(0)]);
        assert!(uses.accesses.is_empty() && uses.given.is_empty());
    });
}

/// It is read again under the name of its new place, and so is all that is behind it.
#[test]
fn what_is_behind_an_address_that_goes_to_memory_is_lost() {
    each(|program| {
        let behind = argument(0).field(8).field(24);
        assert_eq!(program.read("trace_by_memory", behind), Err(Why::Memory));
        let other = argument(0).field(40).field(24);
        assert_eq!(program.read("trace_by_memory", other), Ok(vec![]));
    });
}

#[test]
fn a_part_of_something_larger_keeps_its_name() {
    each(|program| {
        let second = argument(0).field(8);
        for name in ["trace_second_half", "trace_shifted"] {
            assert_eq!(program.read(name, second), Err(Why::Address), "{name}");
        }
    });
}

/// Either one can be the address, and the other one the distance.
#[test]
fn what_is_read_through_two_registers_can_be_behind_both() {
    each(|program| {
        for behind in [argument(0).field(8), argument(1).field(0).field(8)] {
            let read = program.read("trace_two_registers", behind);
            assert_eq!(read, Err(Why::Address), "{behind:?}");
        }
        let other = argument(1).field(8);
        assert_eq!(program.read("trace_two_registers", other), Ok(vec![]));
    });
}

#[test]
fn a_calculation_that_is_not_known_is_lost_and_not_forgotten() {
    each(|program| {
        let read = program.read("trace_calculated", argument(0));
        assert_eq!(read, Err(Why::Address));
        assert_eq!(program.read("trace_calculated", argument(1)), Ok(vec![]));
    });
}

#[test]
fn code_behind_an_unknown_instruction_is_lost_for_every_question() {
    each(|program| {
        for number in 0..4 {
            let read = program.read("trace_unknown", argument(number));
            assert_eq!(read, Err(Why::Code), "{number}");
        }
        let trace = program.trace("trace_unknown");
        assert!(matches!(trace.given(To::Unknown, 0), Followed::Lost(_)));
        assert!(matches!(trace.choices(), Followed::Lost(_)));
    });
}

#[test]
fn nothing_follows_a_function_that_never_comes_back() {
    each(|program| {
        // The other value only is on the path that ends.
        let read = program.read("trace_never_back", argument(0));
        assert_eq!(read, Ok(vec![8]));
        assert_eq!(program.read("trace_never_back", argument(1)), Ok(vec![]));
    });
}

#[test]
fn more_work_than_allowed_is_lost() {
    each(|program| {
        let function = program.function("trace_loop");
        let follow = |work| follow::follow(&program.search, function, &[], work);
        let ask = |trace: &Trace| trace.uses_of(&program.search, argument(0)).map(|_| ());
        assert_eq!(ask(&follow(follow::MOST_WORK)), Followed::Whole(()));
        let why = Why::Work;
        assert!(matches!(ask(&follow(3)), Followed::Lost(Lost { why: found, .. }) if found == why));
    });
}

#[test]
fn calls_that_give_different_things_give_nothing_in_common() {
    each(|program| {
        let to = To::Function(program.fixture.address(NUMBER[0]));
        let trace = program.trace("trace_two_calls");
        assert_eq!(trace.calls.len(), 2);
        assert_eq!(trace.given(to, 0), Followed::Whole(None));
        let trace = program.trace("trace_hands_on");
        assert_eq!(trace.given(to, 0), Followed::Whole(Some(argument(2))));
        assert_eq!(
            trace.given(To::Function(Address(0)), 0),
            Followed::Whole(None)
        );
    });
}

#[test]
fn arguments_are_counted_wherever_they_are_used() {
    each(|program| {
        for (name, count, takes_fractions, takes_from_stack) in [
            ("trace_reads", 1, false, false),
            // Only handed on, and only by way of itself.
            ("trace_hands_on", 3, false, false),
            ("trace_in_a_circle", 3, false, false),
            // Put back into its own register for code that is not known.
            ("trace_puts_back", 3, false, false),
            ("trace_from_stack", 0, false, true),
            ("trace_fraction", 0, true, false),
        ] {
            let found = arguments_used(&program.search, program.function(name));
            let Followed::Whole(found) = found else {
                panic!("{name}: {found:?}");
            };
            let found = (found.count, found.takes_fractions, found.takes_from_stack);
            assert_eq!(found, (count, takes_fractions, takes_from_stack), "{name}");
        }
        let unknown = arguments_used(&program.search, program.function("trace_unknown"));
        assert!(matches!(unknown, Followed::Lost(_)));
    });
}

/// What is done after an instruction is asked in the same way.
#[test]
fn a_last_use_is_the_last_one_on_every_path() {
    each(|program| {
        let trace = program.trace("trace_call");
        let is_empty = |at| {
            let uses = trace.uses_after(&program.search, at, argument(0));
            uses.map(|uses| uses.is_empty())
        };
        let last = trace.calls[1].at;
        assert_eq!(is_empty(last), Followed::Whole(false));
        let uses = trace.uses_of(&program.search, argument(0));
        let Followed::Whole(uses) = uses else {
            panic!("{uses:?}");
        };
        assert_eq!(is_empty(uses.accesses[0].at), Followed::Whole(true));
        // In a loop the same instruction comes again.
        let trace = program.trace("trace_loop");
        let at = trace.seen_accesses()[0].at;
        let again = trace.uses_after(&program.search, at, argument(0));
        assert_eq!(again.map(|uses| uses.is_empty()), Followed::Whole(false));
    });
}

/// Whoever gets what holds a value can use the value, however far behind it lies.
#[test]
fn a_call_that_gets_what_holds_a_value_is_followed_with_that() {
    each(|program| {
        let value = argument(0).field(8);
        for name in [
            "trace_holder",
            "trace_holder_led_on",
            "trace_holder_moved",
            "trace_holder_unknown",
            "trace_holder_back",
        ] {
            assert_eq!(program.read(name, value), Err(Why::Holder), "{name}");
        }
        let deeper = argument(0).field(0).field(8);
        let read = program.read("trace_holder_in_holder", deeper);
        assert_eq!(read, Err(Why::Holder));
        let on_stack = program.read("trace_holder_on_stack", value);
        assert_eq!(on_stack, Err(Why::Stack));
        // Its caller has given it, so it learns nothing. What another function gave is new to the caller.
        assert_eq!(program.read("trace_holder_returned", value), Ok(vec![]));
        let call = program.trace("trace_holder_unknown").calls[0].at;
        let result = Value::results_of(call)[0].field(8);
        let returned = program.read("trace_holder_unknown", result);
        assert_eq!(returned, Err(Why::HandedOn));
        // Something else that the same one holds is left alone.
        let other = argument(0).field(16);
        for name in ["trace_holder", "trace_holder_led_on", "trace_holder_moved"] {
            assert_eq!(program.read(name, other), Ok(vec![]), "{name}");
        }
    });
}

/// A variable of the program is open to every function.
#[test]
fn what_lies_behind_a_variable_of_the_program_is_lost_at_a_call() {
    each(|program| {
        let trace = program.trace("trace_global");
        let behind = trace.seen_accesses().iter().find_map(|access| {
            let is_it = access.distance == Some(8) && access.base.slot().is_some();
            is_it.then_some(access.base)
        });
        let behind = behind.expect("is read from the variable");
        assert_eq!(program.read("trace_global", behind), Err(Why::Holder));
    });
}

#[test]
fn an_address_can_be_the_index() {
    each(|program| {
        let read = program.read("trace_index", argument(0));
        assert_eq!(read, Err(Why::Address));
        // Then it can be any place on the stack.
        for name in ["trace_index_reads_stack", "trace_index_fills_stack"] {
            assert_eq!(program.read(name, argument(0)), Err(Why::Address), "{name}");
        }
    });
}

#[test]
fn half_of_a_place_on_the_stack_still_is_from_what_was_there() {
    each(|program| {
        let read = program.read("trace_half", argument(0));
        assert_eq!(read, Err(Why::Address));
    });
}

/// Any later call can lead to whoever kept it.
#[test]
fn a_call_that_kept_an_address_on_the_stack_sees_what_comes_later() {
    each(|program| {
        let read = program.read("trace_kept_before", argument(0));
        assert_eq!(read, Err(Why::Memory));
    });
}

#[test]
fn without_room_for_a_name_a_value_can_be_anything() {
    each(|program| {
        let read = program.read("trace_many_names", argument(0));
        assert_eq!(read, Err(Why::Address));
    });
}

/// It has another name then, so the call counts, also when one function gives it to the next.
#[test]
fn a_function_that_only_gives_a_value_back_is_told() {
    each(|program| {
        for (name, count) in [("trace_holder_back", 1), ("trace_back_by_another", 1)] {
            let trace = program.trace(name);
            let uses = trace.uses_of(&program.search, argument(0));
            let given = uses.map(|uses| uses.given.len());
            assert_eq!(given, Followed::Whole(count), "{name}");
        }
        // Nobody goes on with it here.
        let trace = program.trace("trace_back_unused");
        let uses = trace.uses_of(&program.search, argument(0));
        assert_eq!(uses.map(|uses| uses.is_empty()), Followed::Whole(true));
    });
}

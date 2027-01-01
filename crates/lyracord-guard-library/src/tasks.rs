//! What the program does instead of starting the client. See `lyracord_guard::records`.

use std::io;

use lyracord_guard::records::{self, Task};

use crate::security::Status;
use crate::store;

/// Says what went wrong, and never a part of a record.
pub fn run(task: Task) -> Result<(), ()> {
    let failed = |status: Status| {
        eprintln!("error: the keychain answers {status}");
    };
    let unusable = |error: io::Error| {
        eprintln!("error: the records were not passed on: {}", error.kind());
    };
    store::never_ask().map_err(failed)?;
    match task {
        // This program got here.
        Task::Check => Ok(()),
        Task::Give => {
            let all = store::all().map_err(failed)?;
            records::write(&all, &mut io::stdout().lock()).map_err(unusable)
        }
        Task::Take => {
            let all = records::read(&mut io::stdin().lock()).map_err(unusable)?;
            all.iter().try_for_each(store::store).map_err(failed)
        }
        Task::Forget => store::delete_all().map_err(failed),
    }
}

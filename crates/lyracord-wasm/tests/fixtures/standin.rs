use std::io::Write;
fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("reserve") => {
            let limits = std::fs::read_to_string("/proc/self/limits").unwrap();
            assert!(
                limits
                    .lines()
                    .any(|l| l.split_whitespace().collect::<Vec<_>>()
                        == ["Max", "cpu", "time", "10", "11", "seconds"])
            );
            // Ask for address space only: even if containment regresses this
            // test does not populate 600 MiB of physical memory.
            let mut bytes = Vec::<u8>::new();
            if bytes.try_reserve_exact(600 << 20).is_err() {
                std::process::exit(66)
            }
            std::hint::black_box(bytes);
            std::process::exit(99)
        }
        // Takes memory as fast as it can and notes each MiB in the file it is given.
        Some("grow") => {
            use std::os::unix::fs::FileExt;
            let note = std::fs::File::create(std::env::args().nth(2).unwrap()).unwrap();
            let mut kept = Vec::new();
            for mib in 1..=4096_u64 {
                kept.push(vec![mib as u8 | 1; 1 << 20]);
                note.write_all_at(&mib.to_le_bytes(), 0).unwrap();
            }
            std::hint::black_box(kept);
            std::process::exit(99)
        }
        Some("park") => {
            std::io::stdout().write_all(&[1]).unwrap();
            std::io::stdout().flush().unwrap();
            loop {
                std::thread::park();
            }
        }
        Some("hang") => loop {
            std::thread::park();
        },
        _ => std::process::exit(1),
    }
}

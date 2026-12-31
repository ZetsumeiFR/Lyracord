//! What this process has mapped for trampolines, and how many threads it runs.

/// Number and total size of the mappings only trampolines have in a test process.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mappings {
    pub count: usize,
    pub bytes: usize,
}

/// The executable mappings that belong to no file.
#[cfg(target_os = "linux")]
pub fn trampolines() -> Mappings {
    let maps = std::fs::read_to_string("/proc/self/maps").expect("the maps are readable");
    let mut found = Mappings::default();
    for line in maps.lines() {
        // start-end perms offset device inode [path]
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() == 5 && fields[1].contains('x') {
            let (start, end) = fields[0].split_once('-').expect("a range");
            let address = |text| usize::from_str_radix(text, 16).expect("an address");
            found.count += 1;
            found.bytes += address(end) - address(start);
        }
    }
    found
}

/// The `MAP_JIT` mappings: the only ones macOS describes as writable and executable.
#[cfg(target_os = "macos")]
pub fn trampolines() -> Mappings {
    unsafe extern "C" {
        static mach_task_self_: u32;
        fn mach_vm_region(
            task: u32,
            address: *mut u64,
            size: *mut u64,
            flavor: i32,
            info: *mut i32,
            count: *mut u32,
            object: *mut u32,
        ) -> i32;
    }
    const BASIC_INFO_64: i32 = 9;
    const WRITE_AND_EXECUTE: i32 = 6;
    let mut found = Mappings::default();
    let mut address = 0;
    loop {
        // vm_region_basic_info_data_64_t is nine words, the protection first.
        let (mut size, mut info, mut count, mut object) = (0, [0_i32; 9], 9, 0);
        // SAFETY: every out-pointer is a local of the type and size the call expects.
        let result = unsafe {
            mach_vm_region(
                mach_task_self_,
                &mut address,
                &mut size,
                BASIC_INFO_64,
                info.as_mut_ptr(),
                &mut count,
                &mut object,
            )
        };
        if result != 0 {
            assert_eq!(result, 1, "KERN_INVALID_ADDRESS ends the list");
            return found;
        }
        if info[0] & WRITE_AND_EXECUTE == WRITE_AND_EXECUTE {
            found.count += 1;
            found.bytes += usize::try_from(size).expect("a 64-bit size");
        }
        address += size;
    }
}

#[cfg(target_os = "linux")]
pub fn threads() -> usize {
    std::fs::read_dir("/proc/self/task")
        .expect("the threads are listed")
        .count()
}

#[cfg(target_os = "macos")]
pub fn threads() -> usize {
    let size = size_of::<libc::proc_taskinfo>();
    // SAFETY: all-zero bytes are a valid proc_taskinfo, which holds only integers.
    let mut info: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
    // SAFETY: the buffer is a local of the size given.
    let written = unsafe {
        libc::proc_pidinfo(
            libc::getpid(),
            libc::PROC_PIDTASKINFO,
            0,
            (&raw mut info).cast(),
            i32::try_from(size).expect("a small structure"),
        )
    };
    assert_eq!(usize::try_from(written), Ok(size), "the task is readable");
    usize::try_from(info.pti_threadnum).expect("a count")
}

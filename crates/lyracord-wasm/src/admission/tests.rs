use super::{Parser, Payload, measure};
use crate::Sandbox;

#[test]
fn ordinary_signature_boundary_is_one_result_and_sixteen_values() {
    for (p, r, allowed) in [(15, 1, true), (16, 0, true), (16, 1, false), (0, 2, false)] {
        let b = wat::parse_str(format!(
            "(component (core module (type (func (param {}) (result {})))))",
            "i32 ".repeat(p),
            "i32 ".repeat(r)
        ))
        .unwrap();
        assert_eq!(super::check(&b).is_ok(), allowed);
    }
}

fn section(out: &mut Vec<u8>, kind: u8, payload: &[u8]) {
    out.push(kind);
    let mut n = payload.len();
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
    out.extend_from_slice(payload);
}

#[test]
fn largest_admitted_rust_library_fixture_profile() {
    let rust = include_bytes!("../../tests/rust-guest/plugin.wasm");
    // Independent sibling modules, not nested or repeatedly instantiated
    // components. Each library is ordinary release-mode Rust code.
    let core = Parser::new(0)
        .parse_all(rust)
        .filter_map(|p| match p.unwrap() {
            Payload::ModuleSection {
                unchecked_range: r, ..
            } => Some(&rust[r.start as usize..r.end as usize]),
            _ => None,
        })
        .max_by_key(|m| m.len())
        .unwrap();
    let mut bytes = rust.to_vec();
    let mut libraries = 0;
    loop {
        let last = bytes.len();
        section(&mut bytes, 1, core);
        if measure(&bytes).is_err() {
            bytes.truncate(last);
            break;
        }
        libraries += 1;
    }
    let used = measure(&bytes).unwrap();
    let padding = crate::COMPONENT_BYTES - bytes.len() - 5;
    // The padding has no executable behavior.
    section(&mut bytes, 0, &vec![0; padding]);
    assert_eq!(bytes.len(), crate::COMPONENT_BYTES);
    let sandbox = Sandbox::new().unwrap();
    let start = std::time::Instant::now();
    let component = sandbox.compile(&bytes).unwrap();
    println!(
        "bytes={} extra Rust libraries={} charged functions={} code={} locals={} compile={:?}",
        bytes.len(),
        libraries,
        used.functions,
        used.code,
        used.locals,
        start.elapsed()
    );
    std::hint::black_box(component);
}

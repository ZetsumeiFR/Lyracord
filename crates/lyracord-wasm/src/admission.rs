//! Preflight before invoking the compiler. Reject nested executable components; charge
//! each defined core module once and charge each reuse after its first instance again.
use crate::SandboxError;
#[cfg(all(test, not(lyracord_companion)))]
mod tests;
#[path = "admission/types.rs"]
mod types;
use wasmparser::{ComponentInstance, Instance, Parser, Payload};

#[derive(Clone, Copy, Default)]
struct Cost {
    functions: u64,
    types: u64,
    imports: u64,
    exports: u64,
    locals: u64,
    code: u64,
    metadata: u64,
}
impl Cost {
    fn add(&mut self, c: Self) -> Result<(), SandboxError> {
        self.functions += c.functions;
        self.types += c.types;
        self.imports += c.imports;
        self.exports += c.exports;
        self.locals += c.locals;
        self.code += c.code;
        self.metadata += c.metadata;
        limit(self.functions <= 2048, "functions (2048)")?;
        limit(self.types <= 1024, "types (1024)")?;
        limit(self.imports <= 128, "imports (128)")?;
        limit(self.exports <= 512, "exports (512)")?;
        limit(self.locals <= 16384, "total locals (16384)")?;
        limit(self.code <= 1024 * 1024, "total code (1 MiB)")?;
        limit(self.metadata <= 128 * 1024, "structural metadata (128 KiB)")
    }
}

fn bound(ok: bool) -> Result<(), SandboxError> {
    limit(ok, "unsupported component structure")
}
fn limit(ok: bool, which: &'static str) -> Result<(), SandboxError> {
    if ok {
        Ok(())
    } else {
        Err(SandboxError::Structure(which))
    }
}
fn parsed<T>(r: wasmparser::Result<T>) -> Result<T, SandboxError> {
    r.map_err(|_| SandboxError::Component)
}

pub(super) fn check(bytes: &[u8]) -> Result<(), SandboxError> {
    measure(bytes).map(drop)
}

fn measure(bytes: &[u8]) -> Result<Cost, SandboxError> {
    if !Parser::is_component(bytes) {
        return Err(SandboxError::Component);
    }
    let mut total = Cost::default();
    let mut modules = Vec::<(Cost, bool)>::new();
    let mut current = None;
    let mut instances = 0;
    let mut sections = 0;
    for payload in Parser::new(0).parse_all(bytes) {
        let payload = parsed(payload)?;
        let mut c = Cost::default();
        if let Some((id, r)) = payload.as_section() {
            sections += 1;
            limit(sections <= 512, "sections (512)")?;
            // Count metadata independently of type/group compression. The two
            // section ID spaces overlap; classify by payload, not section number.
            if id != 0
                && !matches!(
                    payload,
                    Payload::ModuleSection { .. }
                        | Payload::CodeSectionStart { .. }
                        | Payload::DataSection(_)
                )
            {
                c.metadata = r.end - r.start;
                limit(c.metadata <= 32 * 1024, "metadata per section (32 KiB)")?;
            }
        }
        match payload {
            Payload::ComponentSection { .. } => {
                return Err(SandboxError::Structure("component nesting"));
            }
            Payload::UnknownSection { .. } => return Err(SandboxError::Component),
            Payload::ModuleSection { .. } => {
                limit(
                    current.is_none() && modules.len() < 8,
                    "inline core modules (8)",
                )?;
                current = Some(Cost::default());
            }
            Payload::End(_) => {
                if let Some(module) = current.take() {
                    modules.push((module, false));
                }
            }
            Payload::InstanceSection(s) => {
                instances += u64::from(s.count());
                limit(instances <= 32, "instances (32)")?;
                for i in s {
                    match parsed(i)? {
                        Instance::Instantiate { module_index, args } => {
                            limit(args.len() <= 128, "instance arguments (128)")?;
                            let (cost, used) = modules
                                .get_mut(module_index as usize)
                                .ok_or(SandboxError::Component)?;
                            if std::mem::replace(used, true) {
                                total.add(*cost)?;
                            }
                        }
                        Instance::FromExports(e) => c.exports += e.len() as u64,
                    }
                }
            }
            Payload::ComponentInstanceSection(s) => {
                instances += u64::from(s.count());
                limit(instances <= 32, "instances (32)")?;
                for i in s {
                    match parsed(i)? {
                        ComponentInstance::FromExports(e) => c.exports += e.len() as u64,
                        ComponentInstance::Instantiate { .. } => {
                            return Err(SandboxError::Structure("component instantiation"));
                        }
                    }
                }
            }
            Payload::FunctionSection(s) => c.functions = s.count().into(),
            Payload::DataSection(s) => limit(s.count() <= 256, "data segments (256)")?,
            Payload::ElementSection(s) => limit(s.count() <= 128, "element segments (128)")?,
            Payload::GlobalSection(s) => limit(s.count() <= 128, "globals (128)")?,
            Payload::TableSection(s) => limit(s.count() <= 2, "tables (2)")?,
            Payload::MemorySection(s) => limit(s.count() <= 1, "memories (1)")?,
            Payload::TypeSection(s) => {
                for ty in s.into_iter_err_on_gc_types() {
                    let ty = parsed(ty)?;
                    types::signature(ty.params().len(), ty.results().len())?;
                    c.types += 1;
                }
            }
            Payload::ImportSection(s) => {
                for item in s.into_imports() {
                    parsed(item)?;
                    c.imports += 1;
                    limit(c.imports <= 128, "imports (128)")?;
                }
            }
            Payload::ExportSection(s) => c.exports = s.count().into(),
            Payload::ComponentImportSection(s) => {
                c.imports = s.count().into();
                for import in s {
                    let import = parsed(import)?;
                    if !matches!(import.ty, wasmparser::ComponentTypeRef::Instance(_))
                        || import.name.full_name() != "lyracord:plugin/host@1.0.0"
                    {
                        return Err(SandboxError::Interface);
                    }
                }
            }
            Payload::ComponentExportSection(s) => {
                c.exports = s.count().into();
                for export in s {
                    bound(!matches!(
                        parsed(export)?.kind,
                        wasmparser::ComponentExternalKind::Module
                            | wasmparser::ComponentExternalKind::Component
                    ))?;
                }
            }
            Payload::ComponentTypeSection(s) => {
                limit(
                    s.range().end - s.range().start <= 4096,
                    "component type section (4 KiB)",
                )?;
                for ty in s {
                    types::charge(parsed(ty)?, &mut c, 0)?;
                }
            }
            Payload::CoreTypeSection(s) => {
                for ty in s {
                    match parsed(ty)? {
                        wasmparser::CoreType::Rec(group) => {
                            for ty in group.types() {
                                if let wasmparser::CompositeInnerType::Func(f) =
                                    &ty.composite_type.inner
                                {
                                    types::signature(f.params().len(), f.results().len())?;
                                }
                                c.types += 1;
                            }
                        }
                        wasmparser::CoreType::Module(_) => {
                            return Err(SandboxError::Structure("external core module type"));
                        }
                    }
                }
            }
            Payload::ComponentCanonicalSection(s) => c.functions = s.count().into(),
            Payload::ComponentAliasSection(s) => {
                use wasmparser::{ComponentAlias, ComponentExternalKind, ComponentOuterAliasKind};
                limit(s.count() <= 256, "aliases per section (256)")?;
                // Only inline module definitions can contribute to the module index
                // space. Imported, exported and aliased modules would invalidate the
                // definition-to-instantiation accounting above.
                for alias in s {
                    bound(!matches!(
                        parsed(alias)?,
                        ComponentAlias::Outer {
                            kind: ComponentOuterAliasKind::CoreModule
                                | ComponentOuterAliasKind::Component,
                            ..
                        } | ComponentAlias::InstanceExport {
                            kind: ComponentExternalKind::Module | ComponentExternalKind::Component,
                            ..
                        }
                    ))?;
                }
            }
            Payload::CodeSectionEntry(body) => {
                c.code = body.as_bytes().len() as u64;
                limit(c.code <= 16 * 1024, "function body (16 KiB)")?;
                for group in parsed(body.get_locals_reader())? {
                    c.locals += u64::from(parsed(group)?.0);
                    limit(c.locals <= 256, "locals per function (256)")?;
                }
            }
            _ => {}
        }
        if let Some(module) = current.as_mut() {
            module.add(c)?;
        }
        total.add(c)?;
    }
    Ok(total)
}

#[cfg(all(test, not(lyracord_companion)))]
#[test]
fn two_instantiations_charge_two_copies_of_a_single_definition() {
    let b=wat::parse_str("(component (core module $m (func (local i32))) (core instance (instantiate $m)) (core instance (instantiate $m)))").unwrap();
    let used = measure(&b).unwrap();
    assert_eq!((used.functions, used.locals), (2, 2));
    let nested = wat::parse_str("(component (component))").unwrap();
    assert!(matches!(check(&nested), Err(SandboxError::Structure(_))));
}

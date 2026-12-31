use super::{Cost, SandboxError, limit};
use wasmparser::{ComponentType, InstanceTypeDeclaration};

pub(super) fn signature(params: usize, results: usize) -> Result<(), SandboxError> {
    limit(results <= 1, "function results (1)")?;
    limit(
        params + results <= 16,
        "function parameters plus results (16)",
    )
}

pub(super) fn charge(ty: ComponentType<'_>, c: &mut Cost, depth: u8) -> Result<(), SandboxError> {
    limit(depth <= 4, "instance type depth (4)")?;
    c.types += 1;
    match ty {
        ComponentType::Instance(items) => {
            for item in items {
                match item {
                    InstanceTypeDeclaration::Type(t) => charge(t, c, depth + 1)?,
                    InstanceTypeDeclaration::Export { .. } => c.exports += 1,
                    InstanceTypeDeclaration::Alias(_) => c.types += 1,
                    InstanceTypeDeclaration::CoreType(_) => {
                        return Err(SandboxError::Structure("core type in instance type"));
                    }
                }
            }
        }
        ComponentType::Component(_)
        | ComponentType::Defined(wasmparser::ComponentDefinedType::FixedLengthList(..)) => {
            return Err(SandboxError::Structure("unsupported component type"));
        }
        ComponentType::Func(f) => {
            signature(f.params.len(), usize::from(f.result.is_some()))?;
            c.functions += 1;
        }
        _ => {}
    }
    Ok(())
}

/// Fixed errors: compiler diagnostics can contain strings supplied by a guest.
#[derive(Debug, thiserror::Error)]
pub enum SandboxError {
    #[error("the WebAssembly interpreter could not start")]
    Interpreter,
    #[error("invalid WebAssembly component")]
    Component,
    #[error("invalid plugin manifest")]
    Manifest,
    #[error("this plugin needs a different API version")]
    Version,
    #[error("plugin folder or component does not match the manifest")]
    Identity,
    #[error("plugin file is missing, linked, or unreadable")]
    File,
    #[error("plugin file exceeds its size limit ({0} bytes)")]
    FileLimit(usize),
    #[error("component has an unknown import or incompatible interface")]
    Interface,
    #[error("component failed while describing itself")]
    Guest,
    #[error("plugin compiler worker unavailable")]
    CompilerUnavailable,
    #[error("third-party plugins unavailable: trusted compiler helper is missing or cannot start")]
    HelperUnavailable,
    #[error("compiler helper returned an incompatible or damaged response")]
    HelperProtocol,
    #[error("plugin needs too much memory or time to prepare")]
    PreparationLimit,
    #[error("plugin compilation exceeded its deadline")]
    CompileTimeout,
    #[error("component compilation limit: {0}")]
    Structure(&'static str),
}

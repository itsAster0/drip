use crate::Module;

/// A module that `check` accepted. Only `check` makes one, so the interpreter can rely on it.
#[derive(Clone, Debug)]
pub struct Checked(Module);

impl std::ops::Deref for Checked {
    type Target = Module;
    fn deref(&self) -> &Module {
        &self.0
    }
}

/// Where a module breaks a rule, and which one.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Refused {
    pub func: usize,
    pub at: usize,
    pub why: &'static str,
}

/// NOT BUILT: accepts everything for now.
pub fn check(module: Module) -> Result<Checked, Refused> {
    Ok(Checked(module))
}

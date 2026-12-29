//! Typed errors for loading modules and calling exported Drip functions.

use crate::Value;
use drip_code::Refused;
use drip_vm::Failure;
use std::fmt;

/// Why a compiled module could not be loaded into a [`Runtime`](crate::Runtime).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// The bytes could not be decoded or failed bytecode verification.
    InvalidModule {
        func: usize,
        at: usize,
        why: &'static str,
    },
    /// The module uses effects, state, scopes or sources that cannot run embedded.
    NotPure(String),
}

impl From<Refused> for LoadError {
    fn from(r: Refused) -> Self {
        Self::InvalidModule {
            func: r.func,
            at: r.at,
            why: r.why,
        }
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidModule { func, at, why } => {
                write!(f, "invalid Drip module ({func}:{at}): {why}")
            }
            Self::NotPure(why) => write!(f, "module is not pure: {why}"),
        }
    }
}

impl std::error::Error for LoadError {}

/// An explicit `fail(...)` error returned by a Drip function whose result type is `T!` or `T!MyError`.
#[derive(Clone, Debug, PartialEq)]
pub struct DripError {
    /// Enum type name, e.g. `"Error"` or `"marks.ParseErr"`.
    pub kind: String,
    /// Case name, e.g. `"Failed"` or `"BadLine"`.
    pub case: String,
    /// Positional payload values of the case.
    pub values: Vec<Value>,
    /// Extra message attached via `fail(err, "why")`, if any.
    pub message: Option<String>,
}

impl fmt::Display for DripError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(msg) = &self.message {
            write!(f, "{}.{}: {msg}", self.kind, self.case)
        } else if let [Value::Text(msg)] = self.values.as_slice() {
            write!(f, "{}.{}: {msg}", self.kind, self.case)
        } else if self.values.is_empty() {
            write!(f, "{}.{}", self.kind, self.case)
        } else {
            write!(f, "{}.{}({:?})", self.kind, self.case, self.values)
        }
    }
}

impl std::error::Error for DripError {}

/// Why a call to an exported Drip function failed.
#[derive(Clone, Debug, PartialEq)]
pub enum CallError {
    /// No exported function with this path exists in the active module.
    NotFound(String),
    /// Wrong number of arguments for the function.
    WrongArity {
        function: String,
        expected: usize,
        got: usize,
    },
    /// An argument or nested value did not match the expected Drip shape.
    Shape {
        path: String,
        expected: String,
        got: String,
    },
    /// The Drip function returned an explicit `fail(...)` error.
    Failed(DripError),
    /// Exceeded the per-call step or copy limit (including infinite loops).
    StepLimit(Failure),
    /// Exceeded the per-call or pool-wide memory limit.
    MemoryLimit(Failure),
    /// Exceeded the call stack or value nesting depth limit.
    DepthLimit(Failure),
    /// Another runtime bug in Drip code (index out of range, division by zero, overflow, etc.).
    Bug(Failure),
    /// The worker queue is full (`PoolConfig::waiting`).
    Busy,
    /// The call was cancelled or the runtime was shut down before completion.
    Cancelled,
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(name) => write!(f, "exported function `{name}` not found"),
            Self::WrongArity {
                function,
                expected,
                got,
            } => write!(f, "`{function}` expects {expected} argument(s), got {got}"),
            Self::Shape {
                path,
                expected,
                got,
            } => write!(f, "wrong shape at `{path}`: expected {expected}, got {got}"),
            Self::Failed(err) => write!(f, "Drip error: {err}"),
            Self::StepLimit(failure) => write!(f, "step limit exceeded ({failure})"),
            Self::MemoryLimit(failure) => write!(f, "memory limit exceeded ({failure})"),
            Self::DepthLimit(failure) => write!(f, "depth limit exceeded ({failure})"),
            Self::Bug(failure) => write!(f, "Drip runtime bug ({failure})"),
            Self::Busy => write!(f, "worker queue is full"),
            Self::Cancelled => write!(f, "call was cancelled"),
        }
    }
}

impl std::error::Error for CallError {}

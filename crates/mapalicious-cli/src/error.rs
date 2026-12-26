//! Why a command stopped.

use std::fmt;

/// A message for the user, and whose mistake it was.
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    /// The command line asks for something that cannot be done.
    Usage(String),
    /// Something went wrong with a file.
    Failed(String),
}

impl Failure {
    /// The exit status that goes with it.
    #[must_use]
    pub fn status(&self) -> u8 {
        match self {
            Self::Failed(_) => 1,
            Self::Usage(_) => 2,
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::Usage(message) | Self::Failed(message)) = self;
        f.write_str(message)
    }
}

impl std::error::Error for Failure {}

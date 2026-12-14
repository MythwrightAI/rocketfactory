//! Why a file is not read, said in a sentence.

use std::fmt;

/// Why a file was refused. Its [`Display`](fmt::Display) is one sentence, meant for a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Its first bytes are the signature of no format on the allowlist.
    NotAllowed,
    /// It would pass one of its format's limits.
    PastLimit {
        /// What was counted, as a person says it: "pixels", "layers".
        what: &'static str,
        /// How many the file asks for; `None` when the count itself does not fit in 64 bits.
        asked: Option<u64>,
        /// The most its format allows.
        limit: u64,
    },
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAllowed => f.write_str(
                "The file was not read: its first bytes are not the signature of a format on the allowlist.",
            ),
            Self::PastLimit { what, asked: Some(asked), limit } => {
                write!(f, "The file was not read: it asks for {asked} {what}, and its format allows at most {limit}.")
            }
            Self::PastLimit { what, asked: None, limit } => write!(
                f,
                "The file was not read: it asks for more {what} than can be counted, and its format allows at most {limit}."
            ),
        }
    }
}

impl std::error::Error for Refusal {}

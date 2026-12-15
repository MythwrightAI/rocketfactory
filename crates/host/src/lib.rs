//! rocketfactory's native host (host M1, card rocketfactory-44, decision next-a-session-served-by-a-worker-and-a-native-host): a document's session
//! ([`rocketfactory_raster::session`]) served to the process that started it, beside the desktop window, over the
//! host's own standard input and output.
//!
//! What AGENTS.md's Security asks of it, and the owner's word on how it is reached (2026-12-15):
//! - **Only its starter reaches it.** It speaks over its standard input and output alone, on every system: nothing
//!   listens, no address is made, and no secret is needed, since only the process that started it holds the pipes.
//! - **Limits before allocation.** A request is at most [`protocol::MOST_REQUEST`], refused before it is read; a reply
//!   at most [`protocol::MOST_MESSAGE`].
//! - **It ends with its starter.** When its input closes, crashed or not, it ends, with the document nobody else could
//!   reach.
//! - **It decides nothing else.** It holds no authority: it computes what its starter asks, the same commands as data
//!   the WebAssembly worker answers ([`protocol`]).

pub mod protocol;
mod serve;

pub use protocol::{Client, Request};
pub use serve::serve;

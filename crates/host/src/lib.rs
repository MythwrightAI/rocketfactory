//! rocketfactory's native host (host M1, card rocketfactory-44, its draft decision): a document's session
//! ([`rocketfactory_raster::session`]) served to the process that started it, beside the desktop window.
//!
//! What AGENTS.md's Security asks of it:
//! - **Only the person reaches it.** It listens on a Unix socket in a folder only they may open (mode 0700), the
//!   socket itself mode 0600. On Windows that is a named pipe whose access list names only its owner, which needs the
//!   system's own calls and is not built yet: [`Host::start`] refuses there in a sentence.
//! - **It proves who is calling.** A secret is made as it starts, from the system's random source, and handed only
//!   to its starter ([`Host::secret`]), never in an address. Every request carries it, compared in time that does not
//!   depend on where it differs; a request without it is refused and its connection closed.
//! - **It decides nothing else.** It holds no authority: it computes what its starter asks, the same commands as data
//!   the WebAssembly worker answers ([`protocol`]).

pub mod protocol;
#[cfg(unix)]
mod serve;

use std::io;
use std::path::{Path, PathBuf};

pub use protocol::{Client, Request};

/// A host listening, its secret, and where it listens.
#[derive(Debug)]
pub struct Host {
    #[cfg(unix)]
    listener: std::os::unix::net::UnixListener,
    path: PathBuf,
    secret: String,
}

impl Host {
    /// Listens in a folder made for it inside `under` (only the person may open it), on a socket only they may
    /// open, with a new secret.
    ///
    /// # Errors
    ///
    /// Where the folder, the socket or the secret cannot be made, in a sentence; and on a system other than Unix's,
    /// where the host's pipe is not built yet.
    pub fn start(under: &Path) -> io::Result<Self> {
        #[cfg(unix)]
        {
            serve::start(under)
        }
        #[cfg(not(unix))]
        {
            let _ = under;
            Err(io::Error::other(
                "The native host listens on a named pipe only its owner may open, on Windows, which is not built yet: use the WebAssembly worker there.",
            ))
        }
    }

    /// The socket's path, which the starter connects to.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The secret every request must carry, for the starter alone.
    #[must_use]
    pub fn secret(&self) -> &str {
        &self.secret
    }

    /// Serves one connection after another, each until it closes, until a request says `stop` or the listener fails,
    /// each request answered from one session that lives as long as the host. Its starter is its one client.
    ///
    /// A connection's failure closes that connection alone: a peer gone mid-message, a request over
    /// [`protocol::MOST_REQUEST`] (refused before it is read), or one that shows no secret within two seconds.
    ///
    /// # Errors
    ///
    /// Where the listener fails.
    pub fn serve(self) -> io::Result<()> {
        #[cfg(unix)]
        {
            serve::serve(self)
        }
        #[cfg(not(unix))]
        {
            Ok(())
        }
    }
}

//! The one error type of the host: its text is what a page reads in an `error` event.

/// A failure of an op, a route or a connection. Its `Display` text is shown to the user, so it
/// names the thing and, where there is one, the way out.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A request the host refuses or cannot satisfy, with the message for the page.
    #[error("{0}")]
    Refused(String),
    /// A write refused because the file changed since its writer read it (HTTP 409 where a route
    /// or a service request answers it), with the message for the page.
    #[error("{0}")]
    Changed(String),
    /// A site whose host is on a private network the user has not allowed; the page asks the user
    /// and opens the site again.
    #[error("{host} is on a private network ({address}) and was not allowed")]
    PrivateSite {
        /// The site's host name, as it was written (lower case, no port).
        host: String,
        /// The private address the name resolved to.
        address: String,
    },
    /// A failure of the connection to the host machine (local or SSH).
    #[error("{message}")]
    Transport {
        /// What went wrong, worded for the user.
        message: String,
        /// Retrying cannot help (host key not trusted, login refused).
        fatal: bool,
    },
    /// A file or process error on this Mac.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// A message that does not have the shape the protocol states.
    #[error("{0}")]
    BadMessage(#[from] serde_json::Error),
}

impl Error {
    /// A refusal with `message` (the common case).
    pub fn refused(message: impl Into<String>) -> Self {
        Self::Refused(message.into())
    }

    /// A connection failure that a retry may cure.
    pub fn transport(message: impl Into<String>) -> Self {
        Self::Transport {
            message: message.into(),
            fatal: false,
        }
    }

    /// A connection failure that no retry can cure.
    pub fn fatal(message: impl Into<String>) -> Self {
        Self::Transport {
            message: message.into(),
            fatal: true,
        }
    }
}

/// The result type of every fallible host call.
pub type Result<T, E = Error> = std::result::Result<T, E>;

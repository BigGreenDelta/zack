//! The hands of an agent on another machine: files, commands and terminals over any byte stream (docs/protocol.md).
//! The machine being worked on runs a [`Session`], the one who works there a [`Client`].
//!
//! A session has a level and an end. Both are kept here, on the machine itself: [`Level::Look`] runs nothing and
//! writes nothing whatever the other side asks for, and when the time is over, contact is lost or somebody ends it,
//! everything it started is stopped. [`Stopped`] says whether that really happened.
//!
//! Ported from `pi-env` (THIRD-PARTY-NOTICES.md).

mod budget;
mod client;
mod clock;
mod decode;
mod errors;
mod exec;
mod frame;
mod fs;
mod list;
mod output;
mod process;
mod pty;
mod session;
mod staged;
mod sys;

pub use client::{Call, Client, Event};
pub use clock::Clock;
pub use errors::Failure;
pub use frame::{Frame, MAX_PAYLOAD};
pub use session::{Level, Session, Stopped, Why};

/// Runs a session over stdin and stdout until it ends, then ends this process. Call it before any other thread starts:
/// a signal to stop then ends what the session started, too.
pub fn stdio(session: Session) -> ! {
    #[cfg(unix)]
    {
        let session = session.clone();
        sys::on_exit_signal(move |signal| {
            session.end();
            std::process::exit(128 + signal);
        });
    }
    let stopped = session.serve(std::io::stdin(), std::io::stdout());
    std::process::exit(i32::from(stopped.left > 0))
}

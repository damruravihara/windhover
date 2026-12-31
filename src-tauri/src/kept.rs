//! Connections kept open for a moment after sending a change.
//!
//! Reading through new mail makes one small change every few seconds. Without
//! this, each of them would need a connection and a sign-in of its own.

use crate::sync::Stream;
use async_imap::Session;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

pub struct Kept<T: Stream> {
    sessions: Mutex<Sessions<T>>,
}

struct Sessions<T: Stream> {
    /// One per account, with the ticket it was kept under.
    open: HashMap<String, (u64, Session<T>)>,
    last_ticket: u64,
}

impl<T: Stream> Default for Kept<T> {
    fn default() -> Self {
        Self {
            sessions: Mutex::new(Sessions {
                open: HashMap::new(),
                last_ticket: 0,
            }),
        }
    }
}

impl<T: Stream> Kept<T> {
    fn lock(&self) -> MutexGuard<'_, Sessions<T>> {
        self.sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Keep a session whose last command succeeded. The ticket closes it later.
    pub fn keep(&self, account_id: &str, session: Session<T>) -> u64 {
        let mut sessions = self.lock();
        sessions.last_ticket += 1;
        let ticket = sessions.last_ticket;
        sessions
            .open
            .insert(account_id.to_string(), (ticket, session));
        ticket
    }

    /// The kept session, if the server still answers. This is checked before use
    /// because repeating a failed copy or upload could store it twice.
    pub async fn take(&self, account_id: &str, patience: Duration) -> Option<Session<T>> {
        let (_, mut session) = self.lock().open.remove(account_id)?;
        // The library reports success for `noop` even if the connection was closed.
        let answer = session.run_command_and_check_ok("NOOP");
        match tokio::time::timeout(patience, answer).await {
            Ok(Ok(())) => Some(session),
            _ => None,
        }
    }

    /// The session to close once its time is up, unless it was used since.
    pub fn expire(&self, account_id: &str, ticket: u64) -> Option<Session<T>> {
        let mut sessions = self.lock();
        if sessions.open.get(account_id)?.0 != ticket {
            return None;
        }
        sessions.open.remove(account_id).map(|(_, session)| session)
    }

    /// Drop the connection of an account that was removed.
    pub fn forget(&self, account_id: &str) {
        self.lock().open.remove(account_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

    const PATIENCE: Duration = Duration::from_millis(50);
    const WORKING: &[&str] = &["TAG OK done\r\n"];

    /// A signed-in session whose server gives these answers in turn, with TAG
    /// standing for the tag of the command. After the last one it hangs up, or
    /// stays connected without answering.
    async fn session(answers: &'static [&'static str], hang_up: bool) -> Session<DuplexStream> {
        let (client, server) = tokio::io::duplex(1024);
        tokio::spawn(async move {
            let mut server = BufReader::new(server);
            let mut line = String::new();
            for answer in ["TAG OK done\r\n"].iter().chain(answers) {
                line.clear();
                if server.read_line(&mut line).await.unwrap_or(0) == 0 {
                    return;
                }
                let tag = line.split(' ').next().unwrap();
                let reply = answer.replace("TAG", tag);
                server.write_all(reply.as_bytes()).await.unwrap();
            }
            if !hang_up {
                std::future::pending::<()>().await;
            }
        });
        async_imap::Client::new(client)
            .login("me", "pass")
            .await
            .map_err(|(error, _)| error)
            .unwrap()
    }

    #[tokio::test]
    async fn a_working_session_is_used_again_by_its_own_account() {
        let kept = Kept::default();
        kept.keep("one", session(WORKING, false).await);
        assert!(kept.take("two", PATIENCE).await.is_none());
        assert!(kept.take("one", PATIENCE).await.is_some());
        assert!(kept.take("one", PATIENCE).await.is_none(), "only once");
    }

    #[tokio::test]
    async fn a_session_that_does_not_answer_is_not_used_again() {
        let cases: [(&[&str], bool); 5] = [
            (&[], false),
            (&[], true),
            (&[""], true),
            (&["* BYE idle for too long\r\n"], true),
            (&["TAG NO not now\r\n"], false),
        ];
        for (answers, hang_up) in cases {
            let kept = Kept::default();
            kept.keep("one", session(answers, hang_up).await);
            let taken = kept.take("one", PATIENCE).await;
            assert!(taken.is_none(), "{answers:?}, hang up: {hang_up}");
            assert!(kept.lock().open.is_empty());
        }
    }

    #[tokio::test]
    async fn only_the_session_that_ran_out_of_time_is_closed() {
        let kept = Kept::default();
        let first = kept.keep("one", session(WORKING, false).await);
        let reused = kept.take("one", PATIENCE).await.unwrap();
        let second = kept.keep("one", reused);
        assert!(kept.expire("one", first).is_none(), "it was used since");
        assert!(kept.expire("one", second).is_some());
        assert!(kept.expire("one", second).is_none());
    }

    #[tokio::test]
    async fn a_removed_account_leaves_no_connection() {
        let kept = Kept::default();
        kept.keep("one", session(WORKING, false).await);
        kept.forget("one");
        assert!(kept.take("one", PATIENCE).await.is_none());
    }
}

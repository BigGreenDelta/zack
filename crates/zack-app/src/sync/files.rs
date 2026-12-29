//! File transfers share the login confirmed by sync, but never become pending writes.
use super::{Login, watch};
use reqwest::Client;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::time::Duration;
use tokio::sync::oneshot;
use zack_proto::Id;

pub(crate) struct Connection {
    pub(super) runtime: tokio::runtime::Handle,
    pub(super) logins: watch::Receiver<Option<Login>>,
    pub(super) http: Client,
}

pub(crate) struct Session(Login, Client);

impl Connection {
    /// Losing the login or dropping the receiver cancels the transfer, including
    /// any outstanding request. Never resume a partial transfer under a new login.
    pub fn start<T, F>(
        &self,
        work: impl FnOnce(Session) -> F + Send + 'static,
    ) -> Option<oneshot::Receiver<T>>
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
    {
        let mut logins = self.logins.clone();
        let login = logins.borrow_and_update().clone()?;
        let http = self.http.clone();
        let (mut send, result) = oneshot::channel();
        self.runtime.spawn(async move {
            tokio::select! {
                biased;
                _ = send.closed() => return,
                _ = logins.changed() => drop(send),
                value = work(Session(login, http)) => { let _ = send.send(value); }
            }
            crate::app::wake();
        });
        Some(result)
    }
}

#[derive(Debug)]
pub(crate) enum TransferError {
    Refused,
    Interrupted,
    Destination,
}

impl Session {
    /// The file endpoints have a tighter reply budget than a sync snapshot.
    pub async fn call<T: DeserializeOwned>(
        &self,
        op: &'static str,
        input: Value,
    ) -> Result<T, TransferError> {
        use TransferError::{Interrupted, Refused};
        let target = format!("/api/v1/op/{op}");
        let body = serde_json::to_vec(&input).map_err(|_| Interrupted)?;
        let request = self.1.post(self.0.url(&target).map_err(|_| Interrupted)?);
        let mut request = self.0.sign(request, "POST", &target, &body);
        if op == "file.add" {
            request = request.header("Idempotency-Key", Id::new_v4().to_string());
        }
        let mut reply = request
            .header("Content-Type", "application/json")
            .body(body)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|_| Interrupted)?;
        if matches!(reply.status().as_u16(), 401 | 403 | 404) {
            return Err(Refused);
        }
        if !reply.status().is_success() {
            return Err(Interrupted);
        }
        let mut bytes = Vec::new();
        while let Some(part) = reply.chunk().await.map_err(|_| Interrupted)? {
            if bytes.len() + part.len() > 300 * 1024 {
                return Err(Interrupted);
            }
            bytes.extend_from_slice(&part);
        }
        let mut envelope: Value = serde_json::from_slice(&bytes).map_err(|_| Interrupted)?;
        serde_json::from_value(envelope.get_mut("data").ok_or(Interrupted)?.take())
            .map_err(|_| Interrupted)
    }
}

#[cfg(test)]
impl Connection {
    pub fn for_test(logins: watch::Receiver<Option<Login>>, http: Client) -> Self {
        Self {
            runtime: tokio::runtime::Handle::current(),
            logins,
            http,
        }
    }
}

//! What a screen asks the server directly: a report, a page of a timeline, an import, a merge. It goes
//! beside the queue, so a slow answer holds no edit up. Nothing of it is kept for later: without a
//! connection the person hears it at once.
use super::*;

pub(super) struct Ask {
    key: String,
    op: &'static str,
    input: Value,
}
/// Why there is no answer.
#[derive(Clone, Debug, PartialEq)]
pub struct No {
    /// The words of the protocol, like `stale_revision`. Empty if the server said nothing: then a
    /// write can have worked all the same, and the same key asks again without doing it twice.
    pub code: String,
    /// For people.
    pub text: String,
    /// All that the server said about it.
    pub said: Value,
}

impl Handle {
    /// Answered by [`News::Answer`] with this key. For a write the key has to be a new UUID.
    pub fn ask(&self, key: String, op: &'static str, input: Value) {
        let _ = self.asks.send(Ask { key, op, input });
    }
}

pub(super) async fn run(
    logins: watch::Receiver<Option<Login>>,
    http: reqwest::Client,
    mut asks: chan::UnboundedReceiver<Ask>,
    tell: impl Fn(News) + Clone + Send + 'static,
) {
    while let Some(ask) = asks.recv().await {
        let (login, http, tell) = (logins.borrow().clone(), http.clone(), tell.clone());
        // An import can take a while, and the report next to it does not wait for that.
        tokio::spawn(async move {
            let answer = answer(login, &http, &ask).await;
            tell(News::Answer(ask.key, answer));
        });
    }
}
async fn answer(login: Option<Login>, http: &reqwest::Client, ask: &Ask) -> Result<Value, No> {
    let no = |code: &str, text: &str| No {
        code: code.into(),
        text: text.into(),
        said: Value::Null,
    };
    let body = ask.input.to_string().into_bytes();
    let op = zack_proto::operation(ask.op);
    let Some(op) = op.filter(|op| op.parse(&body, false).is_ok()) else {
        return Err(no("invalid_input", t!("sync.check_the_fields_and_submit")));
    };
    let Some(login) = login else {
        return Err(no("", t!("voice.no_connection")));
    };
    let writes = op.kind != zack_proto::Kind::Read;
    let key = writes.then_some(&*ask.key);
    match login.post(http, ask.op, key, None, body).await {
        Ok(mut reply) => {
            let mut data = reply["data"].take();
            // What undoes this write, for a screen that offers it.
            if data.is_object() && reply["event_id"].is_string() {
                data["event_id"] = reply["event_id"].take();
            }
            Ok(data)
        }
        Err(Fail::No(said)) => Err(No {
            code: said["code"].as_str().unwrap_or("refused").into(),
            text: match said["message"].as_str() {
                _ if too_new(ask.op, &said) => t!("company.server_is_older").into(),
                Some(text) => worded(text).into_owned(),
                None => t!("sync.the_server_refused_it").into(),
            },
            said,
        }),
        Err(_) => Err(no("", t!("voice.no_connection"))),
    }
}

//! How a computer becomes one of a person's. The new one calls the one that made the line, and both
//! prove that they have the key of the line, which the Zack server never gets. Then both show the same
//! number, and a person says yes at each of them. Before that nothing is signed.
use super::{
    net,
    trust::{Known, Own, public, sign},
};
use crate::{
    error::{Error, Result},
    proof::random_hex,
};
use ed25519_dalek::SigningKey;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};
use tokio::{io::AsyncReadExt, time::timeout};
use zack_proto::{
    Id,
    road::{
        Belongs, Key, LINE_MINUTES, Side, Signed, is_line_proof, is_name, line_proof, number, unhex,
    },
};

/// One message. Many keys fit into it.
const MOST: usize = 256 * 1024;
const SOON: Duration = Duration::from_secs(20);

/// What the new computer says about itself.
#[derive(Clone, Serialize, Deserialize)]
pub struct Hello {
    pub id: Id,
    pub code: String,
    pub host: String,
    pub system: String,
    pub root: bool,
    /// The digest of its random part. The part itself follows once it has the other one.
    hides: String,
    proof: String,
}
#[derive(Serialize, Deserialize)]
struct Reply {
    random: String,
    proof: String,
}
#[derive(Serialize, Deserialize)]
struct Shows {
    random: String,
}
/// What both screens show with the number.
#[derive(Serialize, Deserialize)]
pub struct Offer {
    /// What the new one will be called.
    pub name: String,
    /// What the first one is called.
    pub first: String,
}
/// What a person at the new computer answered.
#[derive(Serialize, Deserialize)]
struct Agreed {
    yes: bool,
}
/// What the first computer decided.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Yes(Box<Welcome>),
    No(String),
}
#[derive(Serialize, Deserialize)]
pub struct Welcome {
    pub name: String,
    pub signed: Signed,
    /// What the first one is called.
    pub first: String,
    known: BTreeMap<Key, Known>,
    removed: BTreeSet<Key>,
}
/// The new computer has it on its disk.
#[derive(Serialize, Deserialize)]
pub struct Done {
    /// It is reachable after a restart, before anybody signs in there.
    pub lasts: bool,
    /// Whether the person there let agents work on it.
    #[serde(default)]
    pub agents: bool,
}

async fn send(to: &mut SendStream, what: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(what).map_err(|_| Error::invalid("message"))?;
    let size = (bytes.len() as u32).to_be_bytes();
    let sent = async {
        to.write_all(&size).await?;
        to.write_all(&bytes).await
    };
    sent.await.map_err(|_| lost())
}
async fn read<T: DeserializeOwned>(from: &mut RecvStream, wait: Duration) -> Result<T> {
    let read = async {
        let size = from.read_u32().await.ok()? as usize;
        let mut bytes = vec![0; (size <= MOST).then_some(size)?];
        AsyncReadExt::read_exact(from, &mut bytes).await.ok()?;
        serde_json::from_slice(&bytes).ok()
    };
    timeout(wait, read).await.ok().flatten().ok_or_else(lost)
}
fn lost() -> Error {
    Error::Network("The other computer does not answer any more.".into())
}
impl Hello {
    fn said(&self) -> Vec<u8> {
        let Self {
            id,
            code,
            host,
            system,
            root,
            hides,
            proof: _,
        } = self;
        serde_json::json!([id, code, host, system, root, hides])
            .to_string()
            .into_bytes()
    }
}
fn digest(random: &str) -> String {
    hex::encode(Sha256::digest(random))
}
fn is_random(text: &str) -> bool {
    unhex::<32>(text).is_some()
}

/// A new computer in front of the one that made the line.
pub struct Guest {
    pub hello: Hello,
    pub key: Key,
    pub number: String,
    connection: Connection,
    to: SendStream,
    from: RecvStream,
}
impl Guest {
    /// `line` gives the key that belongs to a code. Without the key nobody gets any further.
    pub async fn receive(
        connection: Connection,
        me: &Key,
        line: impl FnOnce(&str) -> Option<String>,
    ) -> Result<Self> {
        let key = Key(*connection.remote_id().as_bytes());
        let streams = timeout(SOON, connection.accept_bi()).await;
        let (mut to, mut from) = streams.ok().and_then(|s| s.ok()).ok_or_else(lost)?;
        let hello: Hello = read(&mut from, SOON).await?;
        let wrong = || Error::invalid("A computer came with a line that is not from here.");
        // Both are shown to a person.
        let plain = |text: &str| (1..=80).contains(&text.len()) && !text.contains(char::is_control);
        if !plain(&hello.host) || !plain(&hello.system) {
            return Err(wrong());
        }
        let line = line(&hello.code).ok_or_else(wrong)?;
        if !is_line_proof(&hello.proof, &line, Side::New, &key, me, &hello.said()) {
            return Err(wrong());
        }
        let random = random_hex::<32>();
        let said = format!("{random}{}", hello.hides);
        let reply = Reply {
            proof: hex::encode(line_proof(&line, Side::Known, &key, me, said.as_bytes())),
            random,
        };
        send(&mut to, &reply).await?;
        let shows: Shows = read(&mut from, SOON).await?;
        if !is_random(&shows.random) || digest(&shows.random) != hello.hides {
            return Err(wrong());
        }
        let random = [shows.random.as_bytes(), reply.random.as_bytes()];
        Ok(Self {
            number: number(&line, &key, me, random),
            hello,
            key,
            connection,
            to,
            from,
        })
    }
    pub async fn offer(&mut self, name: &str, first: &str) -> Result<()> {
        let (name, first) = (name.into(), first.into());
        send(&mut self.to, &Offer { name, first }).await
    }
    /// What a person at the new computer says.
    pub async fn agreed(&mut self) -> Result<bool> {
        let wait = Duration::from_secs(LINE_MINUTES as u64 * 60);
        read(&mut self.from, wait)
            .await
            .map(|said: Agreed| said.yes)
    }
    pub fn connection(&self) -> Connection {
        self.connection.clone()
    }
    /// What the persons at both computers said yes to.
    pub fn sign(&self, own: &Own, name: &str, reaches: bool) -> Signed {
        let word = Belongs {
            person: own.person,
            key: &self.key,
            name,
            system: &self.hello.system,
            reaches,
            at: crate::now().timestamp_millis(),
            by: &self.key,
        };
        sign(&own.secret(), word)
    }
    /// Returns once the new computer has it. It is one of them in any case.
    pub async fn welcome(mut self, own: &Own, name: &str, signed: Signed) -> Result<Done> {
        let first = own.known.get(&own.me()).map(|me| me.name.clone());
        let known = own
            .known
            .iter()
            .filter(|(key, _)| !own.removed.contains(key));
        let welcome = Welcome {
            name: name.into(),
            signed,
            first: first.unwrap_or_default(),
            known: known.map(|(key, known)| (*key, known.clone())).collect(),
            removed: own.removed.clone(),
        };
        send(&mut self.to, &Decision::Yes(Box::new(welcome))).await?;
        let done = read(&mut self.from, SOON).await;
        self.connection.close(0_u8.into(), b"");
        done
    }
    pub async fn refuse(mut self, why: &str) {
        let _ = send(&mut self.to, &Decision::No(why.into())).await;
        let _ = self.to.finish();
        let _ = timeout(Duration::from_secs(3), self.connection.closed()).await;
    }
}

/// What the Zack server said when the code was used.
#[derive(Clone, Serialize, Deserialize)]
pub struct Entered {
    pub id: Id,
    /// The key of the computer that made the line. It proves itself with the key of the line, so the
    /// server cannot name another one.
    pub by: Key,
    pub person: Id,
    pub relay: String,
}
/// The new computer after somebody said yes.
pub struct Joined {
    pub own: Own,
    pub name: String,
    pub first: String,
    to: SendStream,
    connection: Connection,
    /// The connection lives as long as this.
    _endpoint: iroh::Endpoint,
}
/// Calls the computer that made the line. `asks` gets the number as soon as both have it, and returns
/// what the person here says: `None` is no, and `Some` says whether agents may work here.
pub async fn ask(
    secret: &SigningKey,
    entered: &Entered,
    (code, line): (&str, &str),
    (host, system, root): (&str, &str, bool),
    asks: impl AsyncFnOnce(&Offer, &str) -> Result<Option<bool>>,
) -> Result<Joined> {
    let endpoint = net::endpoint(secret.to_bytes(), &entered.relay, &[], net::system()).await?;
    let at = net::at(&entered.by, &entered.relay)?;
    let away = || {
        Error::Network(
            "The computer that made this line does not answer. It has to stay on, with the line on its screen."
                .into(),
        )
    };
    let connection = timeout(SOON * 2, endpoint.connect(at, net::JOIN)).await;
    let connection = connection.ok().and_then(|c| c.ok()).ok_or_else(away)?;
    let (mut to, mut from) = connection.open_bi().await.map_err(|_| away())?;
    let (me, by) = (public(secret), &entered.by);
    let random = random_hex::<32>();
    let mut hello = Hello {
        id: entered.id,
        code: code.into(),
        host: host.into(),
        system: system.into(),
        root,
        hides: digest(&random),
        proof: String::new(),
    };
    hello.proof = hex::encode(line_proof(line, Side::New, &me, by, &hello.said()));
    send(&mut to, &hello).await?;
    let reply: Reply = read(&mut from, SOON).await?;
    let said = format!("{}{}", reply.random, hello.hides);
    if !is_line_proof(&reply.proof, line, Side::Known, &me, by, said.as_bytes()) {
        return Err(Error::invalid(
            "The computer that answered did not make this line. Nothing was opened.",
        ));
    }
    send(
        &mut to,
        &Shows {
            random: random.clone(),
        },
    )
    .await?;
    let offer: Offer = read(&mut from, SOON).await?;
    if !is_name(&offer.name) || !is_name(&offer.first) {
        return Err(lost());
    }
    let random = [random.as_bytes(), reply.random.as_bytes()];
    let number = number(line, &me, by, random);
    let wait = Duration::from_secs(LINE_MINUTES as u64 * 60);
    let mut agents = false;
    let welcome = {
        let mut decided = std::pin::pin!(read::<Decision>(&mut from, wait));
        // The other person may say no while this one still thinks.
        let early = tokio::select! {
            said = asks(&offer, &number) => {
                let said = said?;
                let yes = said.is_some();
                agents = said == Some(true);
                send(&mut to, &Agreed { yes }).await?;
                if !yes {
                    let _ = to.finish();
                    let _ = timeout(Duration::from_secs(3), connection.closed()).await;
                    return Err(Error::invalid("Nothing was opened."));
                }
                None
            }
            early = &mut decided => Some(early?),
        };
        match early {
            Some(Decision::No(why)) => return Err(Error::Invalid(why)),
            // Nobody here said yes, so this counts for nothing.
            Some(Decision::Yes(_)) => return Err(lost()),
            None => match decided.await? {
                Decision::Yes(welcome) => *welcome,
                Decision::No(why) => return Err(Error::Invalid(why)),
            },
        }
    };
    if welcome.name != offer.name {
        return Err(lost());
    }
    let mut own = Own::new(secret, entered.person, entered.relay.clone());
    let there = welcome.known.get(by).cloned();
    let (Some(there), true) = (there, is_name(&welcome.name)) else {
        return Err(lost());
    };
    let myself = Known {
        name: welcome.name.clone(),
        reaches: welcome.signed.reaches && there.reaches,
    };
    (own.agents_allowed, own.agents_opened) = (agents, agents);
    own.known = welcome.known;
    own.known.insert(me, myself);
    own.removed = welcome.removed;
    // Whoever let this one in may come here, also if it may not go to all others.
    own.allowed.insert(*by);
    Ok(Joined {
        own,
        name: welcome.name,
        first: welcome.first,
        to,
        connection,
        _endpoint: endpoint,
    })
}
impl Joined {
    pub async fn done(mut self, lasts: bool) {
        // The first computer knows it anyway. This only tells it what to write on its screen.
        let agents = self.own.agents_allowed;
        if send(&mut self.to, &Done { lasts, agents }).await.is_ok() {
            let _ = self.to.finish();
            let _ = timeout(Duration::from_secs(5), self.connection.closed()).await;
        }
    }
}

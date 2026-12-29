//! The way out to the internet, for everything that somebody else decides the address of: which
//! addresses count, how a client is built, and how many calls run at once.
use crate::calls::refuse;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::Notify;
use zack_proto::{ApiError, ErrorCode, Id};

/// Calls at the same time: of one person or agent, of their workspace, and of everybody.
pub(crate) const AT_ONCE: [usize; 3] = [4, 16, 64];

/// Stands in for the public internet in tests. Only code can set it, never the environment.
#[derive(Clone, Default)]
pub struct Outside {
    /// A root certificate in PEM next to the public ones.
    pub root: Option<Vec<u8>>,
    /// Answers for these names instead of DNS.
    pub names: HashMap<String, Vec<SocketAddr>>,
    /// Exactly these addresses count as public.
    pub open: Vec<SocketAddr>,
}

/// Whether an address is reachable from anywhere. The server stands in a private network,
/// so a name that leads there would let a caller look around in it.
pub(crate) fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            // The metadata and DNS service of Azure has a public looking address.
            let azure = ip == Ipv4Addr::new(168, 63, 129, 16);
            !matches!(
                (a, b, c),
                (0 | 10 | 127, ..)
                    | (100, 64..=127, _)
                    | (169, 254, _)
                    | (172, 16..=31, _)
                    | (192, 0, 0 | 2)
                    | (192, 88, 99)
                    | (192, 168, _)
                    | (198, 18 | 19, _)
                    | (198, 51, 100)
                    | (203, 0, 113)
                    | (224..=255, ..)
            ) && !azure
        }
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(ip) => public(ip.into()),
            None => global(ip),
        },
    }
}
/// Only 2000::/3 is handed out. Inside it, tunnels and documentation lead elsewhere.
fn global(ip: Ipv6Addr) -> bool {
    let [a, b, ..] = ip.segments();
    matches!(a, 0x2000..=0x3fff)
        && !(a == 0x2001 && (b < 0x200 || b == 0xdb8))
        && a != 0x2002
        && !(a == 0x3fff && b < 0x1000)
}

#[derive(Debug)]
pub(crate) struct NotPublic;
impl std::fmt::Display for NotPublic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("an address of this name is not public")
    }
}
impl std::error::Error for NotPublic {}

/// Looks a name up once and connects to exactly what it checked.
struct Lookup(Outside);
impl Lookup {
    fn check(&self, found: Vec<SocketAddr>) -> Result<Vec<SocketAddr>, NotPublic> {
        let fine = |a: &SocketAddr| public(a.ip()) || self.0.open.contains(a);
        // One private address among public ones is an attack or a mistake.
        if found.is_empty() || !found.iter().all(fine) {
            return Err(NotPublic);
        }
        Ok(found)
    }
}
impl Resolve for Lookup {
    fn resolve(&self, name: Name) -> Resolving {
        let lookup = Self(self.0.clone());
        Box::pin(async move {
            let found = match lookup.0.names.get(name.as_str()) {
                Some(found) => found.clone(),
                // The last dot keeps the search list of the machine out of it.
                None => tokio::net::lookup_host((format!("{}.", name.as_str()), 443))
                    .await?
                    .collect(),
            };
            Ok(Box::new(lookup.check(found)?.into_iter()) as Addrs)
        })
    }
}

/// A client that only reaches public addresses, over TLS, and does nothing on its own.
pub(crate) fn builder(outside: Option<&Outside>) -> reqwest::ClientBuilder {
    let outside = outside.cloned().unwrap_or_default();
    zack_proto::http::trusting(outside.root.as_deref())
        // A proxy from the environment would connect to addresses nobody checked.
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        // A second attempt on its own could charge somebody twice.
        .retry(reqwest::retry::never())
        .referer(false)
        .connect_timeout(Duration::from_secs(10))
        .dns_resolver(Arc::new(Lookup(outside)))
}

/// Who is on a call, as a workspace and an actor.
#[derive(Default)]
struct Taken {
    who: Mutex<Vec<(Id, Id)>>,
    freed: Notify,
}
#[derive(Clone)]
pub(crate) struct Seats(Arc<Taken>, [usize; 3]);
impl Seats {
    pub fn new(most: [usize; 3]) -> Self {
        Self(Arc::default(), most)
    }
    /// The same, with the refusal a caller gets.
    pub fn seat(&self, workspace: Id, actor: Id) -> Result<Seat, ApiError> {
        self.enter(workspace, actor).ok_or_else(|| {
            refuse(
                ErrorCode::RateLimited,
                "Too many calls are running.",
                "Wait until one of them is done.",
            )
        })
    }
    pub fn enter(&self, workspace: Id, actor: Id) -> Option<Seat> {
        let mut who = crate::lock(&self.0.who);
        let theirs = who.iter().filter(|(w, _)| *w == workspace);
        let mine = theirs.clone().filter(|(_, a)| *a == actor);
        let taken = [mine.count(), theirs.count(), who.len()];
        if taken.iter().zip(self.1).any(|(taken, most)| *taken >= most) {
            return None;
        }
        who.push((workspace, actor));
        Some(Seat(self.0.clone(), (workspace, actor)))
    }
    /// Waits until there is one.
    pub async fn wait(&self, workspace: Id, actor: Id) -> Seat {
        loop {
            let mut freed = std::pin::pin!(self.0.freed.notified());
            // From here on nobody leaves unnoticed.
            freed.as_mut().enable();
            if let Some(seat) = self.enter(workspace, actor) {
                return seat;
            }
            freed.await;
        }
    }
}
/// One running call. Leaves when it ends, whether somebody reads its answer or not.
pub(crate) struct Seat(Arc<Taken>, (Id, Id));
impl Drop for Seat {
    fn drop(&mut self) {
        let mut who = crate::lock(&self.0.who);
        if let Some(at) = who.iter().position(|who| *who == self.1) {
            who.swap_remove(at);
        }
        drop(who);
        self.0.freed.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seats_count_for_an_actor_and_for_a_workspace() {
        let seats = Seats::new(AT_ONCE);
        let id = Id::from_u128;
        // Another connection of the same agent is the same agent.
        let mut taken: Vec<_> = (0..4).map(|_| seats.enter(id(1), id(1)).unwrap()).collect();
        assert!(seats.enter(id(1), id(1)).is_none());
        for actor in 2..=4 {
            taken.extend((0..4).map(|_| seats.enter(id(1), id(actor)).unwrap()));
        }
        assert!(seats.enter(id(1), id(5)).is_none(), "the workspace is full");
        assert!(seats.enter(id(2), id(5)).is_some(), "another one is not");
        taken.clear();
        assert!(seats.enter(id(1), id(1)).is_some());
        assert!(crate::lock(&seats.0.who).is_empty());
    }

    #[test]
    fn only_addresses_of_the_open_internet_count_as_public() {
        for text in [
            "1.1.1.1",
            "100.128.0.1",
            "172.32.0.1",
            "192.0.1.1",
            "2606:4700::1111",
            "::ffff:1.1.1.1",
        ] {
            assert!(public(text.parse().unwrap()), "{text}");
        }
        for text in [
            "0.0.0.0",
            "10.1.2.3",
            "100.64.0.1",
            "100.100.100.200",
            "127.0.0.1",
            "127.9.9.9",
            "168.63.129.16",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.0.0.8",
            "192.168.1.1",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "::7f00:1",
            "64:ff9b::a9fe:a9fe",
            "2001::1",
            "2001:db8::1",
            "2002:7f00:1::",
            "fc00::1",
            "fd00:ec2::254",
            "fe80::1",
            "fec0::1",
            "ff02::1",
        ] {
            assert!(!public(text.parse().unwrap()), "{text}");
        }
    }
}

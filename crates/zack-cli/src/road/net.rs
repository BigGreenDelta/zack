//! The network: iroh with our own relay and nothing else. Nobody but the Zack server is ever asked,
//! and names are looked up by the system. Everything goes through the relay for now, so no port opens.
use crate::error::{Error, Result};
use iroh::{
    Endpoint, EndpointAddr, EndpointId, NetReportConfig, RelayMode, RelayProtocolVersion, RelayUrl,
    SecretKey,
    dns::{BoxIter, DnsError, DnsResolver, Resolver, TxtRecordData},
    endpoint::{
        ConnectOptions, Connection, IdleTimeout, PortmapperConfig, QuicTransportConfig, presets,
    },
};
use n0_error::AnyError;
use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    pin::Pin,
    sync::Arc,
    time::Duration,
};
use zack_proto::road::Key;
use zeroize::Zeroizing;

/// A shell and whatever else `ssh` does. The number goes up with a change that an older one cannot
/// read, and then both are offered for a while.
pub const ROAD: &[u8] = b"zack/road/1";
/// The screen of a computer, for one job of one agent. See docs/SCREENS.md.
pub const SCREEN: &[u8] = b"zack/screen/1";
/// Adding a computer.
pub const JOIN: &[u8] = b"zack/computer-join/1";

/// How names are looked up. Tests have their own.
pub type Lookup = Arc<
    dyn Fn(String) -> Pin<Box<dyn Future<Output = io::Result<Vec<IpAddr>>> + Send>> + Send + Sync,
>;
/// As every other program on this computer does it.
pub fn system() -> Lookup {
    Arc::new(|host| {
        Box::pin(async move {
            let found = tokio::net::lookup_host((host, 0)).await?;
            Ok(found.map(|at| at.ip()).collect())
        })
    })
}
struct Names(Lookup);
impl std::fmt::Debug for Names {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Names")
    }
}
type Found<T> = Pin<Box<dyn Future<Output = Result<BoxIter<T>, DnsError>> + Send>>;
impl Names {
    fn find<T: Send + 'static>(&self, host: String, pick: fn(IpAddr) -> Option<T>) -> Found<T> {
        let found = (self.0)(host);
        Box::pin(async move {
            let found = found.await.map_err(AnyError::from)?;
            let found: Vec<T> = found.into_iter().filter_map(pick).collect();
            Ok(Box::new(found.into_iter()) as BoxIter<T>)
        })
    }
}
impl Resolver for Names {
    fn lookup_ipv4(&self, host: String) -> Found<Ipv4Addr> {
        self.find(host, |ip| match ip {
            IpAddr::V4(ip) => Some(ip),
            IpAddr::V6(_) => None,
        })
    }
    fn lookup_ipv6(&self, host: String) -> Found<Ipv6Addr> {
        self.find(host, |ip| match ip {
            IpAddr::V6(ip) => Some(ip),
            IpAddr::V4(_) => None,
        })
    }
    /// Only an address book in the name system would need this, and there is none.
    fn lookup_txt(&self, _host: String) -> Found<TxtRecordData> {
        Box::pin(async { Ok(Box::new(std::iter::empty()) as BoxIter<_>) })
    }
    fn clear_cache(&self) {}
    fn reset(&self) -> Box<dyn Resolver> {
        Box::new(Self(self.0.clone()))
    }
}

/// This computer at the relay.
pub async fn endpoint(
    secret: [u8; 32],
    relay: &str,
    accept: &[&[u8]],
    names: Lookup,
) -> Result<Endpoint> {
    let secret = Zeroizing::new(secret);
    let relay = url(relay)?;
    let mut builder = Endpoint::builder(presets::Minimal)
        .secret_key(SecretKey::from_bytes(&secret))
        .alpns(accept.iter().map(|name| name.to_vec()).collect())
        .relay_mode(RelayMode::custom([relay.clone()]))
        .min_relay_protocol_version(RelayProtocolVersion::V3)
        .dns_resolver(DnsResolver::custom(Names(names)))
        .portmapper_config(PortmapperConfig::Disabled)
        .net_report_config({
            // The one question that finds the relay where only web traffic passes.
            let mut only = NetReportConfig::minimal();
            only.https_probes = true;
            only
        })
        .clear_ip_transports();
    if through_proxy(&relay) {
        builder = builder.proxy_from_env();
    }
    let endpoint = builder.bind().await;
    endpoint.map_err(|e| {
        Error::Network(format!(
            "The way to your other computers does not open: {e}"
        ))
    })
}
/// After so long without a sign of the other side a screen is let go. Both sides keep to the shorter time of the two.
const SCREEN_SILENCE: Duration = Duration::from_secs(6);
/// Goes to another computer. `None`: nobody answers there.
pub async fn connect(endpoint: &Endpoint, at: EndpointAddr, what: &[u8]) -> Option<Connection> {
    if what != SCREEN {
        return endpoint.connect(at, what).await.ok();
    }
    let silence = IdleTimeout::try_from(SCREEN_SILENCE).ok();
    let transport = QuicTransportConfig::builder()
        .max_idle_timeout(silence)
        .keep_alive_interval(Duration::from_secs(1))
        .default_path_keep_alive_interval(Duration::from_secs(1))
        .build();
    let options = ConnectOptions::new().with_transport_config(transport);
    let connection = endpoint.connect_with_opts(at, what, options).await.ok()?;
    connection.await.ok()
}
fn url(relay: &str) -> Result<RelayUrl> {
    relay
        .parse()
        .map_err(|_| Error::invalid(format!("{relay} is no address for a relay.")))
}
pub fn at(key: &Key, relay: &str) -> Result<EndpointAddr> {
    let id = EndpointId::from_bytes(&key.0).map_err(|_| Error::invalid("not a key"))?;
    Ok(EndpointAddr::new(id).with_relay_url(url(relay)?))
}
/// iroh does not know `NO_PROXY`.
fn through_proxy(relay: &RelayUrl) -> bool {
    let host = relay.host_str().unwrap_or_default();
    let not = ["NO_PROXY", "no_proxy"]
        .iter()
        .find_map(|name| std::env::var(name).ok());
    !is_local(host) && !is_excepted(host, not.as_deref().unwrap_or_default())
}
fn is_local(host: &str) -> bool {
    let ip = host.trim_matches(['[', ']']).parse::<IpAddr>();
    host == "localhost" || ip.is_ok_and(|ip| ip.is_loopback())
}
fn is_excepted(host: &str, list: &str) -> bool {
    let names = list
        .split(',')
        .map(|name| name.trim().trim_start_matches('.'));
    let is = |name: &str| host == name || host.strip_suffix(name).is_some_and(|h| h.ends_with('.'));
    names
        .filter(|name| !name.is_empty())
        .any(|name| name == "*" || is(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hosts_that_need_no_proxy() {
        for (host, list, not) in [
            ("zack.example.com", "example.com", true),
            ("zack.example.com", "a, .example.com", true),
            ("zack.example.com", "*", true),
            ("zack.example.com", "ample.com", false),
            ("zack.example.com", "", false),
        ] {
            assert_eq!(is_excepted(host, list), not, "{list}");
        }
        assert!(is_local("127.0.0.1") && is_local("[::1]") && !is_local("example.com"));
    }
}

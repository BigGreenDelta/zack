//! A key that Zack uses itself: its host, where it goes in a request, and what a
//! release of it means in words.
use crate::{KeyName, Kind, Minutes, OpChannel, OpSpec, types::ErrorCode};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    str::FromStr,
};
use zeroize::Zeroizing;

/// An exact, public looking DNS name. No address, port, wildcard or trailing dot.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Host(String);
impl Host {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl FromStr for Host {
    type Err = ErrorCode;
    fn from_str(s: &str) -> Result<Self, ErrorCode> {
        let labels: Vec<&str> = s.split('.').collect();
        let label = |l: &&str| {
            (1..=63).contains(&l.len())
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        };
        // Every spelling of an IPv4 address ends in a label that starts with a digit.
        let named = labels
            .last()
            .is_some_and(|l| l.starts_with(|c: char| c.is_ascii_lowercase()));
        if s.len() > 253 || labels.len() < 2 || !named || !labels.iter().all(label) {
            return Err(ErrorCode::InvalidInput);
        }
        Ok(Self(s.into()))
    }
}
impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where the key goes in a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Bearer,
    /// The key is the user name, with an empty password.
    BasicUser,
    /// The key is the password of this user name.
    BasicPassword(String),
    /// The value of this header, in lower case.
    Header(String),
}
impl FromStr for Place {
    type Err = ErrorCode;
    fn from_str(s: &str) -> Result<Self, ErrorCode> {
        match s.split_once(':') {
            None if s == "bearer" => return Ok(Self::Bearer),
            None if s == "basic_user" => return Ok(Self::BasicUser),
            Some(("basic_password", user))
                if (1..=128).contains(&user.len())
                    && user.bytes().all(|b| b.is_ascii_graphic() && b != b':') =>
            {
                return Ok(Self::BasicPassword(user.into()));
            }
            Some(("header", name)) => {
                let name = name.to_ascii_lowercase();
                if name == "authorization" || caller_may_set(&name) {
                    return Ok(Self::Header(name));
                }
            }
            _ => {}
        }
        Err(ErrorCode::InvalidInput)
    }
}
impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bearer => f.write_str("bearer"),
            Self::BasicUser => f.write_str("basic_user"),
            Self::BasicPassword(user) => write!(f, "basic_password:{user}"),
            Self::Header(name) => write!(f, "header:{name}"),
        }
    }
}

macro_rules! text_wire {
    ($ty:ident, $pattern:literal) => {
        impl Serialize for $ty {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.collect_str(self)
            }
        }
        impl<'de> Deserialize<'de> for $ty {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                String::deserialize(d)?.parse().map_err(D::Error::custom)
            }
        }
        impl JsonSchema for $ty {
            fn schema_name() -> std::borrow::Cow<'static, str> {
                stringify!($ty).into()
            }
            fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
                schemars::json_schema!({"type":"string","pattern":$pattern})
            }
        }
    };
}
text_wire!(Host, "^([a-z0-9-]+\\.)+[a-z][a-z0-9-]*$");
text_wire!(
    Place,
    "^(bearer|basic_user|basic_password:[!-9;-~]+|header:[A-Za-z0-9!#$%&'*+.^_`|~-]+)$"
);

/// The one host a key is for. Part of the key version and of its encryption binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyUse {
    pub host: Host,
    pub place: Place,
}
/// Shorter values cannot be taken out of an answer without damaging it.
const SHORTEST: usize = 8;
impl KeyUse {
    /// Whether this value fits into its place and can be found again in an answer.
    pub fn accepts(&self, value: &str) -> bool {
        let fits = match self.place {
            Place::BasicUser => !value.contains(':') && !value.chars().any(char::is_control),
            Place::BasicPassword(_) => !value.chars().any(char::is_control),
            Place::Bearer => value.bytes().all(|b| b.is_ascii_graphic()),
            Place::Header(_) => {
                value.bytes().all(|b| (b' '..=b'~').contains(&b)) && value.trim() == value
            }
        };
        fits && value.len() >= SHORTEST
    }
    /// The header Zack adds, and its value.
    pub fn header(&self, value: &str) -> (&str, Zeroizing<String>) {
        let basic = |user: &str, password: &str| {
            let pair = Zeroizing::new(format!("{user}:{password}"));
            let text = Zeroizing::new(base64(pair.as_bytes(), false, true));
            Zeroizing::new(format!("Basic {}", *text))
        };
        match &self.place {
            Place::Bearer => ("authorization", Zeroizing::new(format!("Bearer {value}"))),
            Place::BasicUser => ("authorization", basic(value, "")),
            Place::BasicPassword(user) => ("authorization", basic(user, value)),
            Place::Header(name) => (name.as_str(), Zeroizing::new(value.to_owned())),
        }
    }
    /// Every form of the key that Zack can produce itself, for the scrubber.
    pub fn forms(&self, value: &str) -> Vec<Zeroizing<Vec<u8>>> {
        let mut plain = vec![Zeroizing::new(value.to_owned())];
        // "Token abc" in a header: a service would repeat the second word alone.
        if let (Place::Header(_), Some((_, word))) = (&self.place, value.rsplit_once(' '))
            && word.len() >= SHORTEST
        {
            plain.push(Zeroizing::new(word.to_owned()));
        }
        let (_, sent) = self.header(value);
        let mut forms: Vec<Zeroizing<Vec<u8>>> = Vec::new();
        if let Some(pair) = sent.strip_prefix("Basic ") {
            let bare = pair.trim_end_matches('=');
            for text in [pair, bare] {
                forms.push(Zeroizing::new(text.as_bytes().to_vec()));
                let url = text.replace('+', "-").replace('/', "_");
                forms.push(Zeroizing::new(url.into_bytes()));
            }
        }
        for text in &plain {
            let bytes = text.as_bytes();
            forms.push(Zeroizing::new(bytes.to_vec()));
            for keep in [&b"-._~"[..], b"-._~!*'()", b"-._*", b""] {
                for upper in [true, false] {
                    let escaped = percent(bytes, keep, upper);
                    // A form post writes a space as a plus sign.
                    forms.push(Zeroizing::new(escaped.replace("%20", "+").into_bytes()));
                    forms.push(Zeroizing::new(escaped.into_bytes()));
                }
            }
            let quoted = Zeroizing::new(serde_json::Value::from(text.as_str()).to_string());
            let quoted = &quoted[1..quoted.len() - 1];
            forms.push(Zeroizing::new(quoted.replace('/', "\\/").into_bytes()));
            forms.push(Zeroizing::new(quoted.as_bytes().to_vec()));
            // Base64 of any text around the key. The characters at both ends also
            // depend on their neighbours, so they stay.
            for before in 0..3 {
                let mut padded = Zeroizing::new(vec![0; before]);
                padded.extend_from_slice(bytes);
                for url in [false, true] {
                    let text = Zeroizing::new(base64(&padded, url, false));
                    let inner = &text[(8 * before).div_ceil(6)..8 * padded.len() / 6];
                    forms.push(Zeroizing::new(inner.as_bytes().to_vec()));
                }
            }
        }
        forms.sort_by(|a, b| a.as_slice().cmp(b.as_slice()));
        forms.dedup();
        forms
    }
}

fn percent(bytes: &[u8], keep: &[u8], upper: bool) -> String {
    let mut text = String::with_capacity(bytes.len() * 3);
    for b in bytes {
        if b.is_ascii_alphanumeric() || keep.contains(b) {
            text.push(char::from(*b));
        } else if upper {
            text.push_str(&format!("%{b:02X}"));
        } else {
            text.push_str(&format!("%{b:02x}"));
        }
    }
    text
}
fn base64(bytes: &[u8], url: bool, pad: bool) -> String {
    let set = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let last = if url { b"-_" } else { b"+/" };
    let mut text = String::with_capacity(bytes.len() * 4 / 3 + 4);
    for group in bytes.chunks(3) {
        let n = group
            .iter()
            .chain([&0, &0])
            .take(3)
            .fold(0usize, |n, b| n << 8 | usize::from(*b));
        for i in 0..=group.len() {
            let digit = n >> (18 - 6 * i) & 63;
            let c = set
                .get(digit)
                .copied()
                .unwrap_or_else(|| last[digit - set.len()]);
            text.push(char::from(c));
        }
        if pad {
            (group.len()..3).for_each(|_| text.push('='));
        }
    }
    text
}

/// Not in the registry: its answer is a stream from somebody else and not a record.
/// Both transports answer it beside the operations.
pub const KEY_CALL: &str = "key.call";
/// One request that Zack sends with a key. Zack adds the key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyCallInput {
    pub r#ref: KeyName,
    #[schemars(regex(pattern = "^(GET|HEAD|POST|PUT|PATCH|DELETE|OPTIONS)$"))]
    pub method: String,
    /// A path such as /v1/refunds, or a full address at the host of the key.
    #[schemars(length(min = 1, max = 8192))]
    pub url: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub body: Option<String>,
    /// For a body that is not text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub body_base64: Option<String>,
}
/// The answer of the service as one value. The key is taken out of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyCallOutput {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub body_base64: Option<String>,
}
impl KeyCallOutput {
    pub fn new(status: u16, headers: Vec<(String, String)>, bytes: Vec<u8>) -> Self {
        let (body, body_base64) = match String::from_utf8(bytes) {
            Ok(text) => (Some(text), None),
            Err(error) => (None, Some(base64(error.as_bytes(), false, true))),
        };
        Self {
            status,
            headers,
            body,
            body_base64,
        }
    }
}
pub(crate) fn key_call_spec() -> OpSpec {
    OpSpec {
        name: KEY_CALL.into(),
        kind: Kind::Destructive,
        channel: OpChannel::Public,
        group: Some("zack_key".into()),
        input_schema: crate::registry::schema::<KeyCallInput>(),
        output_schema: crate::registry::schema::<KeyCallOutput>(),
    }
}

/// Request headers a caller of `key.call` may choose. The others say who is asking,
/// where the message ends or which part of the answer comes back.
pub fn caller_may_set(name: &str) -> bool {
    const REFUSED: &[&str] = &[
        "accept-encoding",
        "authorization",
        "connection",
        "content-encoding",
        "content-length",
        "cookie",
        "expect",
        "forwarded",
        "host",
        "http2-settings",
        "if-range",
        "keep-alive",
        "range",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
        "via",
        "x-real-ip",
    ];
    let name = name.to_ascii_lowercase();
    !name.is_empty()
        && name.len() <= 100
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
        && !REFUSED.contains(&name.as_str())
        && !["proxy-", "x-forwarded-", "x-zack-"]
            .iter()
            .any(|p| name.starts_with(p))
}

/// What the person allows, in the words of the card.
pub fn release_says(keys: &[(KeyName, Option<Host>)], minutes: Minutes, show: bool) -> Vec<String> {
    let list = |names: Vec<&str>| match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.concat(),
    };
    let hosts: BTreeSet<&str> = keys
        .iter()
        .filter(|_| !show)
        .filter_map(|(_, host)| host.as_ref().map(Host::as_str))
        .collect();
    let called = |host: &Option<Host>| !show && host.is_some();
    let seen: Vec<&str> = keys
        .iter()
        .filter(|(_, host)| !called(host))
        .map(|(key, _)| key.parts().1)
        .collect();
    let mut says = Vec::new();
    if !hosts.is_empty() {
        let time = match u16::from(minutes) {
            n if n < 120 => format!("{n} minutes"),
            n => format!("{} hours", n / 60),
        };
        let it = if keys.len() - seen.len() == 1 {
            "the key"
        } else {
            "these keys"
        };
        let hosts = list(hosts.into_iter().collect());
        says.push(format!(
            "The agent may call {hosts} for {time}. It never sees {it}."
        ));
    }
    match seen.len() {
        0 => {}
        _ if !says.is_empty() => says.push(format!("The agent will see {}.", list(seen))),
        1 => says.push("The agent will see this key.".into()),
        _ => says.push("The agent will see these keys.".into()),
    }
    says
}

#[cfg(test)]
mod tests {
    use super::*;

    fn using(place: &str) -> KeyUse {
        KeyUse {
            host: "api.stripe.com".parse().unwrap(),
            place: place.parse().unwrap(),
        }
    }

    #[test]
    fn a_host_is_an_exact_name_and_never_an_address() {
        for ok in ["api.stripe.com", "a.b", "xn--bcher-kva.example", "0.a1"] {
            assert!(ok.parse::<Host>().is_ok(), "{ok}");
        }
        for bad in [
            "",
            "localhost",
            "Api.stripe.com",
            "api.stripe.com.",
            ".stripe.com",
            "*.stripe.com",
            "api.stripe.com:443",
            "api.stripe.com/x",
            "u@stripe.com",
            "127.0.0.1",
            "127.1",
            "0x7f.0x1",
            "1.2.3.0x4",
            "[::1]",
            "a..b",
            "-a.com",
            "a-.com",
            "bücher.example",
            "api.stripe.com\r\n",
        ] {
            assert!(bad.parse::<Host>().is_err(), "{bad}");
        }
    }

    #[test]
    fn a_place_keeps_one_spelling() {
        for text in [
            "bearer",
            "basic_user",
            "basic_password:me@x",
            "header:x-api-key",
            "header:authorization",
        ] {
            assert_eq!(text.parse::<Place>().unwrap().to_string(), text);
        }
        assert_eq!(
            "header:X-Api-Key".parse::<Place>().unwrap().to_string(),
            "header:x-api-key"
        );
        for bad in [
            "",
            "Bearer",
            "basic_password",
            "basic_password:",
            "basic_password:a:b",
            "header:",
            "header:a b",
            "header:Host",
            "header:Connection",
            "header:Proxy-Authorization",
            "header:X-Forwarded-For",
            "query:key",
        ] {
            assert!(bad.parse::<Place>().is_err(), "{bad}");
        }
    }

    #[test]
    fn a_value_that_would_break_out_of_its_header_is_refused() {
        for place in ["bearer", "basic_user", "basic_password:u", "header:x-key"] {
            let using = using(place);
            assert!(using.accepts("sk_live_12345678"), "{place}");
            for bad in ["short", "sk_live_123\r\nHost: evil", "sk_live_123\n", ""] {
                assert!(!using.accepts(bad), "{place} {bad:?}");
            }
        }
        assert!(!using("basic_user").accepts("name:password"));
        assert!(using("header:x-key").accepts("Token abcdefgh"));
        assert!(!using("bearer").accepts("abc defghi"));
    }

    #[test]
    fn headers_follow_the_rfc() {
        let value = "Aladdin-open?>~";
        let sent = |place: &str| using(place).header(value).1.to_string();
        assert_eq!(sent("bearer"), "Bearer Aladdin-open?>~");
        // Checked with `printf 'Aladdin-open?>~:' | base64` and with `me:` in front.
        assert_eq!(sent("basic_user"), "Basic QWxhZGRpbi1vcGVuPz5+Og==");
        assert_eq!(sent("basic_password:me"), "Basic bWU6QWxhZGRpbi1vcGVuPz5+");
        assert_eq!(using("header:X-Key").header(value).0, "x-key");
    }

    #[test]
    fn the_caller_sets_no_header_that_decides_who_where_or_how_much() {
        for ok in ["content-type", "Idempotency-Key", "Stripe-Version"] {
            assert!(caller_may_set(ok), "{ok}");
        }
        for bad in [
            "Host",
            "Authorization",
            "Cookie",
            "Connection",
            "Transfer-Encoding",
            "Content-Length",
            "Upgrade",
            "Range",
            "Accept-Encoding",
            "Proxy-Authorization",
            "X-Forwarded-Host",
            "a b",
            "a\r\nb",
            "",
        ] {
            assert!(!caller_may_set(bad), "{bad}");
        }
    }

    #[test]
    fn the_card_says_who_sees_the_key() {
        let key = |name: &str, host: Option<&str>| {
            (
                format!("pay/{name}").parse().unwrap(),
                host.map(|h| h.parse().unwrap()),
            )
        };
        let stripe = key("STRIPE", Some("api.stripe.com"));
        let half = Minutes::Thirty;
        let says = |keys: &[(KeyName, Option<Host>)], show| release_says(keys, half, show);
        assert_eq!(
            says(std::slice::from_ref(&stripe), false),
            ["The agent may call api.stripe.com for 30 minutes. It never sees the key."]
        );
        assert_eq!(
            says(std::slice::from_ref(&stripe), true),
            ["The agent will see this key."]
        );
        assert_eq!(
            says(&[key("DB", None)], false),
            ["The agent will see this key."]
        );
        assert_eq!(
            release_says(
                &[
                    stripe,
                    key("GH", Some("api.github.com")),
                    key("DB", None),
                    key("SSH", None)
                ],
                Minutes::EightHours,
                false
            ),
            [
                "The agent may call api.github.com and api.stripe.com for 8 hours. It never sees these keys.",
                "The agent will see DB and SSH."
            ]
        );
    }

    #[test]
    fn the_schema_of_a_call_fits_into_one_message() {
        let page = serde_json::json!({ "items": [key_call_spec()] }).to_string();
        // The limits that every operation keeps, plain and as escaped text.
        assert!(page.len() < 7_500, "{}", page.len());
        let escaped = serde_json::Value::from(page).to_string().len();
        assert!(escaped < 7_700, "{escaped}");
    }
}

//! Web Push as the standards describe it: RFC 8030 to send, RFC 8291 to encrypt and RFC 8292
//! to say who sends. The push service carries the message and cannot read it.
use crate::keys::{b64, random, sha256};
use ring::{
    aead, agreement, hmac,
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use serde_json::json;
use std::time::Duration;

/// Where one browser takes messages, and the keys only that browser can read them with.
#[derive(Clone)]
pub(crate) struct Address {
    pub endpoint: String,
    pub key: Vec<u8>,
    pub secret: Vec<u8>,
}
impl Address {
    /// Zack only ever calls the push services of the browsers. Anything else a form names
    /// could be an address inside our own network.
    pub fn usable(&self) -> bool {
        let known = reqwest::Url::parse(&self.endpoint).is_ok_and(|url| {
            let host = url.host_str().unwrap_or_default();
            url.scheme() == "https"
                && url.port().is_none()
                && url.username().is_empty()
                && url.password().is_none()
                && !host.split('.').any(str::is_empty)
                && (matches!(
                    host,
                    "fcm.googleapis.com" | "updates.push.services.mozilla.com"
                ) || host.ends_with(".push.apple.com")
                    || host.ends_with(".notify.windows.com"))
        });
        known && self.endpoint.len() <= 1000 && self.secret.len() == 16 && self.seal(b"").is_some()
    }
    fn seal(&self, text: &[u8]) -> Option<Vec<u8>> {
        let own =
            agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &SystemRandom::new())
                .ok()?;
        let from = own.compute_public_key().ok()?;
        let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, &self.key);
        agreement::agree_ephemeral(own, &peer, |shared| {
            self.sealed(shared, from.as_ref(), &random(), text)
        })
        .ok()
    }
    fn sealed(&self, shared: &[u8], from: &[u8], salt: &[u8; 16], text: &[u8]) -> Vec<u8> {
        let first = mac(&self.secret, &[shared]);
        let input = mac(&first, &[b"WebPush: info\0", &self.key, from, &[1]]);
        let root = mac(salt, &[&input]);
        let key = mac(&root, &[b"Content-Encoding: aes128gcm\0", &[1]]);
        let nonce = mac(&root, &[b"Content-Encoding: nonce\0", &[1]]);
        // One record only, and the 2 marks the last one.
        let mut body = [text, &[2_u8]].concat();
        aead::LessSafeKey::new(
            aead::UnboundKey::new(&aead::AES_128_GCM, &key[..16]).expect("key length"),
        )
        .seal_in_place_append_tag(
            aead::Nonce::try_assume_unique_for_key(&nonce[..12]).expect("nonce length"),
            aead::Aad::empty(),
            &mut body,
        )
        .expect("bounded AEAD input");
        let length = [u8::try_from(from.len()).expect("a P-256 point")];
        [
            salt.as_slice(),
            &4096_u32.to_be_bytes(),
            &length,
            from,
            &body,
        ]
        .concat()
    }
}
fn mac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let key = hmac::Key::new(hmac::HMAC_SHA256, key);
    hmac::sign(&key, &parts.concat())
        .as_ref()
        .try_into()
        .expect("HMAC length")
}

/// Who sends. A browser takes messages only from the key it subscribed to.
pub(crate) struct Identity(EcdsaKeyPair);
impl Identity {
    /// A new key pair in the form it is stored in.
    pub fn fresh() -> Vec<u8> {
        EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
            .expect("operating system randomness")
            .as_ref()
            .to_vec()
    }
    pub fn open(stored: &[u8]) -> Option<Self> {
        let rng = SystemRandom::new();
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, stored, &rng)
            .ok()
            .map(Self)
    }
    pub fn public(&self) -> String {
        b64(self.0.public_key().as_ref())
    }
    /// Good for this push service and half a day. `contact` is our own public address.
    fn pass(&self, endpoint: &reqwest::Url, contact: &str, now: i64) -> Option<String> {
        let claims = json!({
            "aud": endpoint.origin().ascii_serialization(), "exp": now + 43_200, "sub": contact,
        });
        let text = format!(
            "{}.{}",
            b64(br#"{"typ":"JWT","alg":"ES256"}"#),
            b64(claims.to_string().as_bytes())
        );
        let sign = self.0.sign(&SystemRandom::new(), text.as_bytes()).ok()?;
        let key = self.public();
        Some(format!("vapid t={text}.{}, k={key}", b64(sign.as_ref())))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The browser gave the subscription up.
    Gone,
    /// The service will not take this however often it is sent.
    Refused,
    /// Not now. Seconds to wait at least.
    Later(i64),
}

pub(crate) struct Post {
    http: reqwest::Client,
    /// Stands in for every push service.
    #[cfg(test)]
    pub to: Option<String>,
    /// Every message as it was before it was sealed.
    #[cfg(test)]
    pub said: std::sync::Mutex<Vec<serde_json::Value>>,
}
impl Post {
    pub fn new() -> Self {
        Self {
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(10))
                .build()
                .expect("HTTP client"),
            #[cfg(test)]
            to: None,
            #[cfg(test)]
            said: Default::default(),
        }
    }
    /// A newer message with the same `topic` replaces one that is still on its way.
    pub async fn send(
        &self,
        identity: &Identity,
        contact: &str,
        address: &Address,
        topic: &str,
        urgent: bool,
        text: &str,
    ) -> Result<(), Failure> {
        if !address.usable() {
            return Err(Failure::Refused);
        }
        let url = reqwest::Url::parse(&address.endpoint).map_err(|_| Failure::Refused)?;
        let pass = identity.pass(&url, contact, chrono::Utc::now().timestamp());
        let (Some(pass), Some(body)) = (pass, address.seal(text.as_bytes())) else {
            return Err(Failure::Refused);
        };
        #[cfg(test)]
        self.said
            .lock()
            .unwrap()
            .push(serde_json::from_str(text).unwrap());
        #[cfg(test)]
        let url = match &self.to {
            Some(to) => reqwest::Url::parse(&format!("{to}{}", url.path())).expect("test address"),
            None => url,
        };
        let reply = self
            .http
            .post(url)
            .header("authorization", pass)
            .header("content-encoding", "aes128gcm")
            .header("content-type", "application/octet-stream")
            .header("ttl", "86400")
            .header("urgency", if urgent { "high" } else { "normal" })
            .header("topic", &b64(&sha256(topic.as_bytes()))[..32])
            .body(body)
            .send()
            .await
            .map_err(|_| Failure::Later(0))?;
        let wait = reply
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok()?.parse().ok())
            .unwrap_or(0_i64);
        match reply.status().as_u16() {
            200..=299 => Ok(()),
            404 | 410 => Err(Failure::Gone),
            408 | 429 | 500..=599 => Err(Failure::Later(wait.clamp(0, 3600))),
            _ => Err(Failure::Refused),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::keys::unb64;

    fn bytes(text: &str) -> Vec<u8> {
        unb64(text).unwrap()
    }
    /// The browser's side, by the same standard.
    pub(crate) struct Browser {
        own: agreement::EphemeralPrivateKey,
        pub address: Address,
    }
    impl Browser {
        pub fn new(endpoint: &str) -> Self {
            let rng = SystemRandom::new();
            let own =
                agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).unwrap();
            let address = Address {
                endpoint: endpoint.into(),
                key: own.compute_public_key().unwrap().as_ref().to_vec(),
                secret: random::<16>().to_vec(),
            };
            Self { own, address }
        }
        /// Reads one message. A key pair of `ring` works once.
        pub fn read(self, body: &[u8]) -> String {
            let (salt, rest) = body.split_at(16);
            assert_eq!(rest[..5], [0, 0, 16, 0, 65]);
            let (from, sealed) = rest[5..].split_at(65);
            let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, from);
            let to = &self.address;
            let plain = agreement::agree_ephemeral(self.own, &peer, |shared| {
                let first = mac(&to.secret, &[shared]);
                let input = mac(&first, &[b"WebPush: info\0", &to.key, from, &[1]]);
                let root = mac(salt, &[&input]);
                let key = mac(&root, &[b"Content-Encoding: aes128gcm\0", &[1]]);
                let nonce = mac(&root, &[b"Content-Encoding: nonce\0", &[1]]);
                let mut data = sealed.to_vec();
                aead::LessSafeKey::new(
                    aead::UnboundKey::new(&aead::AES_128_GCM, &key[..16]).unwrap(),
                )
                .open_in_place(
                    aead::Nonce::try_assume_unique_for_key(&nonce[..12]).unwrap(),
                    aead::Aad::empty(),
                    &mut data,
                )
                .unwrap()
                .to_vec()
            })
            .unwrap();
            let (end, text) = plain.split_last().unwrap();
            assert_eq!(*end, 2);
            String::from_utf8(text.to_vec()).unwrap()
        }
    }

    #[test]
    fn a_message_is_sealed_like_the_example_of_the_standard() {
        // RFC 8291, section 5 and appendix A.
        let to = Address {
            endpoint: String::new(),
            key: bytes(
                "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
            ),
            secret: bytes("BTBZMqHH6r4Tts7J_aSIgg"),
        };
        let body = to.sealed(
            &bytes("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs"),
            &bytes(
                "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8",
            ),
            &bytes("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap(),
            b"When I grow up, I want to be a watermelon",
        );
        assert_eq!(
            b64(&body),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
        let browser = Browser::new("https://web.push.apple.com/x");
        let body = browser.address.seal("Grüße".as_bytes()).unwrap();
        assert_eq!(browser.read(&body), "Grüße");
    }
    #[test]
    fn only_push_services_are_ever_called() {
        let mut to = Browser::new("").address;
        for (endpoint, good) in [
            ("https://web.push.apple.com/QGuQ", true),
            ("https://fcm.googleapis.com/fcm/send/a:b", true),
            ("https://updates.push.services.mozilla.com/wpush/v2/g", true),
            ("https://wns2-db5p.notify.windows.com/w/?token=a", true),
            ("http://web.push.apple.com/a", false),
            ("https://web.push.apple.com:8443/a", false),
            ("https://web.push.apple.com.example.test/a", false),
            ("https://fcm.googleapis.com@127.0.0.1/a", false),
            ("https://a:b@fcm.googleapis.com/a", false),
            ("https://evilpush.apple.com/a", false),
            ("https://.push.apple.com/a", false),
            ("https://a..notify.windows.com/a", false),
            ("https://127.0.0.1/a", false),
            ("https://postgres.internal/a", false),
            ("", false),
        ] {
            to.endpoint = endpoint.into();
            assert_eq!(to.usable(), good, "{endpoint}");
        }
        to.endpoint = "https://web.push.apple.com/a".into();
        to.key[40] ^= 1;
        assert!(!to.usable(), "a key that is no point on the curve");
    }
    #[test]
    fn the_sender_proves_who_it_is() {
        let stored = Identity::fresh();
        let me = Identity::open(&stored).unwrap();
        assert!(Identity::open(b"junk").is_none());
        let url = reqwest::Url::parse("https://web.push.apple.com/secret/path").unwrap();
        let pass = me.pass(&url, "https://zack.example.test", 1000).unwrap();
        let (token, key) = pass
            .strip_prefix("vapid t=")
            .unwrap()
            .split_once(", k=")
            .unwrap();
        assert_eq!(key, me.public());
        let (text, sign) = token.rsplit_once('.').unwrap();
        ring::signature::UnparsedPublicKey::new(
            &ring::signature::ECDSA_P256_SHA256_FIXED,
            bytes(key),
        )
        .verify(text.as_bytes(), &bytes(sign))
        .unwrap();
        let claims: serde_json::Value =
            serde_json::from_slice(&bytes(text.split_once('.').unwrap().1)).unwrap();
        assert_eq!(
            claims,
            json!({"aud":"https://web.push.apple.com","exp":44_200,"sub":"https://zack.example.test"})
        );
    }
}

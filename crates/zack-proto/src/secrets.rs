//! What looks like a secret by its form or, for a file, by its name. The import of old records and the
//! handover of files ask the same questions.

/// Nobody writes these by accident.
const PREFIXES: &[&str] = &[
    "zk_",
    "xoxa-",
    "xoxb-",
    "xoxo-",
    "xoxp-",
    "xoxr-",
    "xoxs-",
    "xoxe",
    "xapp-",
    "ghp_",
    "gho_",
    "ghr_",
    "ghs_",
    "ghu_",
    "github_pat_",
    "glpat-",
    "AKIA",
    "ASIA",
    "AIza",
    "eyJ",
    "whsec_",
];
/// Names in programs begin like this too. A key has numbers and letters of both sizes.
const COMMON: &[&str] = &["sk-", "sk_", "rk_", "npm_", "re_"];

/// The text with `mark` for each secret, and how many there were.
pub fn censor(text: &str, mark: &str) -> (String, u64) {
    let part =
        |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+' | '/' | '=');
    let (mut out, mut found) = (String::with_capacity(text.len()), 0);
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(tail) = rest.strip_prefix("-----BEGIN ")
            && tail
                .lines()
                .next()
                .is_some_and(|l| l.contains("PRIVATE KEY"))
        {
            let end = tail.find("-----END ").map_or(tail.len(), |n| {
                n + tail[n..].find('\n').unwrap_or(tail.len() - n)
            });
            out.push_str(mark);
            found += 1;
            rest = &tail[end..];
            continue;
        }
        // The password in an address: scheme://name:password@host.
        if let Some(tail) = rest.strip_prefix("://") {
            let end = tail
                .find(|c: char| c.is_whitespace() || matches!(c, '/' | '"' | '\'' | '`'))
                .unwrap_or(tail.len());
            if let Some((login, host)) = tail[..end].rsplit_once('@')
                && let Some((name, password)) = login.split_once(':')
                && secret(password, host)
            {
                out.push_str(&format!("://{name}:{mark}"));
                found += 1;
                rest = &tail[login.len()..];
                continue;
            }
        }
        let word = out.chars().next_back().is_some_and(char::is_alphanumeric);
        let begins = |all: &[&str]| all.iter().find(|p| rest.starts_with(**p)).map(|p| p.len());
        if !word && let Some(prefix) = begins(PREFIXES).or_else(|| begins(COMMON)) {
            let end = rest.find(|c| !part(c)).unwrap_or(rest.len());
            let has = |kind: fn(&char) -> bool| rest[prefix..end].chars().any(|c| kind(&c));
            let mixed = has(char::is_ascii_digit)
                && has(char::is_ascii_lowercase)
                && has(char::is_ascii_uppercase);
            if end >= prefix + 16 && (begins(PREFIXES).is_some() || mixed) {
                out.push_str(mark);
                found += 1;
                rest = &rest[end..];
                continue;
            }
        }
        let next = rest.chars().next().map_or(0, char::len_utf8);
        out.push_str(&rest[..next]);
        rest = &rest[next..];
    }
    (out, found)
}
/// Not a place where a password goes, and not that of a server that only this computer reaches.
fn secret(password: &str, host: &str) -> bool {
    let host = host.rsplit_once(':').map_or(host, |(host, _)| host);
    let here = ["localhost", "127.0.0.1", "[::1]"].contains(&host);
    !here && !password.is_empty() && !password.starts_with(['$', '{', '<', '*'])
}

/// Whether a file with this path is one that holds secrets.
pub fn is_key_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    // Spaces and quotes around it do not make it another file.
    let name = name.trim_matches(|c: char| c.is_whitespace() || c.is_control() || c == '"');
    let begins = [
        ".env",
        "id_rsa",
        "id_dsa",
        "id_ecdsa",
        "id_ed25519",
        ".npmrc",
        ".netrc",
        "_netrc",
        ".pypirc",
        ".pgpass",
        ".git-credentials",
    ];
    let ends = [
        ".env",
        ".pem",
        ".key",
        ".p12",
        ".pfx",
        ".jks",
        ".keystore",
        ".kdbx",
    ];
    begins.iter().any(|b| name.starts_with(b)) || ends.iter().any(|e| name.ends_with(e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_one_and_a_name_is_none() {
        // Put together here, so that nobody takes this file for one that has a key.
        let body = "A1b2C3d4E5f6G7h8I9j0";
        for prefix in PREFIXES.iter().chain(COMMON) {
            let (text, found) = censor(&format!("x={prefix}{body};"), "#");
            assert_eq!((&*text, found), ("x=#;", 1), "{prefix}");
        }
        for text in [
            "npm_config_user_agent_string",
            "re_export_everything_from_here",
            "sk_buff_head_init_class",
            "class=\"sk-container-fluid-wide\"",
            "postgres://zack:zack@127.0.0.1:5432/x",
            "postgres://${USER}:${PASSWORD}@db/x",
            "a task-force-of-many-people-is-here",
        ] {
            assert_eq!(censor(text, "#"), (text.to_owned(), 0));
        }
        assert_eq!(
            censor("postgres://u:secret@h/d", "#").0,
            "postgres://u:#@h/d"
        );
    }

    #[test]
    fn a_file_of_keys_is_known_by_its_name() {
        for name in [
            ".env",
            ".ENV",
            ".env\t",
            "a/.env.local",
            "prod.env",
            "a\"b/server.PEM",
            "secret\t.pem",
            "server.key",
            "id_rsa\"",
            "x.p12",
            ".npmrc",
        ] {
            assert!(is_key_file(name), "{name:?}");
        }
        for name in ["id_map.rs", "keyboard.rs", "environment.md", "env.rs"] {
            assert!(!is_key_file(name), "{name}");
        }
    }
}

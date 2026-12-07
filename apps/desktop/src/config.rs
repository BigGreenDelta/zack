use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    pub url: String,
    pub token: String,
}

impl Config {
    pub fn path() -> Result<PathBuf, String> {
        let config = env::var_os("XDG_CONFIG_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                env::var_os("HOME")
                    .or_else(|| env::var_os("USERPROFILE"))
                    .map(|p| PathBuf::from(p).join(".config"))
            });
        config
            .map(|p| p.join("zack/config.json"))
            .ok_or_else(|| "Konfigurationsordner nicht gefunden.".into())
    }

    pub fn new(url: &str, token: &str) -> Result<Self, String> {
        let url = Url::parse(url.trim()).map_err(|_| "Ungültige Server-URL.")?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("Gib eine HTTP- oder HTTPS-Serveradresse ein.".into());
        }
        let token = token.trim();
        if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err("Gib einen gültigen API-Token ein.".into());
        }
        Ok(Self {
            url: url.as_str().trim_end_matches('/').into(),
            token: token.into(),
        })
    }

    pub fn load() -> Result<Option<Self>, String> {
        let url = env::var("ZACK_URL").ok().filter(|s| !s.trim().is_empty());
        let token = env::var("ZACK_TOKEN").ok().filter(|s| !s.trim().is_empty());
        if let (Some(url), Some(token)) = (&url, &token) {
            return Self::new(url, token).map(Some);
        }
        let file = match fs::read(Self::path()?) {
            Ok(bytes) => Some(
                serde_json::from_slice::<Self>(&bytes)
                    .map_err(|_| "Die Zack-Konfiguration ist ungültig.")?,
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err("Die Zack-Konfiguration konnte nicht gelesen werden.".into()),
        };
        let url = url.or_else(|| file.as_ref().map(|config| config.url.clone()));
        let token = token.or_else(|| file.map(|config| config.token));
        match (url, token) {
            (Some(url), Some(token)) => Self::new(&url, &token).map(Some),
            _ => Ok(None),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let write = || -> std::io::Result<()> {
            let directory = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
            fs::create_dir_all(directory)?;
            let mut file = tempfile::NamedTempFile::new_in(directory)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.as_file()
                    .set_permissions(fs::Permissions::from_mode(0o600))?;
            }
            serde_json::to_writer_pretty(&mut file, self)?;
            file.write_all(b"\n")?;
            file.as_file().sync_all()?;
            file.persist(path)?;
            Ok(())
        };
        write().map_err(|error| format!("Konfiguration konnte nicht gespeichert werden. {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_format_and_private_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("zack/config.json");
        let config = Config::new(" https://zack.example/ ", " zk_test ").unwrap();
        config.save(&path).unwrap();
        let saved: Config = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved.url, "https://zack.example");
        assert_eq!(saved.token, "zk_test");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn validates_credentials_without_echoing_them() {
        assert!(Config::new("file:///tmp/zack", "zk_test").is_err());
        assert!(Config::new("https://zack.example/?token=secret", "zk_test").is_err());
        assert!(Config::new("http://localhost:4310/", "a b").is_err());
    }
}

//! The models: what they are, and how they come to this computer and leave it again.
use crate::{Fail, Stop};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A model at one fixed state. Another file under the same address is refused.
#[derive(Debug, PartialEq, Eq)]
pub struct Model {
    pub file: &'static str,
    at: &'static str,
    pub size: u64,
    hash: &'static str,
}
/// Cohere Transcribe 2 Nano, Apache-2.0: 14 languages, also mixed, with the time of every word.
pub const WORDS: Model = Model {
    file: "cohere-transcribe-2.0-nano-Q8_0.gguf",
    at: "cohere-transcribe-2.0-nano-gguf/resolve/e964315c3683c5c767418452ccce0819f455ac11",
    size: 527_797_280,
    hash: "2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89",
};
/// Nemotron 3 Diarization, OpenMDW-1.1: tells up to eight people apart.
pub const PEOPLE: Model = Model {
    file: "Nemotron-3-Diarization-Q8_0.gguf",
    at: "Nemotron-3-Diarization-gguf/resolve/dfb4385f5adcd8a108821404b787dbf3835b4590",
    size: 108_664_384,
    hash: "8bb6dbb3de10c94f2b413e83e0219f6a7c4a86e3a9be3074e2b46e17b9770028",
};
const HOST: &str = "https://huggingface.co/handy-computer";

impl Model {
    /// Its file. It only has this name once every byte of it was checked.
    pub fn path(&self, dir: &Path) -> PathBuf {
        dir.join(self.file)
    }
    pub fn is_here(&self, dir: &Path) -> bool {
        fs::metadata(self.path(dir)).is_ok_and(|m| m.is_file() && m.len() == self.size)
    }
    fn part(&self, dir: &Path) -> PathBuf {
        dir.join(format!("{}.part", self.file))
    }
    /// Fetches it and goes on where an earlier try ended. `tell` hears the bytes that are here.
    pub fn fetch(&self, dir: &Path, stop: &Stop, tell: &dyn Fn(u64)) -> Result<(), Fail> {
        self.fetch_from(
            &format!("{HOST}/{}/{}", self.at, self.file),
            dir,
            stop,
            tell,
        )
    }
    fn fetch_from(
        &self,
        url: &str,
        dir: &Path,
        stop: &Stop,
        tell: &dyn Fn(u64),
    ) -> Result<(), Fail> {
        if self.is_here(dir) {
            return Ok(());
        }
        fs::create_dir_all(dir).map_err(disk)?;
        let part = self.part(dir);
        let mut hash = Sha256::new();
        let mut have = already(&part, &mut hash, self.size)?;
        let open = OpenOptions::new().create(true).append(true).open(&part);
        let mut file = open.map_err(disk)?;
        let run = tokio::runtime::Builder::new_current_thread();
        let run = { run }.enable_all().build().map_err(other)?;
        run.block_on(async {
            let http = zack_proto::http::builder()
                .connect_timeout(Duration::from_secs(20))
                .read_timeout(Duration::from_secs(60))
                .build()
                .map_err(other)?;
            tell(have);
            if have < self.size {
                let ask = http.get(url).header("range", format!("bytes={have}-"));
                let mut got = unless(stop, ask.send()).await?;
                let status = got.status().as_u16();
                // A server that does not know ranges sends everything again.
                if status == 200 && have > 0 {
                    file.set_len(0).map_err(disk)?;
                    (have, hash) = (0, Sha256::new());
                } else if !matches!(status, 200 | 206) {
                    let why = format!("The model did not come. The server says {status}.");
                    return Err(Fail::Other(why));
                }
                while let Some(bytes) = unless(stop, got.chunk()).await? {
                    have += bytes.len() as u64;
                    if have > self.size {
                        break;
                    }
                    hash.update(&bytes);
                    file.write_all(&bytes).map_err(disk)?;
                    tell(have);
                }
            }
            Ok(())
        })?;
        if have < self.size {
            let why = "The connection ended. Try again, it goes on from here.";
            return Err(Fail::Other(why.into()));
        }
        file.sync_all().map_err(disk)?;
        drop(file);
        if have != self.size || hex::encode(hash.finalize()) != self.hash {
            let _ = fs::remove_file(&part);
            let why = "The download was not the right file, so it is gone again.";
            return Err(Fail::Other(why.into()));
        }
        fs::rename(&part, self.path(dir)).map_err(disk)
    }
}
/// Waits for the network, but no longer than until somebody stops it.
async fn unless<T>(stop: &Stop, work: impl Future<Output = reqwest::Result<T>>) -> Result<T, Fail> {
    let mut work = std::pin::pin!(work);
    loop {
        if stop.is_cancelled() {
            return Err(Fail::Stopped);
        }
        let look = tokio::time::timeout(Duration::from_millis(100), &mut work);
        if let Ok(done) = look.await {
            return done.map_err(net);
        }
    }
}
/// Reads what an earlier try left, so that the end is checked with it.
fn already(part: &Path, hash: &mut Sha256, most: u64) -> Result<u64, Fail> {
    let Ok(mut file) = File::open(part) else {
        return Ok(0);
    };
    if file.metadata().map_err(disk)?.len() > most {
        drop(file);
        fs::remove_file(part).map_err(disk)?;
        return Ok(0);
    }
    let (mut buf, mut have) = (vec![0; 1 << 20], 0);
    loop {
        match file.read(&mut buf).map_err(disk)? {
            0 => return Ok(have),
            n => {
                hash.update(&buf[..n]);
                have += n as u64;
            }
        }
    }
}
/// Takes the models off this computer again, also a half one.
pub fn remove(dir: &Path) -> Result<(), Fail> {
    for m in [&WORDS, &PEOPLE] {
        for path in [m.path(dir), m.part(dir)] {
            match fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(disk(e)),
                _ => {}
            }
        }
    }
    let _ = fs::remove_dir(dir);
    Ok(())
}
/// Bytes on this disk.
pub fn space(dir: &Path) -> u64 {
    let of = |p: PathBuf| fs::metadata(p).map_or(0, |m| m.len());
    let both = [&WORDS, &PEOPLE].into_iter();
    both.map(|m| of(m.path(dir)) + of(m.part(dir))).sum()
}

fn disk(e: std::io::Error) -> Fail {
    Fail::Other(match e.kind() {
        std::io::ErrorKind::StorageFull => "There is not enough room on this disk.".into(),
        _ => format!("The model cannot be written. {e}"),
    })
}
fn net(e: reqwest::Error) -> Fail {
    tracing::info!("speech model: {e:?}");
    Fail::Other("The model did not come. Check the connection and try again.".into())
}
fn other(e: impl std::fmt::Display) -> Fail {
    Fail::Other(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::Mutex;

    const BODY: &[u8] = b"a small model";
    fn small(hash: &'static str) -> Model {
        Model {
            file: "small.gguf",
            at: "",
            size: BODY.len() as u64,
            hash,
        }
    }
    const RIGHT: &str = "a50fd29b7e23f0572fc34e254545cdc67c13a8bc3265cd133cb69a4a2bb629e6";
    /// Answers once per entry: from the asked byte on, at most this many bytes.
    fn server(answers: Vec<(bool, usize)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/m", l.local_addr().unwrap());
        let t = std::thread::spawn(move || {
            let mut asked = vec![];
            for (ranges, most) in answers {
                let (mut s, _) = l.accept().unwrap();
                let mut from = 0;
                for line in BufReader::new(s.try_clone().unwrap()).lines() {
                    let line = line.unwrap().to_ascii_lowercase();
                    if let Some(r) = line.strip_prefix("range: bytes=") {
                        from = r.trim_end_matches('-').parse().unwrap();
                        asked.push(r.to_owned());
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                let from = if ranges { from } else { 0 };
                let body = &BODY[from..];
                let status = if ranges { "206 Partial" } else { "200 OK" };
                write!(
                    s,
                    "HTTP/1.1 {status}\r\ncontent-length: {}\r\n\r\n",
                    body.len()
                )
                .unwrap();
                s.write_all(&body[..most.min(body.len())]).unwrap();
            }
            asked
        });
        (url, t)
    }
    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("zack-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Self(dir)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_broken_download_goes_on_where_it_ended() {
        let d = Dir::new("model-on");
        let m = small(RIGHT);
        let (url, server) = server(vec![(true, 5), (true, 99)]);
        let seen = Mutex::new(vec![]);
        let tell = |n| seen.lock().unwrap().push(n);
        assert!(m.fetch_from(&url, &d.0, &Stop::new(), &tell).is_err());
        assert!(!m.is_here(&d.0));
        assert_eq!(m.fetch_from(&url, &d.0, &Stop::new(), &tell), Ok(()));
        assert!(m.is_here(&d.0));
        assert_eq!(server.join().unwrap(), ["0-", "5-"]);
        assert_eq!(seen.lock().unwrap().last(), Some(&m.size));
        assert_eq!(fs::read(m.path(&d.0)).unwrap(), BODY);
    }
    #[test]
    fn a_server_without_ranges_starts_again() {
        let d = Dir::new("model-again");
        let m = small(RIGHT);
        let (url, server) = server(vec![(true, 5), (false, 99)]);
        assert!(m.fetch_from(&url, &d.0, &Stop::new(), &|_| {}).is_err());
        assert_eq!(m.fetch_from(&url, &d.0, &Stop::new(), &|_| {}), Ok(()));
        server.join().unwrap();
        assert_eq!(fs::read(m.path(&d.0)).unwrap(), BODY);
    }
    #[test]
    fn another_file_is_not_kept() {
        let d = Dir::new("model-other");
        let m = small("00");
        let (url, server) = server(vec![(true, 99)]);
        let got = m.fetch_from(&url, &d.0, &Stop::new(), &|_| {});
        server.join().unwrap();
        assert!(matches!(got, Err(Fail::Other(_))), "{got:?}");
        assert!(!m.is_here(&d.0) && !m.part(&d.0).exists());
    }
    #[test]
    fn a_stop_ends_a_download_that_hangs_and_remove_takes_all() {
        let d = Dir::new("model-stop");
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/m", l.local_addr().unwrap());
        let (go, wait) = std::sync::mpsc::channel::<()>();
        // Five bytes, and then nothing for as long as anybody waits.
        let server = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            // An answer that comes before the question is refused, so the question is read first.
            let asked = BufReader::new(s.try_clone().unwrap()).lines();
            asked
                .take_while(|line| !line.as_ref().unwrap().is_empty())
                .count();
            let all = BODY.len();
            write!(s, "HTTP/1.1 206 Partial\r\ncontent-length: {all}\r\n\r\n").unwrap();
            s.write_all(&BODY[..5]).unwrap();
            let _ = wait.recv();
        });
        let (stop, m) = (Stop::new(), small(RIGHT));
        let start = std::time::Instant::now();
        let tell = |have| {
            if have == 5 {
                let stop = stop.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(300));
                    stop.cancel();
                });
            }
        };
        assert_eq!(m.fetch_from(&url, &d.0, &stop, &tell), Err(Fail::Stopped));
        assert!(start.elapsed() < Duration::from_secs(10));
        assert_eq!(fs::read(m.part(&d.0)).unwrap(), &BODY[..5]);
        drop(go);
        server.join().unwrap();
        fs::write(WORDS.part(&d.0), b"half").unwrap();
        assert_eq!(space(&d.0), 4);
        remove(&d.0).unwrap();
        assert_eq!(space(&d.0), 0);
    }
}

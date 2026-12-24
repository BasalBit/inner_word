//! Getting the feed: `curl` with fixed arguments, or a map for tests. Nothing else in
//! the crate reaches the network, and the tests never do (a server on 127.0.0.1 at
//! most).
//!
//! This is not `innerword-page`'s fetcher, which is made for the pieces of a page. Here
//! there is one address, the feed's, and one answer of at most [`MAX_FEED_BYTES`].

use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use crate::feed::MAX_FEED_BYTES;

/// How the feed is got.
pub trait Fetcher: Send + Sync {
    /// The bytes at `address`, or why there are none.
    fn fetch(&self, address: &str) -> Result<Vec<u8>, FetchError>;
}

/// Why nothing came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchError {
    pub address: String,
    /// What went wrong, as a clause ("no network: Could not resolve host").
    pub reason: String,
}

impl FetchError {
    pub fn new(address: &str, reason: impl Into<String>) -> FetchError {
        FetchError {
            address: address.to_string(),
            reason: reason.into(),
        }
    }
}

/// How long a look may take, from the first byte asked to the last received.
pub const LOOK_TIME_LIMIT: Duration = Duration::from_secs(30);

/// `curl`, run with fixed arguments: no configuration file of the user's, one address,
/// HTTPS only (redirects too), a time limit and a size limit, a User-Agent that names
/// the app and its version and nothing else, no cookies.
#[derive(Clone, Debug)]
pub struct Curl {
    program: PathBuf,
    user_agent: String,
    time_limit: Duration,
    local: bool,
}

impl Curl {
    /// The curl of macOS (`/usr/bin/curl`), for addresses that begin with `https://`.
    pub fn new(app_version: &str) -> Curl {
        Curl::with_program(PathBuf::from("/usr/bin/curl"), app_version)
    }

    /// Another curl (Linux and Windows decide theirs with their ports).
    pub fn with_program(program: PathBuf, app_version: &str) -> Curl {
        Curl {
            program,
            user_agent: format!("Inner Word/{app_version}"),
            time_limit: LOOK_TIME_LIMIT,
            local: false,
        }
    }

    /// For a debug build's `INNER_WORD_UPDATE_FEED` and for tests: `file:` addresses
    /// and `http://127.0.0.1` only, never an address on the network.
    pub fn local_only(mut self) -> Curl {
        self.local = true;
        self
    }

    pub fn with_time_limit(mut self, limit: Duration) -> Curl {
        self.time_limit = limit;
        self
    }

    fn allowed(&self, address: &str) -> Result<(), String> {
        let refused = || {
            if self.local {
                "only a file: address or http://127.0.0.1 is looked at in this run".to_string()
            } else {
                "only an https: address is looked at".to_string()
            }
        };
        if address.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(refused());
        }
        let ok = if self.local {
            address.starts_with("file:///") || address.starts_with("http://127.0.0.1:")
        } else {
            address.starts_with("https://")
        };
        if ok { Ok(()) } else { Err(refused()) }
    }
}

impl Fetcher for Curl {
    fn fetch(&self, address: &str) -> Result<Vec<u8>, FetchError> {
        self.allowed(address)
            .map_err(|why| FetchError::new(address, why))?;
        let protocols = if self.local { "=file,http" } else { "=https" };
        let mut command = Command::new(&self.program);
        // `-q` first: curl reads no ~/.curlrc.
        command
            .arg("-q")
            .args(["--silent", "--show-error", "--fail", "--globoff"])
            .args(["--proto", protocols, "--proto-redir", protocols])
            .args(["--location", "--max-redirs", "3"])
            .args([
                "--connect-timeout",
                &self.time_limit.as_secs().clamp(1, 10).to_string(),
            ])
            .args([
                "--max-time",
                &format!("{:.3}", self.time_limit.as_secs_f64()),
            ])
            .args(["--max-filesize", &MAX_FEED_BYTES.to_string()])
            .args(["--user-agent", &self.user_agent])
            .args(["--url", address])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|error| FetchError::new(address, format!("curl could not be run: {error}")))?;
        // Read one byte more than a feed may hold: a server that sends no length is
        // stopped here, whatever curl does.
        let mut body = Vec::new();
        let mut stdout = child.stdout.take().expect("piped");
        let read = (&mut stdout)
            .take(MAX_FEED_BYTES as u64 + 1)
            .read_to_end(&mut body);
        if read.is_err() || body.len() > MAX_FEED_BYTES {
            let _ = child.kill();
            let _ = child.wait();
            return Err(FetchError::new(
                address,
                format!("the answer is more than {} KB", MAX_FEED_BYTES / 1024),
            ));
        }
        drop(stdout);
        let output = child
            .wait_with_output()
            .map_err(|error| FetchError::new(address, format!("curl failed: {error}")))?;
        let code = output.status.code().unwrap_or(-1);
        if code != 0 {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(FetchError::new(
                address,
                curl_reason(code, &stderr, self.time_limit),
            ));
        }
        Ok(body)
    }
}

/// What went wrong, in words where it is known, else curl's own sentence without
/// "curl: (6) ".
fn curl_reason(code: i32, stderr: &str, limit: Duration) -> String {
    let last = stderr
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim();
    let sentence = match last.find(") ") {
        Some(at) if last.starts_with("curl: (") => last[at + 2..].to_string(),
        _ => last.to_string(),
    };
    match code {
        22 => match sentence.split("error: ").nth(1).map(str::trim) {
            Some(status) if status.starts_with("404") || status.starts_with("410") => {
                format!("the server has no list of versions ({status})")
            }
            Some(status) => format!("the server answered with an error ({status})"),
            None => "the server answered with an error".to_string(),
        },
        6 => "no network: the address could not be resolved".to_string(),
        7 => format!("no connection: {sentence}"),
        28 => format!("it took longer than {} s", limit.as_secs().max(1)),
        63 => format!("the answer is more than {} KB", MAX_FEED_BYTES / 1024),
        _ if sentence.is_empty() => format!("curl failed (exit code {code})"),
        _ => sentence,
    }
}

/// Answers from memory, and counts what it was asked: the fetcher of tests.
#[derive(Default)]
pub struct MapFetcher {
    answers: HashMap<String, Result<Vec<u8>, String>>,
    asked: Mutex<Vec<String>>,
}

impl MapFetcher {
    pub fn new() -> MapFetcher {
        MapFetcher::default()
    }

    /// `address` answers `bytes`.
    pub fn with(mut self, address: &str, bytes: impl Into<Vec<u8>>) -> MapFetcher {
        self.answers.insert(address.to_string(), Ok(bytes.into()));
        self
    }

    /// `address` fails with `reason`.
    pub fn failing(mut self, address: &str, reason: &str) -> MapFetcher {
        self.answers
            .insert(address.to_string(), Err(reason.to_string()));
        self
    }

    /// Every address asked, in order.
    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("not poisoned").clone()
    }
}

impl Fetcher for MapFetcher {
    fn fetch(&self, address: &str) -> Result<Vec<u8>, FetchError> {
        self.asked
            .lock()
            .expect("not poisoned")
            .push(address.to_string());
        match self.answers.get(address) {
            Some(Ok(bytes)) => Ok(bytes.clone()),
            Some(Err(reason)) => Err(FetchError::new(address, reason.clone())),
            None => Err(FetchError::new(address, "nothing is there")),
        }
    }
}

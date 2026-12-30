//! The reader of Inner Word's books: pdf.js and foliate-js built into one offline folder with
//! the page around them, and the Rust half of its contract (`docs/books-design.md`, section 5).
//!
//! The folder (`dist/`, committed) is built by `node build.mjs` in `web/`: `index.html` is the
//! page a book is read in, whatever its format; `pdfjs/` holds what pdf.js loads by itself
//! (its worker, cmaps, decoders, two symbol fonts); `MANIFEST.json` names every file with its
//! size, SHA-256 and media type, `BUILD-INFO.json` what it was built from, `NOTICES.txt` the
//! licences. No cargo build and no test needs node or the network.
//!
//! What is here:
//!
//! - [`Assets`]: where the folder is and its files ([`Assets::find`]: `Contents/Resources/Reader`
//!   in an app bundle, else this crate's `dist/`; never a folder a variable names).
//! - [`Opening`]: what the page is given when it loads ([`BOOK_JSON`]).
//! - [`bridge`]: the messages the page posts through the one script message handler of a
//!   book's view ([`BRIDGE_NAME`]), read by [`bridge::parse`].
//! - [`calls`]: what the app asks the page, and its answers.
//! - [`settings`]: how books are shown, kept for all of them.
//! - [`keys`]: the keys the page acts on.
//!
//! The view's source answers two paths besides the bundle's files: [`BOOK_JSON`] and
//! [`BOOK_PATH`], the book's own bytes, always asked for in ranges. The view needs
//! `innerword_web::BOOK_CONTENT_SECURITY_POLICY` and `ViewExtras::blob_frames`.

pub mod bridge;
pub mod calls;
pub mod keys;
mod opening;
pub mod settings;

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

pub use opening::{Opening, Theme};
pub use settings::Settings;

/// The version of pdf.js in the bundle (`web/package.json`; a test holds the two equal).
pub const PDFJS_VERSION: &str = "6.5.438";
/// The commit of foliate-js in `web/vendor/foliate-js`.
pub const FOLIATE_COMMIT: &str = "78914aef44";
/// The page a book is read in.
pub const ENTRY: &str = "index.html";
/// What the page reads first ([`Opening::to_json`]), as the library holds it at that moment:
/// a reload begins where the reader was, with every note.
pub const BOOK_JSON: &str = "book.json";
/// The bytes of the book. The page asks for ranges of it, never for the whole.
pub const BOOK_PATH: &str = "_book";
/// The name of the one script message handler of a book's view.
pub const BRIDGE_NAME: &str = "innerwordBook";
/// The bundle's list of its files.
pub const MANIFEST: &str = "MANIFEST.json";
/// The bundle's licences (shipped beside the app's own third-party licences).
pub const NOTICES: &str = "NOTICES.txt";

/// Where an app bundle keeps the folder: `Contents/Resources/Reader`.
pub const BUNDLE_FOLDER: &str = "Reader";

/// This crate's `dist/` by the path cargo gave at compile time, except in a build made with
/// `INNER_WORD_BUNDLED` set (`scripts/bundle.sh`), which compiles no path of the build
/// machine in (build.rs sets the `innerword_bundled` cfg).
#[cfg(not(innerword_bundled))]
const DEVELOPMENT_DIST: Option<&str> = Some(concat!(env!("CARGO_MANIFEST_DIR"), "/dist"));
#[cfg(innerword_bundled)]
const DEVELOPMENT_DIST: Option<&str> = None;

/// One file of the bundle as `MANIFEST.json` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetInfo {
    /// What it is served as: `text/javascript; charset=utf-8`, `application/wasm`, ...
    pub media_type: String,
    /// Its size.
    pub bytes: u64,
    /// The SHA-256 of its bytes, 64 lowercase hex digits.
    pub sha256: String,
}

/// The bundle: its folder and the files its manifest lists. Only those files are served,
/// with the media types the manifest gives.
#[derive(Clone, Debug)]
pub struct Assets {
    root: PathBuf,
    files: BTreeMap<String, AssetInfo>,
}

#[derive(Deserialize)]
struct ManifestFile {
    path: String,
    bytes: u64,
    sha256: String,
    #[serde(rename = "type")]
    media_type: String,
}

#[derive(Deserialize)]
struct Manifest {
    files: Vec<ManifestFile>,
}

impl Assets {
    /// The bundle of this executable: `Contents/Resources/Reader` when it runs from
    /// `<something>.app/Contents/MacOS/` (the bundled app and the bundled tool find the same
    /// folder, and look nowhere else), otherwise this crate's `dist/` (a `cargo build`, debug
    /// or release, and the tests). There is no variable that points it elsewhere: what runs
    /// in a book's view is what was signed into the app.
    pub fn find() -> Result<Assets, String> {
        let executable = std::env::current_exe()
            .map_err(|error| missing(&format!("where this program is: {error}")))?;
        Assets::find_for(&executable)
    }

    /// [`Assets::find`] for an executable at `executable` (what `find` asks of the running
    /// program; tests name a made-up one).
    pub fn find_for(executable: &Path) -> Result<Assets, String> {
        if let Some(contents) = app_bundle_contents(executable) {
            return Assets::at(&contents.join("Resources").join(BUNDLE_FOLDER));
        }
        match DEVELOPMENT_DIST {
            Some(dist) => Assets::at(Path::new(dist)),
            None => Err(missing(&format!(
                "{} is not inside an app bundle, and this build looks nowhere else",
                executable.display()
            ))),
        }
    }

    /// The bundle at `root`: its `MANIFEST.json` read once. Refuses a folder without one.
    pub fn at(root: &Path) -> Result<Assets, String> {
        let manifest_path = root.join(MANIFEST);
        let text = std::fs::read_to_string(&manifest_path)
            .map_err(|error| missing(&format!("{}: {error}", manifest_path.display())))?;
        let manifest: Manifest = serde_json::from_str(&text).map_err(|error| {
            missing(&format!(
                "{} cannot be read: {error}",
                manifest_path.display()
            ))
        })?;
        let mut files = BTreeMap::new();
        for file in manifest.files {
            if !is_plain_relative(&file.path) {
                return Err(missing(&format!(
                    "{} names a path outside its folder: {}",
                    manifest_path.display(),
                    file.path
                )));
            }
            files.insert(
                file.path,
                AssetInfo {
                    media_type: file.media_type,
                    bytes: file.bytes,
                    sha256: file.sha256,
                },
            );
        }
        Ok(Assets {
            root: root.to_path_buf(),
            files,
        })
    }

    /// The folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// A file of the bundle as the manifest lists it (`main.js`), or `None`.
    pub fn get(&self, path: &str) -> Option<&AssetInfo> {
        self.files.get(path)
    }

    /// The bytes of a file of the bundle, on whatever thread asks (the scheme handler asks on
    /// a background queue). `None`: not a file of the bundle (`book.json`, `_book` and anything
    /// else is the caller's to answer). A file whose size is not the manifest's is
    /// an error, never served.
    pub fn read(&self, path: &str) -> Option<io::Result<Vec<u8>>> {
        let info = self.files.get(path)?;
        Some(std::fs::read(self.root.join(path)).and_then(|bytes| {
            if bytes.len() as u64 == info.bytes {
                Ok(bytes)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "{path} is {} bytes, and the reader's manifest says {}",
                        bytes.len(),
                        info.bytes
                    ),
                ))
            }
        }))
    }

    /// Every file of the bundle, in the order of their paths.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }
}

/// The sentence of a bundle that cannot be found or read.
fn missing(detail: &str) -> String {
    format!("The reader's files are missing from Inner Word ({detail}).")
}

/// `X.app/Contents` when `executable` is `X.app/Contents/MacOS/<name>`.
fn app_bundle_contents(executable: &Path) -> Option<PathBuf> {
    let macos = executable.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    let is_app = app.extension().is_some_and(|extension| extension == "app");
    (macos.file_name()? == "MacOS" && contents.file_name()? == "Contents" && is_app)
        .then(|| contents.to_path_buf())
}

fn is_plain_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

//! Keeps the objects of parts from one build to the next, by the key of the part.
//!
//! One folder for all programs: `KSC_CACHE`, or that of the user for such files. `KSC_CACHE=0` keeps
//! nothing. Each object is a file that is written under another name and then renamed, and ends with a
//! hash of what is in it, so a build that is killed or runs at the same time does no harm. Nothing in
//! the folder is needed: whatever goes wrong with it, the part is built again.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

use crate::key::Id;

/// The variables that this module reads. They do not change an object.
pub(crate) const VARIABLES: [&str; 3] = ["KSC_CACHE", "KSC_CACHE_LIMIT", "KSC_CHECK_CACHE"];

/// The most bytes in the folder after a build. `KSC_CACHE_LIMIT=<bytes>` sets another limit.
const LIMIT: u64 = 256 << 20;

/// The time of an object that is used is only set if it is older than this.
const FRESH: Duration = Duration::from_secs(3600);

pub(crate) struct Store {
    folder: PathBuf,
    /// The bytes that this build added.
    added: AtomicUsize,
}

impl Store {
    /// `None` if there is no folder for it, or the user wants none.
    pub(crate) fn open() -> Option<Self> {
        let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let folder = match std::env::var_os("KSC_CACHE") {
            Some(v) if v == "0" => return None,
            Some(v) if !v.is_empty() => PathBuf::from(v),
            _ if cfg!(windows) => set("LOCALAPPDATA")?.join("ksc").join("parts"),
            _ => set("XDG_CACHE_HOME").or_else(|| Some(set("HOME")?.join(".cache")))?.join("ksc").join("parts"),
        };
        fs::create_dir_all(&folder).ok()?;
        Some(Self { folder, added: AtomicUsize::new(0) })
    }

    /// The object with this key.
    pub(crate) fn get(&self, key: &Id) -> Option<Vec<u8>> {
        let path = self.folder.join(hex(key));
        let mut bytes = fs::read(&path).ok()?;
        let end = bytes.len().checked_sub(size_of::<Id>())?;
        if checksum(key, &bytes[..end]) != bytes[end..] {
            return None;
        }
        bytes.truncate(end);
        let is_old = |m: fs::Metadata| m.modified().is_ok_and(|t| t.elapsed().is_ok_and(|age| age > FRESH));
        if fs::metadata(&path).is_ok_and(is_old) {
            // The ones that nobody used for the longest time go first.
            let _ = File::options().write(true).open(&path).and_then(|f| f.set_modified(SystemTime::now()));
        }
        Some(bytes)
    }

    pub(crate) fn put(&self, key: &Id, mut object: Vec<u8>) {
        object.extend(checksum(key, &object));
        let path = self.folder.join(hex(key));
        let own = path.with_extension(format!("{}.new", std::process::id()));
        if fs::write(&own, &object).and_then(|()| fs::rename(&own, &path)).is_err() {
            let _ = fs::remove_file(&own);
        }
        self.added.fetch_add(object.len(), Ordering::Relaxed);
    }

    /// Removes the oldest files if there are too many bytes, also those of builds that were killed.
    pub(crate) fn trim(&self) {
        if self.added.load(Ordering::Relaxed) == 0 {
            return;
        }
        let limit = std::env::var("KSC_CACHE_LIMIT").ok().and_then(|v| v.parse().ok()).unwrap_or(LIMIT);
        let Ok(files) = fs::read_dir(&self.folder) else { return };
        let mut files: Vec<(SystemTime, u64, PathBuf)> = files
            .flatten()
            .filter_map(|f| {
                let m = f.metadata().ok().filter(fs::Metadata::is_file)?;
                Some((m.modified().ok()?, m.len(), f.path()))
            })
            .collect();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        if total <= limit {
            return;
        }
        files.sort();
        for (_, size, path) in files {
            // Some more, so that not every build has to do this.
            if total <= limit / 4 * 3 {
                break;
            }
            if fs::remove_file(path).is_ok() {
                total -= size;
            }
        }
    }
}

fn checksum(key: &Id, object: &[u8]) -> [u8; size_of::<Id>()] {
    Sha256::new().chain_update(key).chain_update(object).finalize().into()
}

fn hex(key: &Id) -> String {
    key.iter().map(|b| format!("{b:02x}")).collect()
}

/// True with `KSC_CHECK_CACHE=1`: each kept object is made again, and it is an error if it is not the same.
pub(crate) fn is_checked() -> bool {
    std::env::var_os("KSC_CHECK_CACHE").is_some_and(|v| v != OsString::new())
}

/// Stands for this compiler, with LLVM in it: a hash of its file, read in pieces by several threads.
pub(crate) fn compiler_id() -> Option<Id> {
    static ID: OnceLock<Option<Id>> = OnceLock::new();
    *ID.get_or_init(|| {
        const PIECE: u64 = 1 << 20;
        let path = std::env::current_exe().ok()?;
        let len = fs::metadata(&path).ok()?.len();
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get() as u64);
        // Where a thread starts must not depend on their number, or the hash would.
        let pieces = len.div_ceil(PIECE);
        let read = |thread: u64| -> std::io::Result<Vec<(u64, Id)>> {
            let mut out = Vec::new();
            let mut file = File::open(&path)?;
            let mut buffer = Vec::with_capacity(PIECE as usize);
            for piece in pieces * thread / threads..pieces * (thread + 1) / threads {
                buffer.clear();
                std::io::Seek::seek(&mut file, std::io::SeekFrom::Start(piece * PIECE))?;
                Read::take(&mut file, PIECE).read_to_end(&mut buffer)?;
                out.push((piece, Sha256::digest(&buffer).into()));
            }
            Ok(out)
        };
        let parts: Vec<std::io::Result<Vec<(u64, Id)>>> = std::thread::scope(|s| {
            let read = &read;
            let all: Vec<_> = (0..threads).map(|t| s.spawn(move || read(t))).collect();
            all.into_iter().map(|t| t.join().expect("no panic")).collect()
        });
        let mut hash = Sha256::new().chain_update(len.to_le_bytes());
        for part in parts {
            for (_, id) in part.ok()? {
                hash.update(id);
            }
        }
        Some(hash.finalize().into())
    })
}

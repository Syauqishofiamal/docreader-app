//! Recent files: what was opened, and how to open it again.
//!
//! Stored in the app's private data folder. The page only ever sees an id,
//! the name, the format, where it came from and when; the file's address or
//! private copy stays here.
//!
//! - Files picked with the file picker keep Android's lasting read access,
//!   so they open again from where they are.
//! - Files sent by another app (WhatsApp "Open with" or "Share") only come
//!   with short-lived access, so a private copy is kept (small files only,
//!   and only the newest few), the way office apps do it.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Files listed.
pub const MAX_RECENT: usize = 30;
/// Private copies kept of files sent by other apps, and their size limit.
pub const MAX_COPIES: usize = 10;
pub const MAX_COPY_BYTES: u64 = 25 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Location {
    /// A content:// address with lasting read access (Android).
    Uri(String),
    /// A file path (desktop).
    Path(String),
    /// A private copy, by file name inside the copies folder.
    Copy(String),
    /// Can't be opened again from here (too large to copy, or access ended).
    Gone,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub format: String,
    pub source: String,
    pub opened_at: u64,
    pub size: u64,
    pub location: Location,
}

/// What the page gets for each entry.
#[derive(Debug, Serialize)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub format: String,
    pub source: String,
    pub opened_at: u64,
    pub size: u64,
    pub can_open: bool,
}

impl From<&Entry> for Item {
    fn from(e: &Entry) -> Self {
        Item {
            id: e.id.clone(),
            name: e.name.clone(),
            format: e.format.clone(),
            source: e.source.clone(),
            opened_at: e.opened_at,
            size: e.size,
            can_open: e.location != Location::Gone,
        }
    }
}

/// The recent list on disk: `<dir>/recent.json` and `<dir>/copies/`.
pub struct Store {
    dir: PathBuf,
}

/// What a change released: private copies already deleted, and content
/// addresses whose lasting access the caller should give back to Android.
#[derive(Debug, Default)]
pub struct Released {
    pub uris: Vec<String>,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A new id: hex of the current time in nanoseconds and a counter.
pub fn new_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{:x}{:04x}", nanos, COUNTER.fetch_add(1, Ordering::Relaxed) & 0xffff)
}

/// Where a file came from, in the user's words, from its content address.
pub fn source_of(uri: &str) -> &'static str {
    let authority = uri.strip_prefix("content://").and_then(|rest| rest.split('/').next()).unwrap_or_default();
    match authority {
        a if a.starts_with("com.whatsapp.w4b") => "WhatsApp Business",
        a if a.starts_with("com.whatsapp") => "WhatsApp",
        a if a.starts_with("org.telegram") => "Telegram",
        a if a.starts_with("com.google.android.gm") => "Gmail",
        a if a.starts_with("com.google.android.apps.docs") => "Google Drive",
        a if a.starts_with("com.google.android.apps.photos") => "Google Photos",
        "com.android.providers.downloads.documents" | "downloads" => "Downloads",
        "com.android.externalstorage.documents" => "Phone storage",
        "com.android.providers.media.documents" | "media" => "Photos and media",
        _ => "Files",
    }
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Store { dir }
    }

    fn list_path(&self) -> PathBuf {
        self.dir.join("recent.json")
    }

    fn copies(&self) -> PathBuf {
        self.dir.join("copies")
    }

    /// The stored list; a missing or damaged file is an empty list.
    pub fn load(&self) -> Vec<Entry> {
        fs::read(self.list_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save(&self, list: &[Entry]) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join("recent.json.tmp");
        fs::write(&tmp, serde_json::to_vec(list).map_err(io::Error::other)?)?;
        fs::rename(tmp, self.list_path())
    }

    pub fn get(&self, id: &str) -> Option<Entry> {
        self.load().into_iter().find(|e| e.id == id)
    }

    /// Full path of a private copy. Names are ones this store made (hex), never page input.
    pub fn copy_path(&self, file: &str) -> Option<PathBuf> {
        file.chars().all(|c| c.is_ascii_hexdigit()).then(|| self.copies().join(file))
    }

    /// Keeps a private copy of `reader` under `id`, if it fits the size limit.
    pub fn keep_copy(&self, id: &str, reader: impl Read) -> io::Result<Option<String>> {
        let Some(path) = self.copy_path(id) else { return Ok(None) };
        fs::create_dir_all(self.copies())?;
        let mut out = File::create(&path)?;
        let copied = io::copy(&mut reader.take(MAX_COPY_BYTES + 1), &mut out)?;
        out.flush()?;
        if copied > MAX_COPY_BYTES {
            drop(out);
            fs::remove_file(&path)?;
            return Ok(None);
        }
        Ok(Some(id.to_owned()))
    }

    /// Puts `entry` first. The same file opened again replaces its old entry.
    pub fn add(&self, entry: Entry) -> io::Result<Released> {
        let mut list = self.load();
        let mut released = Released::default();
        let same = |e: &Entry| match (&e.location, &entry.location) {
            (Location::Uri(a), Location::Uri(b)) | (Location::Path(a), Location::Path(b)) => a == b,
            (Location::Copy(_) | Location::Gone, Location::Copy(_) | Location::Gone) => {
                e.name == entry.name && e.size == entry.size
            }
            _ => false,
        };
        let (old, mut kept): (Vec<_>, Vec<_>) = list.drain(..).partition(|e| same(e));
        for e in old {
            // The new entry has the same address, so keep its access; drop old copies.
            if !matches!(e.location, Location::Uri(_)) {
                self.forget(&e, &mut released);
            }
        }
        kept.insert(0, entry);
        self.trim(&mut kept, &mut released);
        self.save(&kept)?;
        Ok(released)
    }

    /// Moves an entry to the top after it was opened again.
    pub fn touch(&self, id: &str) -> io::Result<()> {
        let mut list = self.load();
        if let Some(i) = list.iter().position(|e| e.id == id) {
            let mut e = list.remove(i);
            e.opened_at = now();
            list.insert(0, e);
            self.save(&list)?;
        }
        Ok(())
    }

    /// Marks an entry as not openable any more (its access ended).
    pub fn mark_gone(&self, id: &str) -> io::Result<Released> {
        let mut list = self.load();
        let mut released = Released::default();
        if let Some(e) = list.iter_mut().find(|e| e.id == id) {
            let old = std::mem::replace(&mut e.location, Location::Gone);
            self.forget(&Entry { location: old, ..e.clone() }, &mut released);
        }
        self.save(&list)?;
        Ok(released)
    }

    pub fn remove(&self, id: &str) -> io::Result<Released> {
        let mut list = self.load();
        let mut released = Released::default();
        if let Some(i) = list.iter().position(|e| e.id == id) {
            let e = list.remove(i);
            self.forget(&e, &mut released);
        }
        self.save(&list)?;
        Ok(released)
    }

    pub fn clear(&self) -> io::Result<Released> {
        let mut released = Released::default();
        for e in self.load() {
            self.forget(&e, &mut released);
        }
        let _ = fs::remove_dir_all(self.copies());
        self.save(&[])?;
        Ok(released)
    }

    /// Keeps the list and the copies within their limits, oldest out first.
    fn trim(&self, list: &mut Vec<Entry>, released: &mut Released) {
        while list.len() > MAX_RECENT {
            if let Some(e) = list.pop() {
                self.forget(&e, released);
            }
        }
        let mut copies = 0;
        for e in list.iter_mut() {
            if matches!(e.location, Location::Copy(_)) {
                copies += 1;
                if copies > MAX_COPIES {
                    let old = std::mem::replace(&mut e.location, Location::Gone);
                    self.forget(&Entry { location: old, ..e.clone() }, released);
                }
            }
        }
    }

    fn forget(&self, e: &Entry, released: &mut Released) {
        match &e.location {
            Location::Copy(file) => {
                if let Some(p) = self.copy_path(file) {
                    let _ = fs::remove_file(p);
                }
            }
            Location::Uri(uri) => released.uris.push(uri.clone()),
            Location::Path(_) | Location::Gone => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("docreader-recent-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Store::new(dir)
    }

    fn entry(id: &str, location: Location) -> Entry {
        Entry {
            id: id.into(),
            name: format!("{id}.pdf"),
            format: "pdf".into(),
            source: "Files".into(),
            opened_at: 1,
            size: 10,
            location,
        }
    }

    #[test]
    fn sources_in_plain_words() {
        assert_eq!(source_of("content://com.whatsapp.provider.media/item/1"), "WhatsApp");
        assert_eq!(source_of("content://com.android.providers.downloads.documents/document/192486"), "Downloads");
        assert_eq!(source_of("content://something.else/x"), "Files");
        assert_eq!(source_of("/home/me/a.pdf"), "Files");
    }

    #[test]
    fn newest_first_same_file_once_and_capped() -> io::Result<()> {
        let s = store("cap");
        s.add(entry("a1", Location::Uri("content://p/a".into())))?;
        s.add(entry("b2", Location::Uri("content://p/b".into())))?;
        // The same address again replaces the old entry and keeps its access.
        let released = s.add(entry("c3", Location::Uri("content://p/a".into())))?;
        assert!(released.uris.is_empty());
        let ids: Vec<_> = s.load().into_iter().map(|e| e.id).collect();
        assert_eq!(ids, ["c3", "b2"]);
        for i in 0..MAX_RECENT + 5 {
            s.add(entry(&format!("{i:x}0"), Location::Uri(format!("content://p/{i}"))))?;
        }
        assert_eq!(s.load().len(), MAX_RECENT);
        Ok(())
    }

    #[test]
    fn copies_are_limited_and_deleted() -> io::Result<()> {
        let s = store("copies");
        for i in 0..MAX_COPIES + 2 {
            let id = format!("{i:x}a");
            let kept = s.keep_copy(&id, &b"data"[..])?.ok_or_else(|| io::Error::other("not kept"))?;
            let mut e = entry(&id, Location::Copy(kept));
            e.name = format!("file{i}.pdf");
            s.add(e)?;
        }
        let list = s.load();
        let copies = list.iter().filter(|e| matches!(e.location, Location::Copy(_))).count();
        assert_eq!(copies, MAX_COPIES);
        assert_eq!(list.iter().filter(|e| e.location == Location::Gone).count(), 2);
        // Clearing removes every copy.
        s.clear()?;
        assert!(s.load().is_empty());
        assert!(!s.copies().exists());
        Ok(())
    }

    #[test]
    fn too_big_to_copy_and_page_ids_are_not_paths() -> io::Result<()> {
        let s = store("big");
        let big = io::repeat(0).take(MAX_COPY_BYTES + 10);
        assert_eq!(s.keep_copy("ab", big)?, None);
        assert!(s.copy_path("../etc/passwd").is_none());
        assert!(s.copy_path("ab12").is_some());
        Ok(())
    }
}

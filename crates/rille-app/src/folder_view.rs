//! The explorer's disk work, off the UI thread: a folder with tens of
//! thousands of files, or a slow or failing drive, must never hold up the
//! window. The UI asks, shows what it has, and takes the result when an event
//! says it is there. Every folder listing has its own thread and every drive
//! its own for the tree, so a drive that hangs holds up only itself.

use crate::{App, SortKey, UiEvent, explorer, sort_rows};
use rille_library::TrackRow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Subfolders are read again when asked for after this long.
const TREE_FRESH: Duration = Duration::from_secs(2);
/// How often the tree is told about new subfolders while more are read.
const TREE_NOTIFY_EVERY: Duration = Duration::from_millis(100);

/// What the browser shows of a folder.
#[derive(Clone, Debug, PartialEq)]
pub struct FolderQuery {
    pub dir: PathBuf,
    /// Only files with this in their tags or path (empty: all).
    pub search: String,
    /// Column and descending; `None` keeps the order by file name.
    pub sort: Option<(SortKey, bool)>,
}

/// A folder's rows, ready to show.
pub struct FolderView {
    pub query: FolderQuery,
    /// The canonical folder, as in [`UiEvent::FolderMetaChanged`].
    pub canon: PathBuf,
    pub rows: Vec<TrackRow>,
}

#[derive(Default)]
pub(crate) struct FolderViewState(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    /// The last request; results for anything else are dropped.
    wanted: Option<FolderQuery>,
    /// Folders being listed, each by its own thread.
    reading: HashSet<PathBuf>,
    /// Folders asked for again while being listed.
    again: HashSet<PathBuf>,
    ready: Option<FolderView>,
    subfolders: HashMap<PathBuf, Subfolders>,
    /// Folders whose subfolders are to be read, by drive; a drive is in here
    /// while its thread runs.
    queues: HashMap<PathBuf, VecDeque<PathBuf>>,
}

struct Subfolders {
    /// `None` until read the first time.
    list: Option<Arc<Vec<PathBuf>>>,
    read_at: Instant,
    queued: bool,
}

/// The drive a folder is on, from its path alone (asking the disk could hang).
fn drive_of(p: &Path) -> PathBuf {
    let depth = if p.starts_with("/run/media") {
        5
    } else if p.starts_with("/media") {
        4
    } else if p.starts_with("/mnt") || p.starts_with("/Volumes") {
        3
    } else {
        1
    };
    p.components().take(depth).map(Component::as_os_str).collect()
}

impl App {
    fn views(&self) -> MutexGuard<'_, Inner> {
        self.folder_view.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Reads a folder in the background; [`UiEvent::FolderViewReady`] follows
    /// unless another request comes first.
    pub fn request_folder_view(self: &Arc<Self>, query: FolderQuery) {
        let mut v = self.views();
        let dir = query.dir.clone();
        v.wanted = Some(query);
        if !v.reading.insert(dir.clone()) {
            v.again.insert(dir);
            return;
        }
        drop(v);
        let app = self.clone();
        let read = dir.clone();
        let spawned = std::thread::Builder::new().name("folder-view".into()).spawn(move || app.read_folder_view(&read));
        if let Err(e) = spawned {
            self.views().reading.remove(&dir);
            self.notify(UiEvent::Status(format!("Cannot read the folder: {e}")));
        }
    }

    /// The rows for `query` once they are there. Each result is given once.
    pub fn take_folder_view(&self, query: &FolderQuery) -> Option<FolderView> {
        let mut v = self.views();
        if v.ready.as_ref().is_some_and(|r| r.query == *query) { v.ready.take() } else { None }
    }

    fn read_folder_view(self: Arc<Self>, dir: &Path) {
        // Its own connection: the UI thread uses the shared one.
        let lib = self.open_library();
        loop {
            let query = {
                let mut v = self.views();
                v.again.remove(dir);
                match v.wanted.clone() {
                    Some(q) if q.dir == dir && !self.is_shut_down() => q,
                    _ => {
                        v.reading.remove(dir);
                        return;
                    }
                }
            };
            let mut rows = match &lib {
                Ok(lib) => self.folder_rows_with(dir, lib),
                Err(_) => self.folder_rows(dir),
            };
            let needle = query.search.to_lowercase();
            if !needle.is_empty() {
                rows.retain(|r| {
                    [&r.title, &r.artist, &r.label, &r.genre].iter().any(|f| f.to_lowercase().contains(&needle))
                        || r.path.to_string_lossy().to_lowercase().contains(&needle)
                });
            }
            if let Some((key, descending)) = query.sort {
                sort_rows(&mut rows, key, descending);
            }
            let canon = dir.canonicalize().unwrap_or_else(|_| dir.to_owned());
            let mut v = self.views();
            if v.wanted.as_ref() == Some(&query) {
                v.ready = Some(FolderView { query, canon, rows });
                self.notify(UiEvent::FolderViewReady);
            }
            if !v.again.contains(dir) {
                v.reading.remove(dir);
                return;
            }
        }
    }

    /// The subfolders of `dir` as last read (`None`: not yet). They are read
    /// in the background when that is a while ago; if they turn out
    /// different, [`UiEvent::ExplorerChanged`] follows.
    pub fn subfolders(self: &Arc<Self>, dir: &Path) -> Option<Arc<Vec<PathBuf>>> {
        let mut v = self.views();
        let entry = v.subfolders.entry(dir.to_owned()).or_insert_with(|| Subfolders {
            list: None,
            read_at: Instant::now(),
            queued: false,
        });
        let list = entry.list.clone();
        if entry.queued || (list.is_some() && entry.read_at.elapsed() < TREE_FRESH) {
            return list;
        }
        entry.queued = true;
        let drive = drive_of(dir);
        if let Some(q) = v.queues.get_mut(&drive) {
            q.push_back(dir.to_owned());
            return list;
        }
        v.queues.insert(drive.clone(), VecDeque::from([dir.to_owned()]));
        drop(v);
        let app = self.clone();
        let key = drive.clone();
        if std::thread::Builder::new().name("folder-tree".into()).spawn(move || app.read_subfolders(&key)).is_err() {
            let mut v = self.views();
            for d in v.queues.remove(&drive).unwrap_or_default() {
                if let Some(e) = v.subfolders.get_mut(&d) {
                    e.queued = false;
                }
            }
        }
        list
    }

    fn read_subfolders(self: Arc<Self>, drive: &Path) {
        let mut changed = false;
        let mut last_notify = Instant::now();
        loop {
            let dir = {
                let mut v = self.views();
                match v.queues.get_mut(drive).and_then(VecDeque::pop_front) {
                    Some(d) if !self.is_shut_down() => d,
                    _ => {
                        v.queues.remove(drive);
                        if changed {
                            self.notify(UiEvent::ExplorerChanged);
                        }
                        return;
                    }
                }
            };
            let list = explorer::subfolders(&dir);
            if let Some(e) = self.views().subfolders.get_mut(&dir) {
                changed |= e.list.as_deref() != Some(&list);
                *e = Subfolders { list: Some(Arc::new(list)), read_at: Instant::now(), queued: false };
            }
            if changed && last_notify.elapsed() >= TREE_NOTIFY_EVERY {
                changed = false;
                last_notify = Instant::now();
                self.notify(UiEvent::ExplorerChanged);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drives_from_paths() {
        let d = |p: &str| drive_of(Path::new(p)).to_string_lossy().into_owned();
        assert_eq!(d("/run/media/dj/STICK/a/b"), "/run/media/dj/STICK");
        assert_eq!(d("/media/dj/STICK/a"), "/media/dj/STICK");
        assert_eq!(d("/mnt/disk/a"), "/mnt/disk");
        assert_eq!(d("/Volumes/STICK/a"), "/Volumes/STICK");
        assert_eq!((d("/home/dj/Music"), d("/")), ("/".into(), "/".into()));
    }
}

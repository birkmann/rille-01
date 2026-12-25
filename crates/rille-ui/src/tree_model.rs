//! The browser's source tree: Track Collection, Playlists, Explorer (places
//! and their folders), Music Folders and History, shown as a flat list with
//! depths. Folders are listed when expanded.

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!(<QtCore/QAbstractListModel>);
        type QAbstractListModel;

        include!("cxx-qt-lib/qhash.h");
        type QHash_i32_QByteArray = cxx_qt_lib::QHash<cxx_qt_lib::QHashPair_i32_QByteArray>;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qmodelindex.h");
        type QModelIndex = cxx_qt_lib::QModelIndex;
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qlist.h");
        type QList_i32 = cxx_qt_lib::QList<i32>;
    }

    unsafe extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[base = QAbstractListModel]
        #[qproperty(i32, count)]
        type BrowserTreeModel = super::BrowserTreeRust;

        #[qinvokable]
        fn refresh(self: Pin<&mut BrowserTreeModel>);

        /// Expands or collapses `row`.
        #[qinvokable]
        fn toggle(self: Pin<&mut BrowserTreeModel>, row: i32);

        /// Kind of `row`: 0 collection, 1 playlist, 2 history session,
        /// 3 folder, 4 group, 5 playlist folder, 6 suggestions, 7–10
        /// Beatport (see the `KIND_BEATPORT_*` constants), −1 none.
        #[qinvokable]
        #[cxx_name = "kindAt"]
        fn kind_at(self: &BrowserTreeModel, row: i32) -> i32;

        /// Playlist or session id, or the folder's path token.
        #[qinvokable]
        #[cxx_name = "idAt"]
        fn id_at(self: &BrowserTreeModel, row: i32) -> i64;

        #[qinvokable]
        #[cxx_name = "labelAt"]
        fn label_at(self: &BrowserTreeModel, row: i32) -> QString;

        /// Full path of a folder row, for display.
        #[qinvokable]
        #[cxx_name = "pathTextAt"]
        fn path_text_at(self: &BrowserTreeModel, row: i32) -> QString;

        /// Whether a folder row is one of the music folders (library roots).
        #[qinvokable]
        #[cxx_name = "isMusicFolder"]
        fn is_music_folder(self: &BrowserTreeModel, row: i32) -> bool;
    }

    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginInsertRows"]
        fn begin_insert_rows(self: Pin<&mut BrowserTreeModel>, parent: &QModelIndex, first: i32, last: i32);
        #[inherit]
        #[cxx_name = "endInsertRows"]
        fn end_insert_rows(self: Pin<&mut BrowserTreeModel>);
        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        fn begin_remove_rows(self: Pin<&mut BrowserTreeModel>, parent: &QModelIndex, first: i32, last: i32);
        #[inherit]
        #[cxx_name = "endRemoveRows"]
        fn end_remove_rows(self: Pin<&mut BrowserTreeModel>);
        #[inherit]
        fn index(self: &BrowserTreeModel, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;
        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(
            self: Pin<&mut BrowserTreeModel>,
            top_left: &QModelIndex,
            bottom_right: &QModelIndex,
            roles: &QList_i32,
        );

        #[cxx_override]
        fn data(self: &BrowserTreeModel, index: &QModelIndex, role: i32) -> QVariant;
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &BrowserTreeModel) -> QHash_i32_QByteArray;
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &BrowserTreeModel, parent: &QModelIndex) -> i32;
    }
}

use core::pin::Pin;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use cxx_qt::CxxQtType;
use cxx_qt_lib::{QByteArray, QHash, QHashPair_i32_QByteArray, QList, QModelIndex, QString, QVariant};
use rille_app::explorer::{self, PlaceKind};

use crate::global::{app, path_token, token_path};

pub const KIND_COLLECTION: i32 = 0;
pub const KIND_PLAYLIST: i32 = 1;
pub const KIND_HISTORY: i32 = 2;
pub const KIND_FOLDER: i32 = 3;
pub const KIND_GROUP: i32 = 4;
pub const KIND_PLAYLIST_FOLDER: i32 = 5;
pub const KIND_SUGGESTIONS: i32 = 6;
/// Beatport search (or "Sign in" while signed out).
pub const KIND_BEATPORT_SEARCH: i32 = 7;
pub const KIND_BEATPORT_RECENT: i32 = 8;
/// One of the user's Beatport playlists (id = Beatport's).
pub const KIND_BEATPORT_PLAYLIST: i32 = 9;
/// A Beatport chart: id [`BP_TOP100`], [`BP_PURCHASES`], or a genre id for
/// that genre's Top 100.
pub const KIND_BEATPORT_LIST: i32 = 10;
/// An artist's / a label's tracks (id = Beatport's); opened from a track's
/// links, not shown in the tree.
pub const KIND_BEATPORT_ARTIST: i32 = 11;
pub const KIND_BEATPORT_LABEL: i32 = 12;
pub const BP_TOP100: i64 = 0;
pub const BP_PURCHASES: i64 = -1;
/// Id of the "Offline" node (kind [`KIND_BEATPORT_RECENT`]; 0 = all streamed).
pub const BP_OFFLINE: i64 = 1;
/// Ids of the Beatport folders (kind [`KIND_PLAYLIST_FOLDER`]).
pub const BP_FOLDER_PLAYLISTS: i64 = -1;
pub const BP_FOLDER_GENRES: i64 = -2;

#[derive(Clone)]
struct Node {
    label: String,
    kind: i32,
    id: i64,
    depth: i32,
    expandable: bool,
    /// Key in the expanded set.
    key: String,
    icon: &'static str,
    /// Track count or date, shown dimmed after the label.
    detail: String,
}

const ROLES: &[&str] = &["label", "kind", "nodeId", "depth", "expandable", "expanded", "icon", "detail"];

pub struct BrowserTreeRust {
    count: i32,
    nodes: Vec<Node>,
    expanded: HashSet<String>,
}

impl Default for BrowserTreeRust {
    fn default() -> Self {
        Self {
            count: 0,
            nodes: Vec::new(),
            expanded: ["g:playlists", "g:beatport", "g:bp-playlists"].into_iter().map(String::from).collect(),
        }
    }
}

fn folder_key(p: &Path) -> String {
    format!("f:{}", p.display())
}

impl BrowserTreeRust {
    fn build(&self) -> Vec<Node> {
        let Some(app) = app() else { return Vec::new() };
        let mut out = Vec::new();
        let group = |label: &str, key: &str, icon: &'static str| Node {
            label: label.into(),
            kind: KIND_GROUP,
            id: 0,
            depth: 0,
            expandable: true,
            key: key.into(),
            icon,
            detail: String::new(),
        };
        let total = app.track_count();
        out.push(Node {
            label: "Track Collection".into(),
            kind: KIND_COLLECTION,
            id: 0,
            depth: 0,
            expandable: false,
            key: "collection".into(),
            icon: "library",
            detail: total.to_string(),
        });
        if app.settings().suggestions {
            out.push(Node {
                label: "Suggestions".into(),
                kind: KIND_SUGGESTIONS,
                id: 0,
                depth: 0,
                expandable: false,
                key: "suggestions".into(),
                icon: "suggest",
                detail: String::new(),
            });
        }

        out.push(group("Playlists", "g:playlists", "list"));
        if self.expanded.contains("g:playlists") {
            self.playlists(&app.playlists(), 1, &mut out);
        }

        out.push(group("Beatport", "g:beatport", "cloud"));
        if self.expanded.contains("g:beatport") {
            self.beatport(app, &mut out);
        }

        out.push(group("Explorer", "g:explorer", "folder"));
        if self.expanded.contains("g:explorer") {
            for place in explorer::places() {
                let icon = match place.kind {
                    PlaceKind::Home => "home",
                    PlaceKind::Music => "music",
                    PlaceKind::Drive => "drive",
                    PlaceKind::Root => "computer",
                };
                self.folder(&place.path, place.name, icon, 1, &mut out);
            }
        }

        out.push(group("Music Folders", "g:roots", "music"));
        if self.expanded.contains("g:roots") {
            for root in app.settings().library_roots {
                let name = root.file_name().map_or_else(|| root.display().to_string(), |n| n.to_string_lossy().into());
                self.folder(&root, name, "folder", 1, &mut out);
            }
        }

        out.push(group("History", "g:history", "clock"));
        if self.expanded.contains("g:history") {
            for s in app.history_sessions().iter().take(50) {
                out.push(Node {
                    label: format_date(s.started),
                    kind: KIND_HISTORY,
                    id: s.id,
                    depth: 1,
                    expandable: false,
                    key: format!("h:{}", s.id),
                    icon: "clock",
                    detail: s.track_count.to_string(),
                });
            }
        }
        out
    }

    /// Signed in: search, the Top 100, the user's playlists (open from the
    /// start), the genres' Top 100s, purchases and the streamed tracks.
    fn beatport(&self, app: &std::sync::Arc<rille_app::App>, out: &mut Vec<Node>) {
        let account = app.beatport_account();
        let node = |label: String, kind: i32, id: i64, depth: i32, key: String, icon: &'static str, detail: String| {
            Node { label, kind, id, depth, expandable: false, key, icon, detail }
        };
        let recent = node(
            "Recently streamed".into(),
            KIND_BEATPORT_RECENT,
            0,
            1,
            "bp:recent".into(),
            "clock",
            app.streamed_count().to_string(),
        );
        // Downloaded tracks play without a connection (and signed out).
        let offline = node(
            "Offline".into(),
            KIND_BEATPORT_RECENT,
            BP_OFFLINE,
            1,
            "bp:offline".into(),
            "check",
            app.offline_count().to_string(),
        );
        let Some(account) = account else {
            out.push(node(
                "Sign in to Beatport…".into(),
                KIND_BEATPORT_SEARCH,
                0,
                1,
                "bp:search".into(),
                "search",
                String::new(),
            ));
            out.push(offline);
            out.push(recent);
            return;
        };
        out.push(node("Search".into(), KIND_BEATPORT_SEARCH, 0, 1, "bp:search".into(), "search", account));
        out.push(node("Top 100".into(), KIND_BEATPORT_LIST, BP_TOP100, 1, "bp:top".into(), "star", String::new()));

        // A folder, filled (fetched the first time) while it is open.
        let folder = |label: &str, id: i64, key: &str, out: &mut Vec<Node>| {
            out.push(Node {
                label: label.into(),
                kind: KIND_PLAYLIST_FOLDER,
                id,
                depth: 1,
                expandable: true,
                key: key.into(),
                icon: "folder",
                detail: String::new(),
            });
            self.expanded.contains(key)
        };
        if folder("My playlists", BP_FOLDER_PLAYLISTS, "g:bp-playlists", out) {
            for p in app.beatport_playlists() {
                // Downloaded: a (green) check, and how far while it downloads.
                let (icon, detail) = match app.beatport_playlist_offline(p.id) {
                    Some((done, all)) if done < all => ("import", format!("{done}/{all}")),
                    Some((_, all)) => ("check", all.to_string()),
                    None => ("list", p.track_count.map_or_else(String::new, |n| n.to_string())),
                };
                out.push(node(p.name, KIND_BEATPORT_PLAYLIST, p.id, 2, format!("bp:p:{}", p.id), icon, detail));
            }
        }
        if folder("Genres · Top 100", BP_FOLDER_GENRES, "g:bp-genres", out) {
            for g in app.beatport_genres() {
                out.push(node(g.name, KIND_BEATPORT_LIST, g.id, 2, format!("bp:g:{}", g.id), "list", String::new()));
            }
        }
        out.push(node(
            "Purchases".into(),
            KIND_BEATPORT_LIST,
            BP_PURCHASES,
            1,
            "bp:purchases".into(),
            "import",
            String::new(),
        ));
        out.push(offline);
        out.push(recent);
    }

    fn playlists(&self, nodes: &[rille_app::PlaylistNode], depth: i32, out: &mut Vec<Node>) {
        for n in nodes {
            let key = format!("p:{}", n.id);
            out.push(Node {
                label: n.name.clone(),
                kind: if n.is_folder { KIND_PLAYLIST_FOLDER } else { KIND_PLAYLIST },
                id: n.id,
                depth,
                expandable: n.is_folder && !n.children.is_empty(),
                key: key.clone(),
                icon: if n.is_folder { "folder" } else { "list" },
                detail: if n.is_folder { String::new() } else { n.track_count.to_string() },
            });
            if n.is_folder && self.expanded.contains(&key) {
                self.playlists(&n.children, depth + 1, out);
            }
        }
    }

    fn folder(&self, path: &Path, label: String, icon: &'static str, depth: i32, out: &mut Vec<Node>) {
        let Some(app) = app() else { return };
        // As last read; the tree is refreshed when that changes.
        let subfolders = app.subfolders(path).unwrap_or_default();
        let key = folder_key(path);
        let expanded = self.expanded.contains(&key);
        out.push(Node {
            label,
            kind: KIND_FOLDER,
            id: path_token(path),
            depth,
            expandable: !subfolders.is_empty(),
            key,
            icon,
            detail: String::new(),
        });
        if expanded && depth < 24 {
            for sub in subfolders.iter() {
                let name = sub.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.folder(sub, name, "folder", depth + 1, out);
            }
        }
    }
}

/// A change to the shown rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowStep {
    Remove {
        at: usize,
        n: usize,
    },
    /// The new list's rows `at..at + n`, inserted at `at`.
    Insert {
        at: usize,
        n: usize,
    },
}

/// The steps that turn the rows `old` into `new` (keys, in order), top to
/// bottom: before each step everything above it is as in `new`.
fn row_steps(old: &[String], new: &[String]) -> Vec<RowStep> {
    let mut steps = Vec::new();
    let mut i = 0;
    let mut j = 0;
    while j < new.len() {
        match old[i..].iter().position(|k| *k == new[j]) {
            Some(0) => {
                i += 1;
                j += 1;
            }
            // Shown further down: what is in between is gone.
            Some(n) => {
                steps.push(RowStep::Remove { at: j, n });
                i += n;
            }
            None => {
                let rest: HashSet<&String> = old[i..].iter().collect();
                let n = new[j..].iter().take_while(|k| !rest.contains(k)).count();
                steps.push(RowStep::Insert { at: j, n });
                j += n;
            }
        }
    }
    if i < old.len() {
        steps.push(RowStep::Remove { at: j, n: old.len() - i });
    }
    steps
}

fn roles() -> QHash<QHashPair_i32_QByteArray> {
    let mut h = QHash::<QHashPair_i32_QByteArray>::default();
    for (i, n) in ROLES.iter().enumerate() {
        h.insert(256 + i as i32, QByteArray::from(*n));
    }
    h
}

impl qobject::BrowserTreeModel {
    fn refresh(mut self: Pin<&mut Self>) {
        let mut nodes = self.rust().build();
        // Only the rows that differ come and go, so the view keeps its place.
        let steps = {
            let keys = |nodes: &[Node]| nodes.iter().map(|n| n.key.clone()).collect::<Vec<_>>();
            row_steps(&keys(&self.rust().nodes), &keys(&nodes))
        };
        let root = QModelIndex::default();
        for step in steps {
            match step {
                RowStep::Remove { at, n } => {
                    self.as_mut().begin_remove_rows(&root, at as i32, (at + n) as i32 - 1);
                    self.as_mut().rust_mut().nodes.drain(at..at + n);
                    self.as_mut().end_remove_rows();
                }
                RowStep::Insert { at, n } => {
                    self.as_mut().begin_insert_rows(&root, at as i32, (at + n) as i32 - 1);
                    // Rows before `at` are final, so it is the new list's place too.
                    let new: Vec<Node> = nodes[at..at + n].to_vec();
                    self.as_mut().rust_mut().nodes.splice(at..at, new);
                    self.as_mut().end_insert_rows();
                }
            }
        }
        debug_assert_eq!(self.rust().nodes.len(), nodes.len());
        std::mem::swap(&mut self.as_mut().rust_mut().nodes, &mut nodes);
        let n = self.rust().nodes.len() as i32;
        self.as_mut().set_count(n);
        if n > 0 {
            let (a, b) = (self.index(0, 0, &root), self.index(n - 1, 0, &root));
            self.as_mut().data_changed(&a, &b, &QList::<i32>::default());
        }
    }

    fn toggle(mut self: Pin<&mut Self>, row: i32) {
        let Some(node) = self.rust().nodes.get(row.max(0) as usize) else { return };
        if !node.expandable {
            return;
        }
        let key = node.key.clone();
        let mut r = self.as_mut().rust_mut();
        if !r.expanded.remove(&key) {
            r.expanded.insert(key);
        }
        self.refresh();
    }

    fn kind_at(&self, row: i32) -> i32 {
        self.rust().nodes.get(row.max(0) as usize).map_or(-1, |n| n.kind)
    }

    fn id_at(&self, row: i32) -> i64 {
        self.rust().nodes.get(row.max(0) as usize).map_or(-1, |n| n.id)
    }

    fn label_at(&self, row: i32) -> QString {
        QString::from(self.rust().nodes.get(row.max(0) as usize).map_or("", |n| n.label.as_str()))
    }

    fn path_text_at(&self, row: i32) -> QString {
        let p = self
            .rust()
            .nodes
            .get(row.max(0) as usize)
            .filter(|n| n.kind == KIND_FOLDER)
            .and_then(|n| token_path(n.id))
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        QString::from(p)
    }

    fn is_music_folder(&self, row: i32) -> bool {
        let Some(app) = app() else { return false };
        let path: Option<PathBuf> =
            self.rust().nodes.get(row.max(0) as usize).filter(|n| n.kind == KIND_FOLDER).and_then(|n| token_path(n.id));
        path.is_some_and(|p| app.settings().library_roots.contains(&p))
    }

    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some(n) = self.rust().nodes.get(index.row().max(0) as usize) else { return QVariant::default() };
        match ROLES.get((role - 256).max(0) as usize).copied().unwrap_or("") {
            "label" => QVariant::from(&QString::from(n.label.as_str())),
            "kind" => QVariant::from(&n.kind),
            "nodeId" => QVariant::from(&n.id),
            "depth" => QVariant::from(&n.depth),
            "expandable" => QVariant::from(&n.expandable),
            "expanded" => QVariant::from(&self.rust().expanded.contains(&n.key)),
            "icon" => QVariant::from(&QString::from(n.icon)),
            "detail" => QVariant::from(&QString::from(n.detail.as_str())),
            _ => QVariant::default(),
        }
    }

    fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        roles()
    }

    fn row_count(&self, _parent: &QModelIndex) -> i32 {
        self.rust().nodes.len() as i32
    }
}

/// Unix seconds → "YYYY-MM-DD HH:MM" (UTC).
pub fn format_date(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", secs / 3600, secs % 3600 / 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(s: &str) -> Vec<String> {
        s.chars().map(String::from).collect()
    }

    #[test]
    fn row_steps_only_touch_what_changed() {
        let steps = |a: &str, b: &str| row_steps(&keys(a), &keys(b));
        assert_eq!(steps("abcd", "abcd"), []);
        // A folder opened, and closed again.
        assert_eq!(steps("abcd", "abxyzcd"), [RowStep::Insert { at: 2, n: 3 }]);
        assert_eq!(steps("abxyzcd", "abcd"), [RowStep::Remove { at: 2, n: 3 }]);
        // Two drives changed at once.
        assert_eq!(steps("abcd", "axbcyd"), [RowStep::Insert { at: 1, n: 1 }, RowStep::Insert { at: 4, n: 1 }]);
    }

    #[test]
    fn row_steps_always_arrive() {
        // Also with a folder shown twice (Explorer and Music Folders).
        let lists = ["", "a", "abc", "cba", "abab", "aab", "xaybz", "bca", "aaaa", "zabcabcz"];
        for a in lists {
            for b in lists {
                let (mut rows, new) = (keys(a), keys(b));
                for s in row_steps(&rows, &new) {
                    match s {
                        RowStep::Remove { at, n } => drop(rows.drain(at..at + n)),
                        RowStep::Insert { at, n } => drop(rows.splice(at..at, new[at..at + n].to_vec())),
                    }
                }
                assert_eq!(rows, new, "{a} → {b}");
            }
        }
    }
}

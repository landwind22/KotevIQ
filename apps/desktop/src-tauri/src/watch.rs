//! Linux file watcher for heritage folders (E-08, UC-03).
//!
//! A change re-indexes that file and re-runs matches for open requirements in this key
//! holder's own section. Other systems keep the 60-second pass in `WindowTick`.

#[cfg(target_os = "linux")]
use std::collections::BTreeMap;
#[cfg(target_os = "linux")]
use std::fs;
#[cfg(target_os = "linux")]
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::app::App;

/// Watches allowed heritage folders and re-indexes a file when the watcher reports a change.
#[derive(Debug)]
pub struct HeritageWatch {
    stop_when_dropped: Sender<()>,
    thread: JoinHandle<()>,
}

impl HeritageWatch {
    /// Starts the watcher. On a system with no inotify the start succeeds and the thread exits.
    pub fn start(app: Arc<App>) -> std::io::Result<Self> {
        let (stop_when_dropped, stopped) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::channel::<()>();
        let thread = thread::Builder::new().name("kotev-heritage-watch".into()).spawn(move || {
            #[cfg(target_os = "linux")]
            linux_loop(&app, &stopped, &ready_tx);
            #[cfg(not(target_os = "linux"))]
            {
                let _ = ready_tx.send(());
                let _ = (app, stopped);
            }
        })?;
        let _ = ready_rx.recv_timeout(Duration::from_secs(2));
        Ok(Self { stop_when_dropped, thread })
    }

    /// Ends the watcher after the event under way.
    pub fn stop(self) {
        drop(self.stop_when_dropped);
        let _ = self.thread.join();
    }
}

#[cfg(target_os = "linux")]
fn linux_loop(app: &App, stopped: &mpsc::Receiver<()>, ready: &Sender<()>) {
    use rustix::fs::inotify::{self, CreateFlags};
    use rustix::io::Errno;
    use std::mem::MaybeUninit;

    let Ok(fd) = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK) else {
        let _ = ready.send(());
        return;
    };
    let mut watched: BTreeMap<i32, PathBuf> = BTreeMap::new();
    refresh_watches(app, &fd, &mut watched);
    let _ = ready.send(());
    let mut buf = [MaybeUninit::uninit(); 1024];
    loop {
        if stopped.recv_timeout(Duration::from_millis(200)) != Err(RecvTimeoutError::Timeout) {
            break;
        }
        refresh_watches(app, &fd, &mut watched);
        let mut reader = inotify::Reader::new(&fd, &mut buf);
        loop {
            let entry = match reader.next() {
                Err(Errno::WOULDBLOCK) => break,
                Err(_) => return,
                Ok(entry) => entry,
            };
            let Some(dir) = watched.get(&entry.wd()).cloned() else { continue };
            let Some(name) = entry.file_name() else { continue };
            #[cfg(unix)]
            let path = {
                use std::os::unix::ffi::OsStrExt;
                dir.join(std::ffi::OsStr::from_bytes(name.to_bytes()))
            };
            #[cfg(not(unix))]
            let path = dir.join(name.to_string_lossy().as_ref());
            if path.is_dir() {
                let _ = inotify::add_watch(&fd, &path, watch_flags());
                continue;
            }
            let _ = app.index_changed_heritage_file(&path);
        }
    }
}

#[cfg(target_os = "linux")]
fn watch_flags() -> rustix::fs::inotify::WatchFlags {
    use rustix::fs::inotify::WatchFlags;
    WatchFlags::CLOSE_WRITE
        | WatchFlags::CREATE
        | WatchFlags::MOVED_TO
        | WatchFlags::MOVED_FROM
        | WatchFlags::DELETE
        | WatchFlags::DONT_FOLLOW
        | WatchFlags::ONLYDIR
}

#[cfg(target_os = "linux")]
fn refresh_watches(app: &App, fd: &rustix::fd::OwnedFd, watched: &mut BTreeMap<i32, PathBuf>) {
    let Ok(rules) = app.heritage_folder_rules() else { return };
    for rule in rules {
        if rule.rule != kotev_store::FolderRuleKind::Allow {
            continue;
        }
        add_tree(fd, Path::new(&rule.folder_path), watched);
    }
}

#[cfg(target_os = "linux")]
fn add_tree(fd: &rustix::fd::OwnedFd, root: &Path, watched: &mut BTreeMap<i32, PathBuf>) {
    use rustix::fs::inotify;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(meta) = fs::symlink_metadata(&dir) else { continue };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        if let Ok(wd) = inotify::add_watch(fd, &dir, watch_flags()) {
            watched.insert(wd, dir.clone());
        }
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            }
        }
    }
}

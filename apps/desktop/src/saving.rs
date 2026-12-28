//! Saving the files of recordings, and what was said in them as a text. It belongs to the app and not to a screen, so it
//! goes on when somebody leaves the list.
//!
//! A file grows in a folder that macOS keeps for this, on the disk where the file will be, and gets to its place only when
//! all of it is there. So a broken one never has the right name, and one that was there before stays until then. What
//! nobody has agreed to lose stays for good, and the new file gets a number, as in a browser.

use std::cell::RefCell;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write as _};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context as _, anyhow, bail};
use clowdermeet_protocol::{RecordingFile, RecordingId};
use gpui_kit::{App, AsyncApp, Context, EventEmitter, Subscription, Task, WeakEntity, Window};
use objc2_foundation::{NSFileManager, NSSearchPathDirectory, NSSearchPathDomainMask, NSURL};
use tokio::sync::watch;

use crate::backend::{Backend, FileOf, FileStream, TextFile, TextsOf};
use crate::ui::outside::{ChooseFile, Outside};

/// Everything that is being saved, and what has become of it. All windows share the one.
pub struct Savings {
    backend: Rc<dyn Backend>,
    outside: Outside,
    files: Vec<Entry>,
    /// Takes the unfinished files away.
    at_the_end_of_the_app: Option<Subscription>,
}

/// What somebody wants to have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    File(FileOf),
    /// The transcript of a recording with its summary.
    Texts(TextsOf),
}

struct Entry {
    which: Which,
    /// None while somebody chooses the place for a file.
    saving: Option<Saving>,
    unfinished: Unfinished,
    _work: Task<()>,
}

/// The same thing, whoever asks for it. The texts of a recording have no name here.
type Which = (RecordingId, Option<String>);

impl Item {
    fn which(&self) -> Which {
        match self {
            Self::File(of) => file(of),
            Self::Texts(of) => (of.recording.clone(), None),
        }
    }
}

fn file(of: &FileOf) -> Which {
    (of.recording.clone(), Some(of.name.clone()))
}

/// Stands in the place of the size of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saving {
    /// How much of it is there, in percent.
    Writing(u8),
    Saved,
    Failed,
}

/// For whoever says it in a few words, wherever they are by then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SavingEvent {
    Saved(Item),
    Failed(Item),
}

impl EventEmitter<SavingEvent> for Savings {}

impl Savings {
    pub fn new(backend: Rc<dyn Backend>, outside: Outside) -> Self {
        Self {
            backend,
            outside,
            files: Vec::new(),
            at_the_end_of_the_app: None,
        }
    }

    /// Asks where to, and begins. `file` is as the server lists it. Nothing happens if this file is on its way already.
    pub fn save(
        &mut self,
        of: FileOf,
        file: &RecordingFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let item = Item::File(of.clone());
        if self.is_on_its_way(&item) {
            return;
        }
        let place = (self.outside.choose_file)(&file.name, window, cx);
        let size = file.size_bytes;
        let unfinished = Unfinished::default();
        let work = {
            let (item, unfinished) = (item.clone(), unfinished.clone());
            cx.spawn(async move |this, cx| {
                let fetched = async {
                    let Some(place) = place.await? else {
                        return Ok(None);
                    };
                    let bytes = this.update(cx, |this, cx| {
                        this.set(&item, Saving::Writing(0), cx);
                        this.backend.file(of, 0..size)
                    })?;
                    let bytes = bytes.await?;
                    Self::put(&this, &item, bytes, size, place, unfinished, cx).await
                };
                let saved = fetched.await;
                let _ = this.update(cx, |this, cx| this.end(item, saved, cx));
            })
        };
        self.begin(&item, None, unfinished, work, cx);
    }

    /// What was said in a recording as one text, with the summary. The server says what the file is called, so somebody is
    /// asked where to only after its answer. `utc_offset` is for the times in it. Nothing happens if this one is on its way
    /// already.
    pub fn save_texts(
        &mut self,
        of: TextsOf,
        utc_offset: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let item = Item::Texts(of.clone());
        if self.is_on_its_way(&item) {
            return;
        }
        let answer = self.backend.transcript_file(of, utc_offset);
        let choose = self.outside.choose_file.clone();
        let unfinished = Unfinished::default();
        let work = {
            let (item, unfinished) = (item.clone(), unfinished.clone());
            cx.spawn_in(window, async move |this, cx| {
                let fetched = async {
                    let TextFile { name, bytes } = answer.await?;
                    let place = cx.update(|window, cx| choose(&name, window, cx))?;
                    let Some(place) = place.await? else {
                        return Ok(None);
                    };
                    let size = bytes.len() as u64;
                    let (whole, pieces) = FileStream::new(size);
                    whole.try_send(Ok(bytes))?;
                    Self::put(&this, &item, pieces, size, place, unfinished, cx).await
                };
                let saved = fetched.await;
                let _ = this.update(cx, |this, cx| this.end(item, saved, cx));
            })
        };
        // It is too short for anybody to read how much of it is there.
        self.begin(&item, Some(Saving::Writing(0)), unfinished, work, cx);
    }

    /// Also while somebody chooses the place.
    fn is_on_its_way(&self, item: &Item) -> bool {
        let which = item.which();
        let known = self.files.iter().find(|entry| entry.which == which);
        known.is_some_and(|entry| matches!(entry.saving, None | Some(Saving::Writing(_))))
    }

    fn begin(
        &mut self,
        item: &Item,
        saving: Option<Saving>,
        unfinished: Unfinished,
        work: Task<()>,
        cx: &mut Context<Self>,
    ) {
        self.at_the_end_of_the_app.get_or_insert_with(|| {
            cx.on_app_quit(|this, _| {
                this.files.clear();
                async {}
            })
        });
        let which = item.which();
        self.forget(&which);
        self.files.push(Entry {
            which,
            saving,
            unfinished,
            _work: work,
        });
        cx.notify();
    }

    /// Writes it, and says how far that is.
    async fn put(
        this: &WeakEntity<Self>,
        item: &Item,
        bytes: FileStream,
        size: u64,
        place: Place,
        unfinished: Unfinished,
        cx: &mut AsyncApp,
    ) -> anyhow::Result<Option<PathBuf>> {
        let (percent, mut progress) = watch::channel(0);
        let writing = write(bytes, size, place, unfinished, percent);
        let mut writing = cx.background_executor().spawn(writing);
        loop {
            tokio::select! {
                biased;
                written = &mut writing => return written.map(Some),
                Ok(()) = progress.changed() => {
                    let percent = *progress.borrow_and_update();
                    this.update(cx, |this, cx| this.set(item, Saving::Writing(percent), cx))?;
                }
            }
        }
    }

    /// `saved` is None if nobody wants it after all.
    fn end(&mut self, item: Item, saved: anyhow::Result<Option<PathBuf>>, cx: &mut Context<Self>) {
        match saved {
            Ok(None) => {
                self.forget(&item.which());
                cx.notify();
            }
            Ok(Some(place)) => {
                if !self.outside.in_sight {
                    eprintln!("saved: {}", place.display());
                }
                self.set(&item, Saving::Saved, cx);
                cx.emit(SavingEvent::Saved(item));
            }
            Err(error) => {
                let (_, file) = item.which();
                tracing::warn!(%error, file, "not saved");
                self.set(&item, Saving::Failed, cx);
                cx.emit(SavingEvent::Failed(item));
            }
        }
    }

    fn set(&mut self, item: &Item, saving: Saving, cx: &mut Context<Self>) {
        let which = item.which();
        let entry = self.files.iter_mut().find(|entry| entry.which == which);
        if let Some(entry) = entry {
            entry.saving = Some(saving);
            cx.notify();
        }
    }

    /// Takes the unfinished file away.
    pub fn stop(&mut self, of: &FileOf, cx: &mut Context<Self>) {
        self.forget(&file(of));
        cx.notify();
    }

    fn forget(&mut self, which: &Which) {
        self.files.retain(|entry| entry.which != *which);
    }

    /// None if nobody has saved it since the app was started, or has stopped it.
    pub fn of(&self, of: &FileOf) -> Option<Saving> {
        let which = file(of);
        self.files.iter().find(|entry| entry.which == which)?.saving
    }

    /// The same for its texts. Their `Writing` begins with the question to the server, and its number says nothing.
    pub fn of_texts(&self, recording: &RecordingId) -> Option<Saving> {
        let which = (recording.clone(), None);
        self.files.iter().find(|entry| entry.which == which)?.saving
    }

    /// Where the file grows until it is whole. For our tests: macOS lets nobody list the folders that it keeps for this.
    pub fn grows_at(&self, of: &FileOf) -> Option<PathBuf> {
        let which = file(of);
        let entry = self.files.iter().find(|entry| entry.which == which)?;
        match &*entry.unfinished.stage() {
            Stage::At(file) => Some(file.clone()),
            _ => None,
        }
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.unfinished.close();
    }
}

/// Returns where the file is.
async fn write(
    mut bytes: FileStream,
    size: u64,
    place: Place,
    unfinished: Unfinished,
    percent: watch::Sender<u8>,
) -> anyhow::Result<PathBuf> {
    let result = async {
        let mut file = File::create_new(unfinished.open(&place.path)?)?;
        let mut written = 0;
        // It fails if there are not exactly as many as the server lists.
        while let Some(piece) = bytes.next().await {
            let piece = piece?;
            file.write_all(&piece)?;
            written += piece.len() as u64;
            let now = (written as f64 / size as f64 * 100.) as u8;
            percent.send_if_modified(|percent| std::mem::replace(percent, now) != now);
        }
        file.sync_all()?;
        unfinished.finish(&place)
    };
    let result = result.await;
    unfinished.close();
    result
}

/// Where a file is while it is being written. Whoever stops it may be another thread than the one that writes: nothing
/// is made and nothing gets to its place after that.
#[derive(Clone, Default)]
struct Unfinished(Arc<Mutex<Stage>>);

#[derive(Default)]
enum Stage {
    #[default]
    NotBegun,
    /// The unfinished file, alone in its folder.
    At(PathBuf),
    Over,
}

impl Unfinished {
    fn stage(&self) -> std::sync::MutexGuard<'_, Stage> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where to write what will be at `place`.
    fn open(&self, place: &Path) -> anyhow::Result<PathBuf> {
        let name = place.file_name().context("it has no name")?;
        let mut stage = self.stage();
        let Stage::NotBegun = *stage else {
            bail!("stopped before it began");
        };
        let file = folder_beside(place)?.join(name);
        *stage = Stage::At(file.clone());
        Ok(file)
    }

    fn finish(&self, place: &Place) -> anyhow::Result<PathBuf> {
        match &*self.stage() {
            Stage::At(file) => place.take(file).context("put it in its place"),
            _ => bail!("stopped at the last moment"),
        }
    }

    /// Takes away what is still there.
    fn close(&self) {
        let mut stage = self.stage();
        if let Stage::At(file) = &*stage
            && let Some(folder) = file.parent()
            && let Err(error) = fs::remove_dir_all(folder)
        {
            tracing::warn!(%error, "an unfinished file is still there");
        }
        *stage = Stage::Over;
    }
}

/// Where a file goes.
pub struct Place {
    path: PathBuf,
    /// The file that somebody has agreed to lose for it.
    old: Option<Mark>,
}

/// Tells a file from every other one, and from itself after a change.
#[derive(PartialEq, Eq)]
struct Mark {
    disk: u64,
    file: u64,
    changed: (i64, i64),
}

impl Mark {
    /// None if nothing is there.
    fn of(path: &Path) -> Option<Self> {
        let known = fs::symlink_metadata(path).ok()?;
        Some(Self {
            disk: known.dev(),
            file: known.ino(),
            changed: (known.mtime(), known.mtime_nsec()),
        })
    }
}

impl Place {
    /// Somebody has just chosen it. If a file is there, they have agreed to lose that one, and none that comes later.
    pub fn chosen(path: PathBuf) -> Self {
        let old = Mark::of(&path);
        Self { path, old }
    }

    /// Nobody was asked.
    fn given(path: PathBuf) -> Self {
        Self { path, old: None }
    }

    /// Moves a finished file there, or beside whatever has to stay. Returns where it is.
    fn take(&self, file: &Path) -> io::Result<PathBuf> {
        // Two files may be for one place. The second has to see that the first is there.
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        if self.old.is_some() && self.old == Mark::of(&self.path) {
            fs::rename(file, &self.path)?;
            return Ok(self.path.clone());
        }
        let mut number = 1;
        let free = loop {
            let path = numbered(&self.path, number);
            // It is refused if anything has this name, so what the file replaces below is only this empty one.
            match File::create_new(&path) {
                Ok(_) => break path,
                Err(error) if error.kind() == ErrorKind::AlreadyExists => number += 1,
                Err(error) => return Err(error),
            }
        };
        if let Err(error) = fs::rename(file, &free) {
            let _ = fs::remove_file(&free);
            return Err(error);
        }
        Ok(free)
    }
}

/// As macOS names a copy: the second `mixed.wav` is `mixed 2.wav`.
fn numbered(path: &Path, number: u32) -> PathBuf {
    let Some(name) = path.file_stem().filter(|_| number > 1) else {
        return path.to_owned();
    };
    let mut name = name.to_owned();
    name.push(format!(" {number}"));
    if let Some(kind) = path.extension() {
        name.push(".");
        name.push(kind);
    }
    path.with_file_name(name)
}

/// A new folder on the same disk, out of sight.
fn folder_beside(place: &Path) -> anyhow::Result<PathBuf> {
    let folder = place.parent().and_then(NSURL::from_directory_path);
    let made = NSFileManager::defaultManager()
        .URLForDirectory_inDomain_appropriateForURL_create_error(
            NSSearchPathDirectory::ItemReplacementDirectory,
            NSSearchPathDomainMask::UserDomainMask,
            folder.as_deref(),
            true,
        );
    let made = made.map_err(|error| anyhow!("make a folder for it: {error}"))?;
    made.to_file_path().context("the folder has a path")
}

/// The panel of macOS. It begins in the folder of the last time, and asks itself before it replaces a file.
pub fn panel() -> ChooseFile {
    let last = Rc::new(RefCell::new(None));
    Rc::new(move |name: &str, _: &mut Window, cx: &mut App| {
        let Some(name) = last_part(name) else {
            return Task::ready(Err(no_name(name)));
        };
        let folder = last.borrow().clone().unwrap_or_else(downloads);
        let chosen = cx.prompt_for_new_path(&folder, Some(name));
        let last = last.clone();
        cx.spawn(async move |_| {
            let place = chosen.await??;
            if let Some(folder) = place.as_deref().and_then(Path::parent) {
                *last.borrow_mut() = Some(folder.to_owned());
            }
            Ok(place.map(Place::chosen))
        })
    })
}

fn downloads() -> PathBuf {
    let folders = NSFileManager::defaultManager().URLsForDirectory_inDomains(
        NSSearchPathDirectory::DownloadsDirectory,
        NSSearchPathDomainMask::UserDomainMask,
    );
    let folder = folders.firstObject();
    folder
        .and_then(|folder| folder.to_file_path())
        .unwrap_or_default()
}

/// Always into this folder, without asking anybody. Nothing that is there is replaced.
pub fn into(folder: PathBuf) -> ChooseFile {
    Rc::new(move |name: &str, _: &mut Window, _: &mut App| {
        let place = place_in(&folder, name).ok_or_else(|| no_name(name));
        Task::ready(place.map(|path| Some(Place::given(path))))
    })
}

pub fn nowhere() -> ChooseFile {
    Rc::new(|_, _, _| Task::ready(Err(anyhow!("--save-to does not say where to"))))
}

fn no_name(name: &str) -> anyhow::Error {
    anyhow!("{name:?} is not the name of a file")
}

fn place_in(folder: &Path, name: &str) -> Option<PathBuf> {
    Some(folder.join(last_part(name)?))
}

/// The name comes from the server. Only its last part counts, so that nothing gets out of the folder.
fn last_part(name: &str) -> Option<&str> {
    Path::new(name).file_name()?.to_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_never_leads_out_of_the_folder() {
        let place = |name| place_in(Path::new("/folder"), name);
        for name in ["mixed.wav", "a/mixed.wav", "../mixed.wav", "/mixed.wav"] {
            assert_eq!(place(name), Some("/folder/mixed.wav".into()), "{name:?}");
        }
        for name in ["", ".", "..", "/", "a/.."] {
            assert_eq!(place(name), None, "{name:?}");
        }
    }

    /// Each was told that it may replace the old one.
    #[test]
    fn files_that_are_done_at_the_same_moment_are_all_kept() {
        let folder = std::env::temp_dir().join(format!("clowdermeet-race-{}", std::process::id()));
        for _ in 0..50 {
            fs::create_dir_all(&folder).unwrap();
            let path = folder.join("mixed.wav");
            fs::write(&path, "old").unwrap();
            let files = ["1", "2", "3", "4", "5", "6"].map(|contents| {
                let file = folder.join(contents);
                fs::write(&file, contents).unwrap();
                (Place::chosen(path.clone()), file)
            });
            let mut kept = std::thread::scope(|scope| {
                let taking = files.each_ref();
                let taking = taking.map(|(place, file)| scope.spawn(|| place.take(file).unwrap()));
                taking.map(|taken| fs::read_to_string(taken.join().unwrap()).unwrap())
            });
            kept.sort();
            assert_eq!(kept, ["1", "2", "3", "4", "5", "6"]);
            assert_eq!(fs::read_to_string(&path).unwrap().len(), 1);
            fs::remove_dir_all(&folder).unwrap();
        }
    }

    #[test]
    fn a_number_stands_before_the_kind_of_the_file() {
        for (name, second) in [
            ("mixed.wav", "mixed 2.wav"),
            ("参加者A.b.wav", "参加者A.b 2.wav"),
            ("no kind", "no kind 2"),
            (".hidden", ".hidden 2"),
        ] {
            let place = Path::new("/a.folder").join(name);
            assert_eq!(numbered(&place, 1), place);
            assert_eq!(numbered(&place, 2), Path::new("/a.folder").join(second));
        }
    }
}

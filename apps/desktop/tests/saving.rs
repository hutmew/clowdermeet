//! Saving the files of recordings: what is on the disk at each moment, and what the app says about it.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::backend::{FileOf, TextsOf};
use clowdermeet_desktop::saving::{self, Item, Saving, SavingEvent, Savings};
use clowdermeet_desktop::ui::outside::{ChooseFile, Outside};
use clowdermeet_protocol::{RecordingFile, RecordingId, Role, UnixMillis};
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use support::fake::transcripts::services;
use support::fake::{FakeServer, Question, recorded, room};
use support::mac::Mac;

mod support;

/// A folder of the test, and the app that saves into it.
struct Stage<'a> {
    server: Rc<FakeServer>,
    mac: Mac,
    folder: PathBuf,
    savings: Entity<Savings>,
    events: Rc<RefCell<Vec<SavingEvent>>>,
    window: &'a mut VisualTestContext,
}

impl<'a> Stage<'a> {
    fn new(cx: &'a mut TestAppContext) -> Self {
        Self::with(cx, None)
    }

    /// With this way to choose a place, or the one of `Mac`.
    fn with(cx: &'a mut TestAppContext, choose_file: Option<ChooseFile>) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let folder = format!("clowdermeet-saving-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        fs::create_dir_all(&folder).unwrap();

        let server = FakeServer::new(Role::Host);
        // The names of the files are different in each test, so that nobody finds those of another one.
        let id = format!("{}-{number}", std::process::id());
        server
            .recordings
            .borrow_mut()
            .push(recorded(&id, UnixMillis(0)));
        let mac = Mac::with_login(cx);
        let outside = Outside {
            choose_file: choose_file.unwrap_or_else(|| mac.outside.choose_file.clone()),
            ..mac.outside.clone()
        };
        let savings = cx.new(|_| Savings::new(server.clone(), outside));
        let events = Rc::new(RefCell::new(Vec::new()));
        cx.update(|cx| {
            let events = events.clone();
            let told =
                move |_, event: &SavingEvent, _: &mut _| events.borrow_mut().push(event.clone());
            cx.subscribe(&savings, told).detach();
        });
        Self {
            server,
            mac,
            folder,
            savings,
            events,
            window: cx.add_empty_window(),
        }
    }

    /// One of the files of the recording, with these contents.
    fn file(&self, number: usize, contents: &[u8]) -> (FileOf, RecordingFile) {
        let recording = &mut self.server.recordings.borrow_mut()[0];
        let file = &mut recording.files[number];
        file.size_bytes = contents.len() as u64;
        let known = &self.server.contents;
        known
            .borrow_mut()
            .insert(file.name.clone(), contents.into());
        let of = FileOf {
            recording: recording.id.clone(),
            name: file.name.clone(),
            session: None,
        };
        (of, file.clone())
    }

    fn save(&mut self, (of, file): &(FileOf, RecordingFile)) {
        let (savings, of) = (self.savings.clone(), of.clone());
        self.window.update(|window, cx| {
            savings.update(cx, |savings, cx| savings.save(of, file, window, cx));
        });
        self.window.run_until_parked();
    }

    /// Chooses a place first.
    fn save_at(&mut self, place: &Path, file: &(FileOf, RecordingFile)) {
        *self.mac.place.borrow_mut() = Some(place.to_owned());
        self.save(file);
    }

    /// Of the recording, which has a transcript by then.
    fn texts(&self) -> TextsOf {
        let recording = self.server.recordings.borrow()[0].id.clone();
        self.server.set_text_services(Some(services()));
        self.server.has_transcript(&recording.0);
        TextsOf {
            room: room(),
            recording,
            session: None,
        }
    }

    /// For somebody in Tokyo.
    fn save_texts(&mut self, of: &TextsOf) {
        let (savings, of) = (self.savings.clone(), of.clone());
        self.window.update(|window, cx| {
            savings.update(cx, |savings, cx| savings.save_texts(of, 540, window, cx));
        });
        self.window.run_until_parked();
    }

    fn of_texts(&mut self, of: &TextsOf) -> Option<Saving> {
        self.window
            .update(|_, cx| self.savings.read(cx).of_texts(&of.recording))
    }

    fn stop(&mut self, of: &FileOf) {
        let savings = self.savings.clone();
        self.window
            .update(|_, cx| savings.update(cx, |savings, cx| savings.stop(of, cx)));
        self.window.run_until_parked();
    }

    fn of(&mut self, of: &FileOf) -> Option<Saving> {
        self.window.update(|_, cx| self.savings.read(cx).of(of))
    }

    /// The file while it is not whole. It is alone in its folder.
    fn grows_at(&mut self, of: &FileOf) -> PathBuf {
        let file = self
            .window
            .update(|_, cx| self.savings.read(cx).grows_at(of));
        let file = file.expect("it is being written");
        assert!(file.exists());
        assert!(!file.starts_with(&self.folder));
        file
    }

    /// The rest of the answer that stands still at this place of the list.
    fn send(&mut self, number: usize, bytes: &[u8]) {
        let sent = self.server.standing_still.borrow()[number].try_send(Ok(bytes.into()));
        sent.expect("somebody takes it");
        self.window.run_until_parked();
    }

    fn in_folder(&self) -> Vec<String> {
        let names = fs::read_dir(&self.folder).unwrap();
        let names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }
}

impl Drop for Stage<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[gpui_kit::test]
fn a_file_is_saved_as_it_is(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let file = stage.file(1, b"all of it");
    let place = stage.folder.join("chosen.wav");
    stage.save_at(&place, &file);
    let (of, _) = file;
    assert_eq!(fs::read(&place).unwrap(), b"all of it");
    assert_eq!(stage.in_folder(), ["chosen.wav"]);
    assert_eq!(*stage.mac.suggested.borrow(), [&*of.name]);
    assert_eq!(stage.of(&of), Some(Saving::Saved));
    assert_eq!(*stage.server.asked_for.borrow(), [(of.clone(), 0..9)]);
    let saved = SavingEvent::Saved(Item::File(of));
    assert_eq!(*stage.events.borrow(), [saved]);
}

#[gpui_kit::test]
fn an_empty_file_is_a_file_too(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let file = stage.file(1, b"");
    let place = stage.folder.join("empty.wav");
    stage.save_at(&place, &file);
    assert_eq!(fs::read(&place).unwrap(), b"");
    assert_eq!(stage.of(&file.0), Some(Saving::Saved));
}

#[gpui_kit::test]
fn until_the_last_byte_the_file_is_elsewhere(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let file = stage.file(1, &[7; 1_000]);
    let of = &file.0;
    let place = stage.folder.join(&of.name);
    fs::write(&place, b"what was there").unwrap();
    stage.server.stands_still_after.set(Some(250));
    stage.save_at(&place, &file);
    assert_eq!(stage.of(of), Some(Saving::Writing(25)));
    assert_eq!(fs::read(&place).unwrap(), b"what was there");
    let growing = stage.grows_at(of);
    assert_eq!(fs::read(&growing).unwrap(), [7; 250]);

    stage.send(0, &[7; 749]);
    assert_eq!(stage.of(of), Some(Saving::Writing(99)));
    assert_eq!(fs::read(&place).unwrap(), b"what was there");
    // Whoever asks for it once more meanwhile gets it once.
    stage.save(&file);
    assert_eq!(stage.mac.suggested.borrow().len(), 1);
    assert_eq!(stage.events.borrow().len(), 0);

    stage.send(0, &[7; 1]);
    assert_eq!(stage.of(of), Some(Saving::Saved));
    assert_eq!(fs::read(&place).unwrap(), [7; 1_000]);
    assert_eq!(stage.in_folder(), [&*of.name]);
    assert!(!growing.parent().unwrap().exists());
}

#[gpui_kit::test]
fn a_file_that_breaks_off_leaves_nothing_behind(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let file = stage.file(1, &[7; 1_000]);
    let of = &file.0;
    let place = stage.folder.join(&of.name);
    fs::write(&place, b"what was there").unwrap();
    stage.server.stands_still_after.set(Some(999));
    stage.save_at(&place, &file);
    let growing = stage.grows_at(of);
    // The connection is gone.
    stage.server.standing_still.borrow_mut().clear();
    stage.window.run_until_parked();
    assert_eq!(stage.of(of), Some(Saving::Failed));
    let failed = SavingEvent::Failed(Item::File(of.clone()));
    assert_eq!(*stage.events.borrow(), [failed]);
    assert_eq!(fs::read(&place).unwrap(), b"what was there");
    assert_eq!(stage.in_folder().len(), 1);
    assert!(!growing.parent().unwrap().exists());

    // The next time it works.
    stage.server.stands_still_after.set(None);
    stage.save(&file);
    assert_eq!(stage.of(of), Some(Saving::Saved));
    assert_eq!(fs::read(&place).unwrap(), [7; 1_000]);
}

#[gpui_kit::test]
fn a_file_of_another_length_than_in_the_list_is_not_saved(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let (of, mut file) = stage.file(1, &[7; 1_000]);
    file.size_bytes = 1_001;
    let place = stage.folder.join(&of.name);
    let file = (of, file);
    stage.save_at(&place, &file);
    assert_eq!(stage.of(&file.0), Some(Saving::Failed));
    assert_eq!(stage.in_folder().len(), 0);
}

#[gpui_kit::test]
fn whoever_may_not_have_it_gets_nothing(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let file = stage.file(1, &[7; 1_000]);
    stage.server.is_logged_in.set(false);
    let place = stage.folder.join(&file.0.name);
    stage.save_at(&place, &file);
    assert_eq!(stage.of(&file.0), Some(Saving::Failed));
    assert_eq!(stage.in_folder().len(), 0);
}

#[gpui_kit::test]
fn two_files_are_saved_at_the_same_time(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let (first, second) = (stage.file(1, &[1; 100]), stage.file(2, &[2; 100]));
    // Both get the same name, in two folders.
    let places = ["a", "b"].map(|folder| stage.folder.join(folder).join("same.wav"));
    for place in &places {
        fs::create_dir(place.parent().unwrap()).unwrap();
    }
    stage.server.stands_still_after.set(Some(10));
    stage.save_at(&places[0], &first);
    stage.save_at(&places[1], &second);
    assert_eq!(stage.of(&first.0), Some(Saving::Writing(10)));
    assert_eq!(stage.of(&second.0), Some(Saving::Writing(10)));
    stage.send(1, &[2; 90]);
    assert_eq!(stage.of(&first.0), Some(Saving::Writing(10)));
    assert_eq!(stage.of(&second.0), Some(Saving::Saved));
    stage.send(0, &[1; 90]);
    assert_eq!(fs::read(&places[0]).unwrap(), [1; 100]);
    assert_eq!(fs::read(&places[1]).unwrap(), [2; 100]);
}

/// Nobody was asked about the other one, because it was not there yet.
#[gpui_kit::test]
fn two_files_for_the_same_place_are_both_kept(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let (first, second) = (stage.file(1, &[1; 100]), stage.file(2, &[2; 100]));
    let place = stage.folder.join("mixed.wav");
    stage.server.stands_still_after.set(Some(10));
    stage.save_at(&place, &first);
    stage.save_at(&place, &second);
    stage.send(1, &[2; 90]);
    assert_eq!(stage.in_folder(), ["mixed.wav"]);
    stage.send(0, &[1; 90]);
    for (of, _) in [&first, &second] {
        assert_eq!(stage.of(of), Some(Saving::Saved));
    }
    assert_eq!(stage.in_folder(), ["mixed 2.wav", "mixed.wav"]);
    assert_eq!(fs::read(&place).unwrap(), [2; 100]);
    let other = stage.folder.join("mixed 2.wav");
    assert_eq!(fs::read(other).unwrap(), [1; 100]);
}

/// Twice somebody has agreed to lose the same old file. That says nothing about the first of the new ones.
#[gpui_kit::test]
fn an_old_file_is_replaced_once(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let (first, second) = (stage.file(1, &[1; 100]), stage.file(2, &[2; 100]));
    let place = stage.folder.join("mixed.wav");
    fs::write(&place, b"what was there").unwrap();
    stage.server.stands_still_after.set(Some(10));
    stage.save_at(&place, &first);
    stage.save_at(&place, &second);
    stage.send(0, &[1; 90]);
    assert_eq!(stage.in_folder(), ["mixed.wav"]);
    stage.send(1, &[2; 90]);
    assert_eq!(stage.in_folder(), ["mixed 2.wav", "mixed.wav"]);
    assert_eq!(fs::read(&place).unwrap(), [1; 100]);
    let other = stage.folder.join("mixed 2.wav");
    assert_eq!(fs::read(other).unwrap(), [2; 100]);
}

#[gpui_kit::test]
fn what_another_program_writes_meanwhile_stays(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let file = stage.file(1, &[1; 100]);
    stage.server.stands_still_after.set(Some(10));
    for (at, name) in ["new", "changed"].into_iter().enumerate() {
        let place = stage.folder.join(name);
        if name == "changed" {
            fs::write(&place, b"what was there").unwrap();
        }
        stage.save_at(&place, &file);
        fs::write(&place, b"of another program").unwrap();
        stage.send(at, &[1; 90]);
        assert_eq!(stage.of(&file.0), Some(Saving::Saved));
        assert_eq!(fs::read(&place).unwrap(), b"of another program");
        let other = stage.folder.join(format!("{name} 2"));
        assert_eq!(fs::read(other).unwrap(), [1; 100]);
    }
    assert_eq!(stage.in_folder().len(), 4);
}

/// As with `--save-to`. Every recording has files of the same names.
#[gpui_kit::test]
fn where_nobody_is_asked_nothing_is_replaced(cx: &mut TestAppContext) {
    let folder = std::env::temp_dir().join(format!("clowdermeet-again-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let mut stage = Stage::with(cx, Some(saving::into(folder.clone())));
    for contents in 1..=3 {
        let (of, file) = stage.file(1, &[contents; 100]);
        let name = "mixed.wav".into();
        stage.save(&(of.clone(), RecordingFile { name, ..file }));
        assert_eq!(stage.of(&of), Some(Saving::Saved));
    }
    for (name, contents) in [("mixed.wav", 1), ("mixed 2.wav", 2), ("mixed 3.wav", 3)] {
        assert_eq!(fs::read(folder.join(name)).unwrap(), [contents; 100]);
    }
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
    fs::remove_dir_all(folder).unwrap();
}

#[gpui_kit::test]
fn stopping_takes_the_unfinished_file_away(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let file = stage.file(1, &[7; 1_000]);
    let of = &file.0;
    let place = stage.folder.join(&of.name);
    stage.server.stands_still_after.set(Some(250));
    stage.save_at(&place, &file);
    let growing = stage.grows_at(of);
    stage.stop(of);
    assert!(!growing.parent().unwrap().exists());
    assert_eq!(stage.of(of), None);
    assert!(stage.server.standing_still.borrow()[0].is_closed());
    assert_eq!(stage.in_folder().len(), 0);
    assert_eq!(stage.events.borrow().len(), 0);

    stage.server.stands_still_after.set(None);
    stage.save(&file);
    assert_eq!(stage.of(of), Some(Saving::Saved));
}

#[gpui_kit::test]
fn quitting_the_app_takes_the_unfinished_file_away(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let file = stage.file(1, &[7; 1_000]);
    let place = stage.folder.join(&file.0.name);
    stage.server.stands_still_after.set(Some(250));
    stage.save_at(&place, &file);
    let growing = stage.grows_at(&file.0);
    // The app still holds everything while it quits.
    TestAppContext::update(stage.window, |cx| cx.shutdown());
    assert!(!growing.parent().unwrap().exists());
    assert_eq!(stage.in_folder().len(), 0);
}

#[gpui_kit::test]
fn whoever_does_not_want_it_after_all_asks_for_nothing(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let file = stage.file(1, &[7; 1_000]);
    stage.save(&file);
    assert_eq!(stage.mac.suggested.borrow().len(), 1);
    assert_eq!(stage.of(&file.0), None);
    assert_eq!(stage.server.times(Question::File), 0);
    assert_eq!(stage.events.borrow().len(), 0);
}

/// As with `--save-to`. The server decides about the name, so it may be anything.
#[gpui_kit::test]
fn a_name_does_not_lead_out_of_the_chosen_folder(cx: &mut TestAppContext) {
    let folder = std::env::temp_dir().join(format!("clowdermeet-into-{}", std::process::id()));
    fs::create_dir_all(folder.join("inside")).unwrap();
    let mut stage = Stage::with(cx, Some(saving::into(folder.join("inside"))));
    let (of, file) = stage.file(1, b"all of it");
    for (name, is_name) in [
        ("../outside.wav", true),
        ("/a/b/absolute.wav", true),
        ("", false),
        (".", false),
        ("..", false),
        ("a/..", false),
    ] {
        let file = RecordingFile {
            name: name.into(),
            ..file.clone()
        };
        stage.save(&(of.clone(), file));
        let expected = if is_name {
            Saving::Saved
        } else {
            Saving::Failed
        };
        assert_eq!(stage.of(&of), Some(expected), "{name:?}");
    }
    let names = |folder: &Path| {
        let names = fs::read_dir(folder).unwrap();
        let names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    };
    assert_eq!(names(&folder), ["inside"]);
    assert_eq!(
        names(&folder.join("inside")),
        ["absolute.wav", "outside.wav"]
    );
    fs::remove_dir_all(folder).unwrap();
}

#[gpui_kit::test]
fn the_panel_begins_in_downloads_and_then_in_the_last_folder(cx: &mut TestAppContext) {
    let mut stage = Stage::with(cx, Some(saving::panel()));
    let file = stage.file(1, b"all of it");
    let begins_in = Rc::new(RefCell::new(PathBuf::new()));
    let answer = |stage: &mut Stage<'_>, place: Option<PathBuf>| {
        stage.save(&file);
        assert!(stage.window.did_prompt_for_new_path());
        // Nothing is said about the file until somebody has chosen.
        assert_eq!(stage.of(&file.0), None);
        let begins_in = begins_in.clone();
        stage.window.simulate_new_path_selection(|folder| {
            *begins_in.borrow_mut() = folder.to_owned();
            place
        });
        stage.window.run_until_parked();
    };
    answer(&mut stage, None);
    assert!(begins_in.borrow().ends_with("Downloads"), "{begins_in:?}");
    assert_eq!(stage.of(&file.0), None);
    let place = stage.folder.join("first.wav");
    answer(&mut stage, Some(place));
    assert!(begins_in.borrow().ends_with("Downloads"));
    assert_eq!(stage.of(&file.0), Some(Saving::Saved));
    let place = stage.folder.join("second.wav");
    answer(&mut stage, Some(place));
    assert_eq!(*begins_in.borrow(), stage.folder);
    assert_eq!(stage.in_folder(), ["first.wav", "second.wav"]);

    let (of, file) = file.clone();
    let nameless = (
        of,
        RecordingFile {
            name: "..".into(),
            ..file
        },
    );
    stage.save(&nameless);
    assert!(!stage.window.did_prompt_for_new_path());
    assert_eq!(stage.of(&nameless.0), Some(Saving::Failed));
}

#[gpui_kit::test]
fn without_a_panel_and_without_a_folder_it_fails(cx: &mut TestAppContext) {
    let mut stage = Stage::with(cx, Some(saving::nowhere()));
    let file = stage.file(1, b"all of it");
    stage.save(&file);
    assert_eq!(stage.of(&file.0), Some(Saving::Failed));
    assert_eq!(stage.server.times(Question::File), 0);
}
/// With the sign at its beginning by which other programs see that it is UTF-8.
#[gpui_kit::test]
fn a_text_is_saved_as_the_server_writes_it(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let (texts, (sound, _)) = (stage.texts(), stage.file(1, b"all of it"));
    let place = stage.folder.join("chosen.txt");
    *stage.mac.place.borrow_mut() = Some(place.clone());
    stage.save_texts(&texts);
    let saved = fs::read_to_string(&place).unwrap();
    assert!(
        saved.starts_with("\u{feff}定例ミーティング\nこんばんは。") && saved.ends_with('\n'),
        "{saved}"
    );
    let name = format!("transcript-{}.txt", texts.recording);
    assert_eq!(*stage.mac.suggested.borrow(), [name]);
    assert_eq!(*stage.server.offsets.borrow(), [540]);
    assert_eq!(stage.of_texts(&texts), Some(Saving::Saved));
    assert_eq!(stage.of(&sound), None);
    let saved = SavingEvent::Saved(Item::Texts(texts));
    assert_eq!(*stage.events.borrow(), [saved]);
}

/// The name comes with the answer, so nobody is asked where to before that.
#[gpui_kit::test]
fn a_text_is_asked_for_once(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let texts = stage.texts();
    stage.server.never_answers(Question::TranscriptFile);
    stage.save_texts(&texts);
    stage.save_texts(&texts);
    assert_eq!(stage.server.times(Question::TranscriptFile), 1);
    assert_eq!(stage.of_texts(&texts), Some(Saving::Writing(0)));
    assert_eq!(stage.mac.suggested.borrow().len(), 0);
}

#[gpui_kit::test]
fn whoever_does_not_want_the_text_after_all_gets_none(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let texts = stage.texts();
    stage.save_texts(&texts);
    assert_eq!(stage.mac.suggested.borrow().len(), 1);
    assert_eq!(stage.of_texts(&texts), None);
    assert_eq!(stage.events.borrow().len(), 0);
}

#[gpui_kit::test]
fn a_text_that_does_not_come_can_be_saved_later(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let texts = stage.texts();
    *stage.mac.place.borrow_mut() = Some(stage.folder.join("chosen.txt"));
    let gone = Failure::Unreachable;
    stage.server.fails(Question::TranscriptFile, gone);
    stage.save_texts(&texts);
    assert_eq!(stage.of_texts(&texts), Some(Saving::Failed));
    let failed = SavingEvent::Failed(Item::Texts(texts.clone()));
    assert_eq!(*stage.events.borrow(), [failed]);
    // Nobody chooses a place for nothing.
    assert_eq!(stage.mac.suggested.borrow().len(), 0);
    assert_eq!(stage.in_folder().len(), 0);

    stage.server.answers_again(Question::TranscriptFile);
    stage.save_texts(&texts);
    assert_eq!(stage.of_texts(&texts), Some(Saving::Saved));
    assert_eq!(stage.in_folder(), ["chosen.txt"]);
}

#[gpui_kit::test]
fn whoever_may_not_read_it_gets_no_text(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx);
    let texts = stage.texts();
    *stage.mac.place.borrow_mut() = Some(stage.folder.join("chosen.txt"));
    stage.server.is_logged_in.set(false);
    stage.save_texts(&texts);
    assert_eq!(stage.of_texts(&texts), Some(Saving::Failed));
    assert_eq!(stage.mac.suggested.borrow().len(), 0);
    assert_eq!(stage.in_folder().len(), 0);
}

/// As with `--save-to`. The server decides about this name too.
#[gpui_kit::test]
fn the_name_of_a_text_does_not_lead_out_of_the_chosen_folder(cx: &mut TestAppContext) {
    let folder = std::env::temp_dir().join(format!("clowdermeet-texts-{}", std::process::id()));
    fs::create_dir_all(folder.join("inside")).unwrap();
    let mut stage = Stage::with(cx, Some(saving::into(folder.join("inside"))));
    // The name is `transcript-` with this and `.txt`.
    stage.server.recordings.borrow_mut()[0].id = RecordingId("/../../outside".into());
    let texts = stage.texts();
    stage.save_texts(&texts);
    assert_eq!(stage.of_texts(&texts), Some(Saving::Saved));
    assert!(folder.join("inside/outside.txt").exists());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    fs::remove_dir_all(folder).unwrap();
}

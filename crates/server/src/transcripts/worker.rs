//! Makes the transcripts and the summaries that people have asked for. With a setting for the whole server that is one of
//! each at a time. Where every host has their own it is one of each for a host, so that nobody waits for a service with
//! which somebody else has trouble, and `LANES` at most.
//!
//! What is to be done stands in the database and nowhere else, so a server that starts again goes on where it was. Only
//! the parcels that were under way are sent again.
//!
//! - **Only the service that was asked for gets anything** (`Worker::speech_for`, `Worker::summarizer_for`). It is looked up
//!   there for each request, and nowhere else. So work that has begun goes on when the setting changes as long as it is
//!   the same service, with the key of that moment, and otherwise ends before the next request.
//! - **All waiting is here.** A service gets one request and says how it ended. What follows from that is in `parcel` and
//!   `summary`.
//! - **Each request is counted before it is sent,** against the limit of the day, if the whole server pays for it.
//! - Each parcel, each plan and each summary runs in a task of its own. A crash in one ends its transcript or its summary,
//!   and the worker goes on with the next.
//! - Whoever stops or deletes something waits for nothing. What is under way then goes on behind the back of the worker
//!   until its answer is there, because it is paid for, and because a speech service has to be told to delete it.
//!
//! Nothing that a service has said in words gets into the log, and no name, title or term.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use clowdermeet_protocol::{AccountId, RecordingFile, TextFailure};
use clowdermeet_recorder::{AudioFile, read_manifest};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio::task::{Id, JoinSet, spawn_blocking};
use tokio::time::{Instant, sleep, sleep_until, timeout};
use tracing::{error, info, warn};

use super::asking::ServiceFailure;
use super::cutting::{Piece, place, plan, sound_of};
use super::lines::lines;
use super::sources::{Chosen, Owner, Sources};
use super::speech::Speech;
use super::summary::{
    Answered, MAX_INPUT_TOKENS, MAX_TOKENS, Summarizer, SummaryFailure, TOKEN_OUT, Talk, checked,
};
use super::{Kind, TextTiming, Today};
use crate::Config;
use crate::http::is_away;
use crate::store::transcripts::{
    Busy, Completed, Day, Host, Lost, OpenParcel, Person, Request, SummaryJob, TranscriptJob,
    Voice, people_of,
};
use crate::store::{Store, TextView};

/// A service may ask for a longer wait than ours, but nobody looks at a percentage that stands still for longer.
const LONGEST_WAIT: Duration = Duration::from_secs(10 * 60);
/// So many refused parcels and none that was written: then it is not the parcels, it is what we send.
const REFUSED: usize = 3;
/// A service only has to delete something, so it gets less time than for an answer.
const FORGETTING: Duration = Duration::from_secs(30);
/// So many texts in a row that it has not deleted: then it is not the texts, and the rest waits for the next time.
const NOT_FORGOTTEN: usize = 3;
/// So many hosts have something made at the same moment, of each kind. It takes memory for the audio.
const LANES: usize = 4;

pub struct Worker {
    store: Store,
    sources: Arc<Sources>,
    recordings_dir: PathBuf,
    timing: TextTiming,
    /// Told whenever somebody has ordered, stopped or deleted something.
    changes: watch::Sender<()>,
    /// So many parcels a speech service may have at the same moment from one key. Those of a transcript that somebody
    /// has deleted count until they are answered.
    at_once: Mutex<HashMap<(Owner, &'static str), Arc<Semaphore>>>,
}

/// Why something ends that was to be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Failed(TextFailure),
    /// Somebody has stopped or deleted it.
    Unwanted,
}

/// What became of one request for a parcel.
enum Answer {
    Written,
    /// It is a hole now.
    Lost(Lost),
    /// Again, not before this time.
    Later(Instant, Try),
}

/// A parcel, and how often it was sent before.
struct Try {
    parcel: OpenParcel,
    before: usize,
}

/// What is being made at this moment, one for each task.
struct Running<T> {
    tasks: JoinSet<T>,
    jobs: HashMap<Id, (String, Host)>,
}

impl<T: 'static> Running<T> {
    fn new() -> Self {
        Self {
            tasks: JoinSet::new(),
            jobs: HashMap::new(),
        }
    }

    fn busy(&self) -> Busy {
        let (transcripts, hosts): (Vec<_>, Vec<_>) = self.jobs.values().cloned().unzip();
        let hosts = hosts.into_iter().flatten().map(|host| host.0);
        Busy {
            transcripts,
            hosts: hosts.collect(),
        }
    }

    /// Of the next one that ends. Waits for ever if there is none.
    async fn next(&mut self) -> Option<T> {
        match self.tasks.join_next_with_id().await {
            Some(Ok((id, ended))) => {
                self.jobs.remove(&id);
                Some(ended)
            }
            Some(Err(error)) => {
                self.jobs.remove(&error.id());
                None
            }
            None => std::future::pending().await,
        }
    }
}

/// A summary that is there, for the log.
struct Made {
    model: String,
    /// Of all requests for it.
    units: u64,
}

impl Worker {
    pub fn new(config: &Config, store: Store, sources: Arc<Sources>) -> Arc<Self> {
        Arc::new(Self {
            store,
            sources,
            recordings_dir: config.recordings_dir.clone(),
            timing: config.timing.texts,
            changes: watch::Sender::new(()),
            at_once: Mutex::default(),
        })
    }

    /// Goes on until it is aborted, and waits for no service then. It takes up first what an earlier run of this program
    /// has left.
    pub async fn run(self: Arc<Self>) {
        tokio::join!(self.transcripts(), self.summaries());
    }

    /// Somebody has ordered, stopped or deleted something.
    pub fn look(&self) {
        self.changes.send_replace(());
    }

    /// The one that was asked for, if it is still the one of this moment for this host. People were told about that one
    /// and no other, so nobody else gets anything.
    async fn speech_for(&self, job: &TranscriptJob) -> Result<(Arc<dyn Speech>, Chosen), End> {
        let chosen = self.chosen_for(&job.host).await?;
        match &chosen.speech {
            Some(speech) if speech.id() == job.speech => Ok((speech.clone(), chosen)),
            Some(_) => Err(End::Failed(TextFailure::ServiceChanged)),
            None => Err(End::Failed(TextFailure::NoService)),
        }
    }

    /// The same for a summary.
    async fn summarizer_for(&self, job: &SummaryJob) -> Result<(Arc<dyn Summarizer>, Chosen), End> {
        let chosen = self.chosen_for(&job.host).await?;
        match &chosen.summarizer {
            Some(summarizer) if summarizer.id() == job.service => Ok((summarizer.clone(), chosen)),
            Some(_) => Err(End::Failed(TextFailure::ServiceChanged)),
            None => Err(End::Failed(TextFailure::NoService)),
        }
    }

    async fn chosen_for(&self, host: &Host) -> Result<Chosen, End> {
        match host {
            Some(host) => self.ask(|| self.sources.of_host(host)).await,
            None => self.ask(|| self.sources.of_server()).await,
        }
    }

    /// The places that this key has at this service.
    fn places(&self, speech: &dyn Speech, chosen: &Chosen) -> Arc<Semaphore> {
        let mut places = (self.at_once.lock()).expect("nothing panics while holding the places");
        // Those that nobody holds are all free, and would be made anew as they are.
        places.retain(|_, places| Arc::strong_count(places) > 1);
        let of_this = (chosen.speech_owner.clone(), speech.id());
        let places = places.entry(of_this);
        places
            .or_insert_with(|| Arc::new(Semaphore::new(speech.at_once().max(1))))
            .clone()
    }

    /// Whether there is room for one more besides these.
    async fn has_room<T: 'static>(&self, kind: Kind, running: &Running<T>) -> Result<bool, End> {
        Ok(match running.jobs.len() {
            0 => true,
            LANES.. => false,
            _ => !self.ask(|| self.sources.is_shared(kind)).await?,
        })
    }

    /// Asks the database until it answers. While it is away the work waits for it. Whatever else is wrong ends the work,
    /// so that it does not stop all the others.
    async fn ask<T, F>(&self, mut question: impl FnMut() -> F) -> Result<T, End>
    where
        F: Future<Output = sqlx::Result<T>>,
    {
        let mut waits = self.timing.again.into_iter();
        loop {
            match question().await {
                Ok(answer) => return Ok(answer),
                Err(error) if is_away(&error) => {
                    warn!(%error, "the database does not answer, so the texts wait for it");
                    sleep(waits.next().unwrap_or(self.longest_wait())).await;
                }
                Err(error) => {
                    error!(%error, "the database refuses something about a text");
                    return Err(End::Failed(TextFailure::Internal));
                }
            }
        }
    }

    fn longest_wait(&self) -> Duration {
        self.timing.again[self.timing.again.len() - 1]
    }

    /// Writes down that something has failed. If not even that works, the same work is there again at once, so it waits.
    async fn note<F>(&self, fail: impl FnMut() -> F)
    where
        F: Future<Output = sqlx::Result<()>>,
    {
        if self.ask(fail).await.is_err() {
            sleep(self.longest_wait()).await;
        }
    }
}

/// How long to wait before a request is sent again that was sent `before` times without success before this one. A service
/// that says how long it takes is believed if it is longer. None after the last try.
fn next_wait(timing: &TextTiming, before: usize, after: Option<Duration>) -> Option<Duration> {
    let ours = *timing.again.get(before)?;
    Some(ours.max(after.unwrap_or_default().min(LONGEST_WAIT)))
}

/// Whether nobody pays for a request that has ended so. After a silence or an error in the service nobody knows.
fn was_free(failure: &ServiceFailure) -> bool {
    match failure {
        ServiceFailure::Refused(_) | ServiceFailure::Limit(_) | ServiceFailure::Busy { .. } => true,
        ServiceFailure::Enough { is_free, .. } => *is_free,
        ServiceFailure::Later { .. } | ServiceFailure::Never(_) => false,
    }
}

const SILENCE: ServiceFailure = ServiceFailure::Later {
    said: String::new(),
    after: None,
    timed_out: true,
};

/// The answers to these requests are still needed, but not by whoever has sent them.
fn leave(mut requests: JoinSet<impl Send + 'static>, left: &mut JoinSet<()>) {
    left.spawn(async move { while requests.join_next().await.is_some() {} });
}

/// In a task of its own, which ends when nobody waits for it. A crash in there is `internal`.
async fn apart<T: Send + 'static>(
    work: impl Future<Output = Result<T, End>> + Send + 'static,
) -> Result<T, End> {
    let mut task = JoinSet::new();
    task.spawn(work);
    let ended = task.join_next().await.expect("there is one");
    // The panic hook has said where it was. The message could have a word in it.
    ended.unwrap_or(Err(End::Failed(TextFailure::Internal)))
}

/// On a thread that may take its time.
async fn aside<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, End> {
    let done = spawn_blocking(work).await;
    done.map_err(|_| End::Failed(TextFailure::Internal))
}

// Transcripts.
impl Worker {
    async fn transcripts(self: &Arc<Self>) {
        let mut changes = self.changes.subscribe();
        let mut left = JoinSet::new();
        let mut running = Running::new();
        loop {
            while left.try_join_next().is_some() {}
            // Before the question, so that whatever changes from now on is news for that transcript too.
            changes.mark_unchanged();
            let next = match self.has_room(Kind::Speech, &running).await {
                Ok(true) => {
                    let busy = running.busy();
                    self.ask(|| self.store.next_transcript(&busy)).await
                }
                Ok(false) => Ok(None),
                Err(end) => Err(end),
            };
            match next {
                Ok(Some(job)) => {
                    let of_this = (job.id.clone(), job.host.clone());
                    let (worker, changes) = (self.clone(), changes.clone());
                    let task = (running.tasks).spawn(worker.whole_transcript(job, changes));
                    running.jobs.insert(task.id(), of_this);
                }
                Ok(None) => tokio::select! {
                    _ = changes.changed() => {}
                    requests = running.next() => {
                        if let Some(requests) = requests {
                            leave(requests, &mut left);
                        }
                    }
                },
                Err(_) => sleep(self.longest_wait()).await,
            }
        }
    }

    /// From its first request to the line in the log. Returns what is still under way then.
    async fn whole_transcript(
        self: Arc<Self>,
        job: TranscriptJob,
        mut changes: watch::Receiver<()>,
    ) -> JoinSet<Result<Answer, End>> {
        let begun = Instant::now();
        let job = Arc::new(job);
        let mut requests = JoinSet::new();
        let made = self.transcript(&job, &mut changes, &mut requests).await;
        if let Err(End::Failed(reason)) = made {
            self.note(|| self.store.fail_transcript(&job.id, reason))
                .await;
        }
        self.say_transcript(&job, made, begun).await;
        requests
    }

    /// One line for whoever runs the server. By whom it was ordered is what they need if the limit of the day is reached.
    async fn say_transcript(&self, job: &TranscriptJob, made: Result<(), End>, begun: Instant) {
        let tally = self.store.tally(&job.id).await.unwrap_or_default();
        let (recording, account) = (&job.recording, name_of(&job.asked_by));
        let (parcels, audio_ms) = (tally.parcels, tally.length_ms);
        let took_ms = begun.elapsed().as_millis() as u64;
        match made {
            Ok(()) => {
                let holes = tally.refused + tally.unreadable;
                info!(%recording, account, parcels, holes, audio_ms, took_ms, "a transcript is there");
            }
            Err(End::Failed(reason)) => {
                warn!(%recording, account, parcels, audio_ms, took_ms, ?reason, "a transcript was not made");
            }
            Err(End::Unwanted) => {
                info!(%recording, account, took_ms, "a transcript was stopped");
            }
        }
    }

    /// What is under way when this ends stays in `requests`.
    async fn transcript(
        self: &Arc<Self>,
        job: &Arc<TranscriptJob>,
        changes: &mut watch::Receiver<()>,
        requests: &mut JoinSet<Result<Answer, End>>,
    ) -> Result<(), End> {
        let (speech, chosen) = self.speech_for(job).await?;
        let at_once = speech.at_once().max(1);
        let places = self.places(&*speech, &chosen);
        apart(self.clone().plan(job.clone())).await?;
        let open = self.ask(|| self.store.open_parcels(&job.id)).await?;
        let first = |parcel| Try { parcel, before: 0 };
        let mut open: VecDeque<Try> = open.into_iter().map(first).collect();
        let mut later: Vec<(Instant, Try)> = Vec::new();
        // Of those that this server has sent since this has begun or gone on.
        let (mut written, mut refused) = (0, 0);
        // Once something has gone wrong that the others would run into as well, nothing new is sent. What is under way
        // is paid for, so its lines are taken.
        let mut failed = None;
        while !(open.is_empty() && later.is_empty() && requests.is_empty()) {
            // What is missing was refused before. Until one of them is written, no more are sent than it takes to know that
            // they all are again.
            let at_once = match job.can_be_read && written == 0 {
                true => at_once.min(REFUSED.saturating_sub(refused)).max(1),
                false => at_once,
            };
            // One that waits keeps its place, so a service in trouble gets fewer requests and not more.
            let has_place = !open.is_empty() && requests.len() + later.len() < at_once;
            let next = later.iter().map(|(at, _)| *at).min();
            let ended = tokio::select! {
                permit = places.clone().acquire_owned(), if has_place => {
                    let permit = permit.expect("nobody closes it");
                    if let Some(one) = open.pop_front() {
                        requests.spawn(self.clone().parcel(job.clone(), one, permit));
                    }
                    continue;
                }
                () = sleep_until(next.unwrap_or_else(Instant::now)), if next.is_some() => {
                    let now = Instant::now();
                    for (_, one) in later.extract_if(.., |(at, _)| *at <= now) {
                        open.push_front(one);
                    }
                    continue;
                }
                _ = changes.changed() => {
                    if self.ask(|| self.store.is_being_made(&job.id)).await? {
                        continue;
                    }
                    return Err(End::Unwanted);
                }
                Some(ended) = requests.join_next() => ended,
            };
            let failure = match ended {
                Ok(Ok(Answer::Written)) => {
                    written += 1;
                    None
                }
                // Not if somebody has stopped it and begun again at once. An answer from before was the first one then.
                Ok(Err(End::Unwanted)) => {
                    if !self.ask(|| self.store.is_being_made(&job.id)).await? {
                        return Err(End::Unwanted);
                    }
                    None
                }
                Ok(Ok(Answer::Later(at, one))) => {
                    later.push((at, one));
                    None
                }
                Ok(Ok(Answer::Lost(how))) => {
                    refused += usize::from(how == Lost::Refused);
                    let tally = self.ask(|| self.store.tally(&job.id)).await?;
                    // A first one with something in it goes on, because with holes it is better than none. If there is
                    // one to read already, nothing is lost when this one ends here.
                    let is_ours = match job.can_be_read && tally.written > 0 {
                        true => refused >= REFUSED && written == 0,
                        false => tally.refused >= REFUSED as i64 && tally.written == 0,
                    };
                    is_ours.then_some(TextFailure::ServiceRefused)
                }
                Ok(Err(End::Failed(reason))) => Some(reason),
                Err(_) => Some(TextFailure::Internal),
            };
            // The first one counts. The others are what came of it.
            failed = failed.or(failure);
            if failed.is_some() {
                open.clear();
                later.clear();
            }
        }
        if let Some(reason) = failed {
            return Err(End::Failed(reason));
        }

        let tally = self.ask(|| self.store.tally(&job.id)).await?;
        if tally.written == 0 && tally.refused > 0 {
            return Err(End::Failed(TextFailure::ServiceRefused));
        }
        if tally.written == 0 && tally.unreadable > 0 {
            return Err(End::Failed(TextFailure::FilesMissing));
        }
        match self.ask(|| self.store.complete_transcript(&job.id)).await? {
            Completed::Readable => {
                // Its summary may be to be made.
                self.look();
                Ok(())
            }
            Completed::Worse(reason) => Err(End::Failed(reason)),
            Completed::Unwanted => Err(End::Unwanted),
        }
    }

    /// Finds out who speaks and when, if nobody has yet, and writes down that the work goes on.
    async fn plan(self: Arc<Self>, job: Arc<TranscriptJob>) -> Result<(), End> {
        let dir = self.recordings_dir.join(&job.recording.0);
        let view = TextView {
            today: Today::default(),
            controls: false,
        };
        let recorded = self.ask(|| self.store.recording(&job.recording, view));
        let files = recorded.await?.ok_or(End::Unwanted)?.summary.files;
        let (everybody, samples) = {
            let dir = dir.clone();
            aside(move || people_in(&dir, &files)).await?
        };
        let people = match job.is_planned {
            true => self.ask(|| self.store.unread(&job.id)).await?,
            false if everybody.is_empty() => {
                return Err(End::Failed(TextFailure::FilesMissing));
            }
            false => everybody,
        };
        let mut voices = Vec::new();
        for person in people {
            let path = dir.join(&person.file);
            // One file after the other, so that at most one of them holds up the end of the server.
            let parcels = aside(move || plan(&AudioFile::open(&path)?)).await?;
            if let Err(error) = &parcels {
                let recording = &job.recording;
                warn!(%recording, file = person.file, %error, "cannot read an audio file");
            }
            let parcels = parcels.ok();
            voices.push(Voice { person, parcels });
        }
        let whole = Piece {
            first: 0,
            end: samples,
        };
        let plan = || self.store.plan_transcript(&job.id, &voices, whole);
        match self.ask(plan).await? {
            true => Ok(()),
            false => Err(End::Unwanted),
        }
    }

    /// One request for one parcel, from its audio to its lines.
    async fn parcel(
        self: Arc<Self>,
        job: Arc<TranscriptJob>,
        this: Try,
        _permit: OwnedSemaphorePermit,
    ) -> Result<Answer, End> {
        let parcel = &this.parcel;
        let dir = self.recordings_dir.join(&job.recording.0);
        let (path, pieces) = (dir.join(&parcel.file), parcel.pieces.clone());
        let sound = aside(move || sound_of(&AudioFile::open(&path)?, &pieces)).await?;
        let lose = async |how| {
            self.ask(|| self.store.lose_parcel(&job.id, parcel.number, how))
                .await?;
            Ok(Answer::Lost(how))
        };
        let sound = match sound {
            Ok(sound) => sound,
            Err(error) => {
                let recording = &job.recording;
                warn!(%recording, file = parcel.file, %error, "cannot read an audio file");
                return lose(Lost::Unreadable).await;
            }
        };
        if !self.ask(|| self.store.is_being_made(&job.id)).await? {
            return Err(End::Unwanted);
        }
        let (speech, chosen) = self.speech_for(&job).await?;
        let day = match chosen.hours_per_day.filter(|_| speech.outside()) {
            Some(hours) => Some(self.count_speech(parcel.length_ms, hours).await?),
            None => None,
        };
        let patience = self.timing.patience.unwrap_or(speech.patience());
        let answer = timeout(patience, speech.write(sound, &job.terms)).await;
        let failure = match answer.unwrap_or(Err(SILENCE)) {
            Ok(written) => {
                if let Some(kept) = written.kept {
                    // The service has it whatever becomes of the lines, so this comes before them and on its own. If the
                    // database refuses even that, the service is asked this once.
                    let (service, owner) = (speech.id(), chosen.speech_owner.as_ref());
                    let mark = speech.mark(&kept);
                    let note = || self.store.note_leftover(service, &kept, owner, mark);
                    let _ = self.ask(note).await;
                    let (worker, speech) = (self.clone(), speech.clone());
                    // Nobody waits for that. What does not work now is tried again from time to time.
                    tokio::spawn(async move {
                        if !worker.forget(&*speech, &kept).await {
                            let service = speech.id();
                            warn!(service, "a speech service has not deleted a text yet");
                        }
                    });
                }
                let lines = lines(&place(written.words, &parcel.pieces));
                let write = || self.store.write_parcel(&job.id, parcel.number, &lines);
                return match self.ask(write).await? {
                    true => Ok(Answer::Written),
                    false => Err(End::Unwanted),
                };
            }
            Err(failure) => failure,
        };
        if let Some(day) = day.filter(|_| was_free(&failure)) {
            self.ask(|| self.store.give_speech_back(&day, parcel.length_ms))
                .await?;
        }
        match failure {
            ServiceFailure::Refused(_) => Err(End::Failed(TextFailure::ServiceRefused)),
            ServiceFailure::Limit(_) => Err(End::Failed(TextFailure::ServiceLimit)),
            ServiceFailure::Enough { .. } => Err(End::Failed(TextFailure::ServiceUnavailable)),
            ServiceFailure::Never(_) => lose(Lost::Refused).await,
            ServiceFailure::Busy { after, .. } | ServiceFailure::Later { after, .. } => {
                let wait = next_wait(&self.timing, this.before, after);
                let wait = wait.ok_or(End::Failed(TextFailure::ServiceUnavailable))?;
                let again = Try {
                    before: this.before + 1,
                    parcel: this.parcel,
                };
                Ok(Answer::Later(Instant::now() + wait, again))
            }
        }
    }

    async fn count_speech(&self, length_ms: u32, hours: u32) -> Result<Day, End> {
        let limit_ms = u64::from(hours) * 3_600_000;
        let day = self.ask(|| self.store.count_speech(length_ms, limit_ms));
        day.await?.ok_or(End::Failed(TextFailure::DailyLimit))
    }
}

/// Everybody with audio in a recording, and how many samples it has.
fn people_in(dir: &Path, files: &[RecordingFile]) -> (Vec<Person>, u64) {
    match read_manifest(dir) {
        Ok(manifest) => {
            let people = manifest.participants.into_iter();
            let people = people
                .map(|track| Person::new(track.participant_id, &track.display_name, track.file));
            (people.collect(), manifest.duration_samples)
        }
        // The list of files has the same names.
        Err(_) => {
            let people = people_of(files);
            let samples = |person: &Person| AudioFile::open(&dir.join(&person.file))?.samples();
            let longest = people
                .iter()
                .filter_map(|person| samples(person).ok())
                .max();
            (people, longest.unwrap_or(0))
        }
    }
}

/// An id, and never a name.
fn name_of(account: &Option<AccountId>) -> &str {
    account.as_ref().map_or("gone", |account| &account.0)
}

// Summaries.
impl Worker {
    async fn summaries(self: &Arc<Self>) {
        let mut changes = self.changes.subscribe();
        let mut left = JoinSet::new();
        let mut running = Running::new();
        loop {
            while left.try_join_next().is_some() {}
            // As with the transcripts.
            changes.mark_unchanged();
            let next = match self.has_room(Kind::Summary, &running).await {
                Ok(true) => {
                    let busy = running.busy();
                    self.ask(|| self.store.next_summary(&busy)).await
                }
                Ok(false) => Ok(None),
                Err(end) => Err(end),
            };
            match next {
                Ok(Some(job)) => {
                    let of_this = (job.transcript.clone(), job.host.clone());
                    let (worker, changes) = (self.clone(), changes.clone());
                    let task = (running.tasks).spawn(worker.whole_summary(job, changes));
                    running.jobs.insert(task.id(), of_this);
                }
                Ok(None) => tokio::select! {
                    _ = changes.changed() => {}
                    request = running.next() => {
                        if let Some(request) = request {
                            leave(request, &mut left);
                        }
                    }
                },
                Err(_) => sleep(self.longest_wait()).await,
            }
        }
    }

    /// From its first request to the line in the log. Returns what is still under way then.
    async fn whole_summary(
        self: Arc<Self>,
        job: SummaryJob,
        mut changes: watch::Receiver<()>,
    ) -> JoinSet<Result<Made, End>> {
        let begun = Instant::now();
        let mut request = JoinSet::new();
        request.spawn(self.clone().summary(job.clone()));
        let made = loop {
            tokio::select! {
                Some(ended) = request.join_next() => {
                    // As in `apart`.
                    break ended.unwrap_or(Err(End::Failed(TextFailure::Internal)));
                }
                _ = changes.changed() => {
                    match self.ask(|| self.store.is_awaited(&job)).await {
                        Ok(true) => {}
                        Ok(false) => break Err(End::Unwanted),
                        Err(end) => break Err(end),
                    }
                }
            }
        };
        if let Err(End::Failed(reason)) = made {
            self.note(|| self.store.fail_summary(&job, reason)).await;
        }
        say_summary(&job, made, begun);
        request
    }

    /// Asks until there is one, or until it makes no sense to go on.
    async fn summary(self: Arc<Self>, job: SummaryJob) -> Result<Made, End> {
        use TextFailure::{Declined, Internal, ServiceLimit, ServiceRefused, ServiceUnavailable};
        let mut units = 0;
        let mut max_tokens = MAX_TOKENS[0];
        let mut waits = 0;
        let (mut was_silent, mut was_unusable) = (false, false);
        loop {
            let found = self.ask(|| self.store.talk_to_summarize(&job)).await?;
            let (talk, revision) = found.ok_or(End::Unwanted)?;
            let (answer, billed) = self.request(&job, &talk, max_tokens).await?;
            units += billed;
            let failure = match answer {
                Ok(Answered { draft, model }) => {
                    let summary = checked(draft, &talk, SystemTime::now().into());
                    let write = || (self.store).write_summary(&job, &summary, revision, &model);
                    return match self.ask(write).await? {
                        true => Ok(Made { model, units }),
                        false => Err(End::Unwanted),
                    };
                }
                Err(SummaryFailure::Declined) => return Err(End::Failed(Declined)),
                Err(SummaryFailure::TooShort) if max_tokens < MAX_TOKENS[1] => {
                    max_tokens = MAX_TOKENS[1];
                    continue;
                }
                Err(SummaryFailure::Unusable(_)) if !was_unusable => {
                    was_unusable = true;
                    continue;
                }
                Err(SummaryFailure::TooShort | SummaryFailure::Unusable(_)) => {
                    return Err(End::Failed(Internal));
                }
                Err(SummaryFailure::Service(failure)) => failure,
            };
            let after = match failure {
                ServiceFailure::Refused(_) => return Err(End::Failed(ServiceRefused)),
                ServiceFailure::Limit(_) => return Err(End::Failed(ServiceLimit)),
                ServiceFailure::Enough { .. } => return Err(End::Failed(ServiceUnavailable)),
                ServiceFailure::Never(_) => return Err(End::Failed(Internal)),
                // Each of them may be billed in full.
                ServiceFailure::Later {
                    timed_out: true, ..
                } if was_silent => {
                    return Err(End::Failed(ServiceUnavailable));
                }
                ServiceFailure::Later {
                    after, timed_out, ..
                } => {
                    was_silent |= timed_out;
                    after
                }
                ServiceFailure::Busy { after, .. } => after,
            };
            let wait = next_wait(&self.timing, waits, after);
            sleep(wait.ok_or(End::Failed(ServiceUnavailable))?).await;
            waits += 1;
        }
    }

    /// One request, counted before it is sent. Returns also what was billed for it, as far as the service has said so.
    async fn request(
        &self,
        job: &SummaryJob,
        talk: &Talk,
        max_tokens: u32,
    ) -> Result<(Result<Answered, SummaryFailure>, u64), End> {
        let (summarizer, chosen) = self.summarizer_for(job).await?;
        let patience = self.timing.patience.unwrap_or(summarizer.patience());
        let tokens = match timeout(patience, summarizer.count(talk)).await {
            Ok(Ok(tokens)) => tokens,
            Ok(Err(failure)) => return Ok((Err(SummaryFailure::Service(failure)), 0)),
            // Counting costs nothing, so this is no silence that may have to be paid.
            Err(_) => {
                let failure = ServiceFailure::Later {
                    said: String::new(),
                    after: None,
                    timed_out: false,
                };
                return Ok((Err(SummaryFailure::Service(failure)), 0));
            }
        };
        if tokens > MAX_INPUT_TOKENS {
            return Err(End::Failed(TextFailure::TooLong));
        }
        match self.ask(|| self.store.count_request(job)).await? {
            Request::Counted => {}
            Request::UsedUp => return Err(End::Failed(TextFailure::ServiceUnavailable)),
            Request::Unwanted => return Err(End::Unwanted),
        }
        let most = tokens + TOKEN_OUT * u64::from(max_tokens);
        let day = match chosen.tokens_per_day.filter(|_| summarizer.outside()) {
            Some(limit) => Some(self.reserve_units(most, limit).await?),
            None => None,
        };
        let answer = timeout(patience, summarizer.summarize(talk, max_tokens)).await;
        let silence = (Err(SummaryFailure::Service(SILENCE)), None);
        let (answer, units) = answer.unwrap_or(silence);
        let billed = match (&answer, units) {
            (_, Some(units)) => Some(units.0),
            (Err(SummaryFailure::Service(failure)), None) if was_free(failure) => Some(0),
            // Nobody knows, so everything that was reserved stays counted.
            _ => None,
        };
        if let (Some(day), Some(billed)) = (day, billed) {
            self.ask(|| self.store.correct_units(&day, most, billed))
                .await?;
        }
        Ok((answer, billed.unwrap_or(0)))
    }

    async fn reserve_units(&self, units: u64, limit: u64) -> Result<Day, End> {
        let day = self.ask(|| self.store.reserve_units(units, limit));
        day.await?.ok_or(End::Failed(TextFailure::DailyLimit))
    }
}

fn say_summary(job: &SummaryJob, made: Result<Made, End>, begun: Instant) {
    let (recording, account) = (&job.recording, name_of(&job.asked_by));
    let took_ms = begun.elapsed().as_millis() as u64;
    match made {
        Ok(Made { model, units }) => {
            info!(%recording, account, model, units, took_ms, "a summary is there");
        }
        Err(End::Failed(reason)) => {
            warn!(%recording, account, took_ms, ?reason, "a summary was not made");
        }
        Err(End::Unwanted) => {
            info!(%recording, account, took_ms, "a summary was stopped");
        }
    }
}

// What the speech service still keeps although we have it.
impl Worker {
    /// One round of it. Has the speech service of each key delete what it still keeps, and gives up what is too old.
    /// Another service does not know the ids, nor does the same one with another key, so what is kept there waits until
    /// that setting is there again. The log gets one line for a key, however many are left.
    pub async fn forget_leftovers(&self) {
        match self.store.give_leftovers_up().await {
            Ok(0) => {}
            Ok(count) => warn!(
                count,
                "a speech service has not deleted some texts for 30 days, so nobody asks it any more"
            ),
            Err(error) => warn!(%error, "cannot give up what a speech service keeps"),
        }
        if let Err(error) = self.forget_all().await {
            warn!(%error, "cannot read what a speech service keeps");
        }
    }

    async fn forget_all(&self) -> sqlx::Result<()> {
        for owner in self.store.owners_of_leftovers().await? {
            let Some(speech) = self.sources.speech_of(&owner).await? else {
                continue;
            };
            let left = self.forget_made_with(&*speech, &owner).await?;
            if left > 0 {
                let service = speech.id();
                warn!(
                    service,
                    left,
                    "a speech service has not deleted some texts yet, so it is asked again in an hour"
                );
            }
        }
        Ok(())
    }

    /// The last round for a key that somebody has removed or replaced. Whoever has done that does not wait for it, and
    /// afterwards nobody has the key any more.
    pub fn forget_with_the_last_key(self: &Arc<Self>, speech: Arc<dyn Speech>, owner: Owner) {
        let worker = self.clone();
        tokio::spawn(async move {
            match worker.forget_made_with(&*speech, &owner).await {
                Ok(0) => {}
                Ok(left) => {
                    let service = speech.id();
                    warn!(
                        service,
                        left,
                        "a speech service has not deleted some texts, and the key that they were made with is gone. \
                         Only whoever has the account there can delete them now"
                    );
                }
                Err(error) => warn!(%error, "cannot read what a speech service keeps"),
            }
        });
    }

    /// Has the service delete what it still keeps of this owner and was made with this key. Says how many are left.
    async fn forget_made_with(&self, speech: &dyn Speech, owner: &Owner) -> sqlx::Result<usize> {
        // Those that say nothing were made with a key of `.env`, when there was no other place for one.
        let is_older = owner.is_none() && self.sources.is_in_env(Kind::Speech);
        let leftovers = self.store.leftovers(speech.id(), owner.as_ref()).await?;
        let of_this_key = leftovers.into_iter().filter(|(kept, made_with)| {
            let made_with = made_with.as_ref();
            made_with.map_or(is_older, |mark| **mark == speech.mark(kept))
        });
        let these = of_this_key.map(|(kept, _)| kept).collect();
        Ok(self.forget_these(speech, these).await)
    }

    async fn forget_these(&self, speech: &dyn Speech, leftovers: Vec<String>) -> usize {
        let mut left = leftovers.len();
        let mut failures = 0;
        for kept in leftovers {
            match self.forget(speech, &kept).await {
                true => {
                    left -= 1;
                    failures = 0;
                }
                false => failures += 1,
            }
            if failures == NOT_FORGOTTEN {
                break;
            }
        }
        left
    }

    /// False if the service has not deleted it. Then it is still there for the next round.
    async fn forget(&self, speech: &dyn Speech, kept: &str) -> bool {
        let patience = speech.patience().min(FORGETTING);
        let patience = self.timing.patience.unwrap_or(patience);
        let forgotten = timeout(patience, speech.forget(kept)).await;
        let is_forgotten = matches!(forgotten, Ok(Ok(())));
        if is_forgotten && let Err(error) = self.store.leftover_is_gone(speech.id(), kept).await {
            warn!(%error, "cannot note that a speech service has deleted a text");
        }
        is_forgotten
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_is_asked_five_times_and_never_sooner_than_it_wants() {
        let timing = TextTiming::default();
        let seconds = |seconds| Some(Duration::from_secs(seconds));
        for (before, wait) in [(0, 2), (1, 10), (2, 60), (3, 300)] {
            assert_eq!(next_wait(&timing, before, None), seconds(wait));
            // One that wants to be asked sooner is not.
            assert_eq!(next_wait(&timing, before, seconds(1)), seconds(wait));
            assert_eq!(next_wait(&timing, before, seconds(301)), seconds(301));
            // Nor does anybody wait for an hour.
            assert_eq!(next_wait(&timing, before, seconds(3_600)), seconds(600));
        }
        assert_eq!(next_wait(&timing, 4, None), None);
        assert_eq!(next_wait(&timing, 4, seconds(1)), None);
    }

    /// Whether the plan of a recording, a parcel or a summary: the worker is still there.
    #[tokio::test]
    async fn a_crash_ends_only_what_has_crashed() {
        let internal = End::Failed(TextFailure::Internal);
        let crashed = apart::<()>(async { panic!("of the test") }).await;
        assert_eq!(crashed, Err(internal));
        assert_eq!(
            aside(|| panic!("of the test")).await,
            Err::<(), _>(internal)
        );
        assert_eq!(apart(async { Ok(1) }).await, Ok(1));
        assert_eq!(aside(|| 1).await, Ok(1));
        let unwanted = apart::<()>(async { Err(End::Unwanted) }).await;
        assert_eq!(unwanted, Err(End::Unwanted));
    }
}

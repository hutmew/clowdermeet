//! The commands `speech-test` and `summary-test`: they send something real to the service that is set, and print what
//! comes back. They write nothing into the database, and no limit of the day counts them.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use anyhow::{Context, anyhow, bail, ensure};
use clowdermeet_protocol::{Summary, UnixMillis, clean_terms};
use clowdermeet_recorder::AudioFile;

use super::asking::ServiceFailure;
use super::cutting::{self, Parcel};
use super::file::talk_in;
use super::lines::lines;
use super::settings::{SpeechService, TextSettings, is_known};
use super::speech::Speech;
use super::speech::azure::Azure;
use super::speech::elevenlabs::ElevenLabs;
use super::summary::{
    MAX_INPUT_TOKENS, MAX_TOKENS, Summarizer, SummaryFailure, Talk, Writer, checked, clock,
};

/// How much speech is sent at most.
const MOST_MS: u64 = 10 * 60_000;

/// `speech-test [--settings FILE] [--terms FILE] [--no-language] WAV`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeechTest {
    /// Counts in place of the environment and `.env`, for everything that begins with `SPEECH_` and `SUMMARY_`.
    pub settings: Option<PathBuf>,
    /// Names and special words that go along, one on each line. Without it none do.
    pub terms: Option<PathBuf>,
    /// Does not say that Japanese is spoken.
    pub no_language: bool,
    /// A file of the recorder with the voice of one person.
    pub wav: PathBuf,
}

/// `summary-test [--settings FILE] [TEXT]`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryTest {
    pub settings: Option<PathBuf>,
    /// A transcript that somebody has saved. Without it a short talk that is built in.
    pub text: Option<PathBuf>,
}

impl SpeechTest {
    /// From what stands behind the name of the command.
    pub fn read(arguments: &[&str]) -> anyhow::Result<Self> {
        let mut options = Options::read(arguments, true)?;
        let wav = options.files.pop();
        let wav = wav.context(
            "speech-test needs a WAV file of the recorder, with the voice of one person",
        )?;
        ensure!(options.files.is_empty(), "speech-test takes one file");
        Ok(Self {
            settings: options.settings,
            terms: options.terms,
            no_language: options.no_language,
            wav,
        })
    }

    /// Prints what the service has made of it. `var` gives the variables of the environment and of `.env`.
    pub async fn run(&self, var: impl Fn(&str) -> Option<String>) -> anyhow::Result<()> {
        let settings = settings(self.settings.as_deref(), var)?;
        let speech: Box<dyn Speech> = match settings.service {
            SpeechService::Azure => Box::new(Azure::new(&settings, !self.no_language)?),
            SpeechService::ElevenLabs => {
                ensure!(
                    !self.no_language,
                    "--no-language is there for SPEECH_SERVICE=azure alone"
                );
                Box::new(ElevenLabs::new(&settings)?)
            }
        };
        let terms = match &self.terms {
            Some(file) => terms_in(file)?,
            None => Vec::new(),
        };
        let wav = self.wav.clone();
        let read = in_background(move || {
            let file = AudioFile::open(&wav)?;
            let parcels = cutting::plan(&file)?;
            Ok((Arc::new(file), parcels))
        });
        let read = read.await;
        let (file, parcels) =
            read.with_context(|| format!("cannot read {}", self.wav.display()))?;
        ensure!(
            !parcels.is_empty(),
            "nobody speaks in {}, so nothing was sent",
            self.wav.display()
        );
        try_out(&*speech, file, parcels, &terms).await
    }
}

impl SummaryTest {
    pub fn read(arguments: &[&str]) -> anyhow::Result<Self> {
        let mut options = Options::read(arguments, false)?;
        let text = options.files.pop();
        ensure!(options.files.is_empty(), "summary-test takes one file");
        Ok(Self {
            settings: options.settings,
            text,
        })
    }

    /// Prints the summary. `var` gives the variables of the environment and of `.env`.
    pub async fn run(&self, var: impl Fn(&str) -> Option<String>) -> anyhow::Result<()> {
        let settings = settings(self.settings.as_deref(), var)?.summary;
        let settings = settings.context("SUMMARY_KEY is not set, so there is nothing to test")?;
        let talk = match &self.text {
            Some(path) => {
                let text = std::fs::read_to_string(path);
                let talk = text
                    .map_err(anyhow::Error::from)
                    .and_then(|text| talk_in(&text));
                talk.with_context(|| format!("cannot read {}", path.display()))?
            }
            None => built_in(),
        };
        ensure!(!talk.lines.is_empty(), "nobody says anything in this text");

        let writer = Writer::new(&settings)?;
        let service = writer.name();
        let failed = |failure: &ServiceFailure| {
            let why = in_words(failure, "the key, the address or the model");
            anyhow!("{service}: {why}")
        };
        let tokens = writer.count(&talk).await;
        let tokens = tokens.map_err(|failure| failed(&failure))?;
        ensure!(
            tokens <= MAX_INPUT_TOKENS,
            "the text has {tokens} tokens, and no more than {MAX_INPUT_TOKENS} are sent"
        );
        let begin = Instant::now();
        let (answer, used) = writer.ask(&talk, MAX_TOKENS[0]).await;
        let seconds = begin.elapsed().as_secs_f64();
        let went_well = match answer {
            Ok(answered) => {
                let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
                let now = UnixMillis(now.unwrap_or_default().as_millis() as u64);
                print!("{}", in_lines(&checked(answered.draft, &talk, now)));
                println!("\n{} has answered in {seconds:.1} seconds", answered.model);
                Ok(())
            }
            Err(SummaryFailure::Service(failure)) => Err(failed(&failure)),
            Err(SummaryFailure::Declined) => Err(anyhow!("{service}: the model has declined")),
            Err(SummaryFailure::TooShort) => Err(anyhow!(
                "{service}: the answer was cut off at {} tokens",
                MAX_TOKENS[0]
            )),
            Err(SummaryFailure::Unusable(why)) => {
                Err(anyhow!("{service}: the answer cannot be used, {why}"))
            }
        };
        // A failure can have cost something too.
        if let Some(used) = used {
            println!("{} tokens in, {} tokens out", used.read, used.written);
        }
        println!("look into the account at {service} for what this has cost");
        went_well
    }
}

/// Sends them, prints what comes back, and has the service delete what it keeps, also if something went wrong.
async fn try_out(
    speech: &dyn Speech,
    file: Arc<AudioFile>,
    parcels: Vec<Parcel>,
    terms: &[String],
) -> anyhow::Result<()> {
    let (all, parcels) = (parcels.len(), first_of(parcels));
    let is_all = parcels.len() == all;
    let service = speech.name();
    let begin = Instant::now();
    let mut done = Done::default();
    let went_well = done.send(speech, &file, parcels, terms).await;
    let seconds = begin.elapsed().as_secs_f64();
    let requests = match done.requests {
        1 => "1 request".to_owned(),
        requests => format!("{requests} requests"),
    };
    let sent = clock(done.sent_ms);
    println!("\n{requests} to {service} with {sent} of audio in {seconds:.1} seconds");
    if !is_all {
        println!("the file has more speech, and no more than the first 10 minutes are sent");
    }
    let is_forgotten = done.forget(speech).await;
    println!("look into the account at {service} for what this has cost");
    went_well.and(is_forgotten)
}

/// As many as `MOST_MS` has room for. One alone always has.
fn first_of(mut parcels: Vec<Parcel>) -> Vec<Parcel> {
    let mut total = 0;
    let too_many = parcels.iter().position(|parcel| {
        total += u64::from(parcel.length_ms);
        total > MOST_MS
    });
    parcels.truncate(too_many.unwrap_or(parcels.len()));
    parcels
}

/// How far `speech-test` has come.
#[derive(Default)]
struct Done {
    requests: usize,
    sent_ms: u64,
    /// What the service still has of it.
    kept: Vec<String>,
}

impl Done {
    /// As for a transcript, one parcel after the other. It ends with the first failure, because every try costs.
    async fn send(
        &mut self,
        speech: &dyn Speech,
        file: &Arc<AudioFile>,
        parcels: Vec<Parcel>,
        terms: &[String],
    ) -> anyhow::Result<()> {
        for Parcel { pieces, length_ms } in parcels {
            let (file, wanted) = (file.clone(), pieces.clone());
            let sound = in_background(move || cutting::sound_of(&file, &wanted)).await?;
            self.requests += 1;
            self.sent_ms += u64::from(length_ms);
            let written = speech.write(sound, terms).await;
            let written =
                written.map_err(|failure| anyhow!("{}: {}", speech.name(), of_speech(&failure)))?;
            self.kept.extend(written.kept);
            for line in lines(&cutting::place(written.words, &pieces)) {
                let (start, end) = (clock(line.start_ms), clock(line.end_ms));
                println!("{start}-{end} {}", line.text);
            }
        }
        Ok(())
    }

    async fn forget(&self, speech: &dyn Speech) -> anyhow::Result<()> {
        let service = speech.name();
        for id in &self.kept {
            let forgotten = speech.forget(id).await;
            forgotten.map_err(|failure| {
                let why = of_speech(&failure);
                anyhow!("{service} still has the text of this test, delete it in the account there: {why}")
            })?;
        }
        if !self.kept.is_empty() {
            println!("{service} has deleted what it had kept of this");
        }
        Ok(())
    }
}

/// Reading files and working on their samples takes a while.
async fn in_background<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> anyhow::Result<T> {
    Ok(tokio::task::spawn_blocking(work).await??)
}

/// What the server would run with. If there is a file, nothing else counts: what is missing in it is missing.
fn settings(
    file: Option<&Path>,
    var: impl Fn(&str) -> Option<String>,
) -> anyhow::Result<TextSettings> {
    let settings = match file {
        Some(file) => {
            let variables = variables_in(file)?;
            let var = |name: &str| variables.get(name).cloned();
            TextSettings::read(var).with_context(|| format!("{} does not work", file.display()))?
        }
        None => TextSettings::read(var)?,
    };
    settings.context("SPEECH_SERVICE is not set, so there is nothing to test")
}

/// An error says where something is wrong and never what stands there, because that may be a key.
fn variables_in(file: &Path) -> anyhow::Result<HashMap<String, String>> {
    let name = file.display();
    let read = dotenvy::from_path_iter(file).with_context(|| format!("cannot read {name}"))?;
    let mut variables = HashMap::new();
    let mut place = String::from("the first line");
    for variable in read {
        let Ok((variable, value)) = variable else {
            bail!(
                "{place} of {name} is not NAME=value. A value with a space, a quote or a # in it stands between \
                 single quotes"
            );
        };
        ensure!(
            is_known(&variable),
            "{place} of {name} is no variable of SPEECH_... or SUMMARY_..., and nothing else may stand there"
        );
        place = format!("the line behind {variable}");
        // As in .env: what is empty is missing, and the first one counts.
        if !value.trim().is_empty() {
            variables.entry(variable).or_insert(value);
        }
    }
    Ok(variables)
}

/// What the dialog of a recording takes, and nothing else.
fn terms_in(file: &Path) -> anyhow::Result<Vec<String>> {
    let name = file.display();
    let text = std::fs::read_to_string(file).with_context(|| format!("cannot read {name}"))?;
    let typed: Vec<String> = text.lines().map(str::to_owned).collect();
    let terms = clean_terms(&typed).with_context(|| format!("{name} does not work"))?;
    ensure!(!terms.is_empty(), "{name} has no term in it");
    Ok(terms)
}

fn of_speech(failure: &ServiceFailure) -> String {
    in_words(failure, "the key or the address")
}

/// `set` is what the operator has set for this service, and what can be wrong when it refuses.
fn in_words(failure: &ServiceFailure, set: &str) -> String {
    match failure {
        ServiceFailure::Refused(said) => format!("it does not take {set}. {said}"),
        ServiceFailure::Limit(said) => format!("no money or no quota is left there. {said}"),
        ServiceFailure::Busy { said, .. } | ServiceFailure::Enough { said, .. } => {
            format!("it cannot be reached or takes nothing at the moment. {said}")
        }
        ServiceFailure::Later {
            said,
            timed_out: true,
            ..
        } => format!("it did not answer in time. {said}"),
        ServiceFailure::Later { said, .. } => format!("something went wrong there. {said}"),
        ServiceFailure::Never(said) => format!("it does not take this request. {said}"),
    }
}

/// With the headings that people see.
fn in_lines(summary: &Summary) -> String {
    let at = |start_ms: Option<u64>| start_ms.map_or_else(|| "-:--:--".to_owned(), clock);
    let topics = summary.topics.iter();
    let mentions = summary.mentions.iter();
    let decisions = summary.decisions.iter();
    let actions = summary.actions.iter();
    let parts: [(&str, Vec<String>); 5] = [
        ("要約", vec![summary.overview.clone()]),
        (
            "話したこと",
            topics
                .map(|topic| format!("{} {}\n{}", at(topic.start_ms), topic.title, topic.text))
                .collect(),
        ),
        (
            "話に出てきたもの",
            mentions
                .map(|one| format!("{} {}: {}", at(one.start_ms), one.name, one.note))
                .collect(),
        ),
        (
            "決定事項",
            decisions
                .map(|one| format!("{} {}", at(one.start_ms), one.text))
                .collect(),
        ),
        (
            "次のアクション",
            actions
                .map(|one| {
                    let who = one.who.as_ref().map(|who| format!("{who}: "));
                    let who = who.unwrap_or_default();
                    format!("{} {who}{}", at(one.start_ms), one.text)
                })
                .collect(),
        ),
    ];
    let mut text = String::new();
    for (heading, entries) in parts {
        if !entries.is_empty() {
            text += &format!("\n{heading}\n{}\n", entries.join("\n"));
        }
    }
    text
}

/// With a word that was heard wrong and stands among the terms, a book, and something that somebody will do.
fn built_in() -> Talk {
    const LINES: [(&str, u64, &str); 12] = [
        ("参加者A", 2, "こんばんは。今日もよろしくお願いします。"),
        (
            "参加者B",
            6,
            "よろしくお願いします。先週、田植えの手伝いに行ってきたんですよ。",
        ),
        (
            "参加者A",
            12,
            "田植え。機械でやるんじゃなくて、手で植えるやつですか。",
        ),
        (
            "参加者B",
            17,
            "そう、手で。はじめは足が抜けなくて、前に進めなかったです。",
        ),
        ("参加者A", 24, "それは大変だ。生き物もいたでしょう。"),
        (
            "参加者B",
            28,
            "いましたね。オタマジャクシと、あとタイコウチがいて、名前がわからなかったので本で調べました。",
        ),
        ("参加者A", 37, "何の本ですか。"),
        (
            "参加者B",
            40,
            "田んぼの生き物ずかん、っていう子ども向けの本です。写真が大きくて、大人が読んでもおもしろい。",
        ),
        ("参加者A", 50, "いいですね。それ、今度借りてもいいですか。"),
        ("参加者B", 54, "もちろん。来週持ってきますね。"),
        (
            "参加者A",
            58,
            "ありがとうございます。じゃあ次は稲刈りの話も聞かせてください。",
        ),
        (
            "参加者B",
            64,
            "はい、秋にまた行くので、そのときに話します。",
        ),
    ];
    let line = |(name, second, text): (&str, u64, &str)| {
        (name.to_owned(), second * 1_000, text.to_owned())
    };
    Talk {
        title: "週末の話".to_owned(),
        length_ms: 70_000,
        terms: ["参加者A", "参加者B", "週末の話", "田んぼの生き物図鑑"]
            .map(str::to_owned)
            .to_vec(),
        lines: LINES.map(line).to_vec(),
    }
}

#[derive(Default)]
struct Options {
    settings: Option<PathBuf>,
    terms: Option<PathBuf>,
    no_language: bool,
    files: Vec<PathBuf>,
}

impl Options {
    fn read(arguments: &[&str], of_speech: bool) -> anyhow::Result<Self> {
        let mut options = Self::default();
        let mut arguments = arguments.iter();
        while let Some(argument) = arguments.next() {
            match *argument {
                "--settings" => {
                    let file = arguments.next().context("--settings needs a file")?;
                    options.settings = Some(file.into());
                }
                "--terms" if of_speech => {
                    let file = arguments.next().context("--terms needs a file")?;
                    options.terms = Some(file.into());
                }
                "--no-language" if of_speech => options.no_language = true,
                option if option.starts_with('-') => bail!("there is no option {option} here"),
                file => options.files.push(file.into()),
            }
        }
        Ok(options)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Mutex;
    use std::time::Duration;

    use futures_util::FutureExt;
    use futures_util::future::BoxFuture;

    use super::super::cutting::Piece;
    use super::super::speech::{KeyMark, Sound, Written};
    use super::*;

    /// Takes the first two requests and keeps something of each, and then it refuses.
    #[derive(Default)]
    struct TwoAndNoMore {
        sent: Mutex<usize>,
        kept: Mutex<BTreeSet<String>>,
    }

    impl Speech for TwoAndNoMore {
        fn id(&self) -> &'static str {
            "two"
        }

        fn name(&self) -> &'static str {
            "Two"
        }

        fn outside(&self) -> bool {
            true
        }

        fn at_once(&self) -> usize {
            1
        }

        fn patience(&self) -> Duration {
            Duration::MAX
        }

        fn write<'a>(
            &'a self,
            _sound: Sound,
            _terms: &'a [String],
        ) -> BoxFuture<'a, Result<Written, ServiceFailure>> {
            let mut sent = self.sent.lock().unwrap();
            *sent += 1;
            let id = sent.to_string();
            let answer = match *sent {
                ..=2 => {
                    self.kept.lock().unwrap().insert(id.clone());
                    Ok(Written {
                        words: Vec::new(),
                        kept: Some(id),
                    })
                }
                _ => Err(ServiceFailure::Limit("no more".into())),
            };
            async { answer }.boxed()
        }

        fn forget<'a>(&'a self, kept: &'a str) -> BoxFuture<'a, Result<(), ServiceFailure>> {
            self.kept.lock().unwrap().remove(kept);
            async { Ok(()) }.boxed()
        }

        fn try_key(&self) -> BoxFuture<'_, Result<(), ServiceFailure>> {
            unreachable!("the commands have a recording to try a key with")
        }

        fn mark(&self, _kept: &str) -> KeyMark {
            unreachable!("the commands delete at once what they have had made")
        }
    }

    /// Nor does it go on after a failure, because every request costs something.
    #[tokio::test]
    async fn what_was_kept_is_deleted_after_a_failure_too() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("one.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = hound::WavWriter::create(&path, spec).unwrap();
        (0..48_000).for_each(|_| wav.write_sample(0i16).unwrap());
        wav.finalize().unwrap();
        let file = Arc::new(AudioFile::open(&path).unwrap());
        let parcel = Parcel {
            pieces: vec![Piece {
                first: 0,
                end: 48_000,
            }],
            length_ms: 1_000,
        };
        let service = TwoAndNoMore::default();
        let went_well = try_out(&service, file, vec![parcel; 5], &[]).await;
        let error = went_well.unwrap_err().to_string();
        assert_eq!(error, "Two: no money or no quota is left there. no more");
        assert_eq!(*service.sent.lock().unwrap(), 3);
        assert_eq!(service.kept.lock().unwrap().len(), 0);
    }

    /// What stands in such a file, and nothing that the server would have.
    fn settings_in(text: &str) -> anyhow::Result<TextSettings> {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), text).unwrap();
        let of_the_server = |name: &str| match name {
            "SPEECH_SERVICE" => Some("elevenlabs".to_owned()),
            "SPEECH_KEY" | "SUMMARY_KEY" => Some("of-the-server".to_owned()),
            _ => None,
        };
        settings(Some(file.path()), of_the_server)
    }

    #[test]
    fn no_more_than_ten_minutes_are_sent() {
        let lengths = |minutes: &[u32]| -> Vec<u32> {
            let parcel = |minutes: &u32| Parcel {
                pieces: Vec::new(),
                length_ms: minutes * 60_000,
            };
            let sent = first_of(minutes.iter().map(parcel).collect());
            sent.iter()
                .map(|parcel| parcel.length_ms / 60_000)
                .collect()
        };
        assert_eq!(lengths(&[5, 5, 1]), [5, 5]);
        assert_eq!(lengths(&[4, 5, 2, 1]), [4, 5]);
        assert_eq!(lengths(&[3]), [3]);
    }

    #[test]
    fn a_file_takes_the_place_of_every_variable() {
        let settings = settings_in("# another one\nSPEECH_SERVICE='elevenlabs'\nSPEECH_KEY=one\n");
        let settings = settings.unwrap();
        assert_eq!(settings.key.expose(), "one");
        // The server has one, and this file does not.
        assert_eq!(settings.summary, None);
        // Nor does the key for one service go to another.
        for text in [
            "SPEECH_SERVICE=elevenlabs",
            "SPEECH_SERVICE=elevenlabs\nSPEECH_KEY=\n",
        ] {
            let error = format!("{:#}", settings_in(text).unwrap_err());
            assert!(error.contains("SPEECH_KEY is not set"), "{error}");
        }
        let error = settings_in("SPEECH_KEY=one").unwrap_err().to_string();
        assert!(error.starts_with("SPEECH_SERVICE is not set"), "{error}");
    }

    #[test]
    fn a_wrong_file_is_refused_without_showing_what_is_in_it() {
        const BEGIN: &str = "SPEECH_SERVICE=elevenlabs\n";
        for (text, expected) in [
            ("MAIL_HOST=letmein", "the line behind SPEECH_SERVICE of"),
            ("SPEECH_KEI=letmein", "the line behind SPEECH_SERVICE of"),
            ("sk_letmein=", "the line behind SPEECH_SERVICE of"),
            ("letmein", "the line behind SPEECH_SERVICE of"),
            (
                "SPEECH_KEY=letmein letmein",
                "the line behind SPEECH_SERVICE of",
            ),
            ("SPEECH_KEY='letmein letmein'", "SPEECH_KEY has a character"),
        ] {
            let error = settings_in(&format!("{BEGIN}{text}")).expect_err(text);
            let error = format!("{error:#}");
            assert!(error.contains(expected), "{text}: {error}");
            assert!(!error.contains("letmein"), "{error}");
        }
        let error = settings_in("letmein").unwrap_err().to_string();
        assert!(error.starts_with("the first line of"), "{error}");
        let nowhere = settings(Some(Path::new("/nowhere/at/all")), |_| None);
        let error = nowhere.unwrap_err().to_string();
        assert_eq!(error, "cannot read /nowhere/at/all");
    }

    #[test]
    fn terms_stand_on_a_line_each() {
        let read = |text: &str| {
            let file = tempfile::NamedTempFile::new().unwrap();
            std::fs::write(file.path(), text).unwrap();
            terms_in(file.path()).map_err(|error| format!("{error:#}"))
        };
        let terms = read("\u{feff}参加者A\r\n\r\n 田んぼの  生き物図鑑 \r\n参加者A\r\n").unwrap();
        assert_eq!(terms, ["参加者A", "田んぼの 生き物図鑑"]);
        for (text, expected) in [
            ("あ".repeat(51), "does not work: "),
            ("参加者<A>".to_owned(), "does not work: "),
            ("\n \n".to_owned(), "has no term in it"),
        ] {
            let error = read(&text).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
        let error = terms_in(Path::new("/nowhere/at/all")).unwrap_err();
        assert_eq!(error.to_string(), "cannot read /nowhere/at/all");
    }

    #[test]
    fn the_options_stand_before_or_behind_the_file() {
        let plain = SpeechTest {
            settings: None,
            terms: None,
            no_language: false,
            wav: "participant-1.wav".into(),
        };
        assert_eq!(SpeechTest::read(&["participant-1.wav"]).unwrap(), plain);
        let with_all = SpeechTest {
            settings: Some(".env.azure".into()),
            terms: Some("terms.txt".into()),
            no_language: true,
            ..plain
        };
        for arguments in [
            [
                "--settings",
                ".env.azure",
                "--terms",
                "terms.txt",
                "--no-language",
                "participant-1.wav",
            ],
            [
                "participant-1.wav",
                "--no-language",
                "--terms",
                "terms.txt",
                "--settings",
                ".env.azure",
            ],
        ] {
            assert_eq!(SpeechTest::read(&arguments).unwrap(), with_all);
        }
        let built_in = SummaryTest {
            settings: None,
            text: None,
        };
        assert_eq!(SummaryTest::read(&[]).unwrap(), built_in);
        let of_a_file = SummaryTest {
            settings: Some(".env.azure".into()),
            text: Some("transcript.txt".into()),
        };
        let arguments = ["--settings", ".env.azure", "transcript.txt"];
        assert_eq!(SummaryTest::read(&arguments).unwrap(), of_a_file);
    }

    /// Whoever writes something wrong pays for nothing.
    #[test]
    fn what_a_command_does_not_know_is_refused() {
        for arguments in [
            &[][..],
            &["--settings"],
            &["--settings", ".env.azure"],
            &["one.wav", "--terms"],
            &["--terms", "terms.txt"],
            &["--language", "one.wav"],
            &["one.wav", "two.wav"],
        ] {
            assert!(SpeechTest::read(arguments).is_err(), "{arguments:?}");
        }
        for arguments in [
            &["--settings"][..],
            &["--no-language"],
            &["--terms", "terms.txt"],
            &["one", "two"],
        ] {
            assert!(SummaryTest::read(arguments).is_err(), "{arguments:?}");
        }
    }
}

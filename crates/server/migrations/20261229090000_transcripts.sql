-- Whether somebody's client says when the voice of its people may go to an outside service. Old ones do not.
alter table participants
    add column names_services boolean not null default false;

alter table recordings
    -- The services that everybody whose voice is in the recording was told about. Null: not everybody was.
    add column told_speech text,
    add column told_summary text,
    -- Where the lines of its next transcript begin to be counted, if the one from before was deleted. Whoever still
    -- has that one on their screen may correct it, and must not hit another line.
    add column next_line integer not null default 1;

-- Names and special words of this meeting, as a JSON list of texts.
alter table rooms
    add column terms jsonb not null default '[]';

-- The one that people read, and at most one that is being made to take its place. Each has an id of its own, so that an
-- answer for one never gets into the other.
create table transcripts (
    id text primary key,
    recording_id text not null references recordings on delete cascade,
    -- The one whose place this one takes when it is complete. Null for the one that people read.
    replaces text unique references transcripts on delete set null,
    -- What the worker has to do.
    state text not null default 'waiting' check (state in ('waiting', 'working', 'done', 'failed')),
    failure text check ((failure is not null) = (state = 'failed')),
    -- With the failure 'daily_limit': when the next day begins.
    again_at timestamptz,
    -- Whether it was complete once. From then on its lines are shown, also while missing parts are made.
    readable boolean not null default false,
    -- The service that was asked for, 'elevenlabs' or 'azure'. No other one gets a parcel of it.
    speech text not null,
    -- The same for the summary that is to come afterwards. Null if none is, or once its row is there.
    summary text,
    -- Everything that goes along with the audio, names and title too.
    terms jsonb not null,
    asked_by text references accounts on delete set null,
    asked_at timestamptz not null default now(),
    -- The length of what was asked for last: everything, or only what was missing. For the percentage.
    asked_ms bigint not null default 0,
    -- Goes up with every change of a line.
    revision integer not null default 0,
    -- How many lines there are. Every open page asks for that every few seconds.
    lines integer not null default 0,
    -- No line of this recording had this id before, in this transcript or in one that people could read.
    next_line integer not null default 1
);
create unique index one_to_read on transcripts (recording_id) where replaces is null;

-- The people of the recording, with their names as they were then.
create table transcript_speakers (
    transcript_id text not null references transcripts on delete cascade,
    participant_id text not null,
    display_name text not null,
    file text not null,
    primary key (transcript_id, participant_id)
);

-- Up to five minutes of one person's speech, sent as one request.
create table transcript_parcels (
    transcript_id text not null,
    number integer not null,
    participant_id text not null,
    -- [[first, end], …] in samples of the recording.
    pieces jsonb not null,
    length_ms integer not null,
    -- What the service has refused, or whose file cannot be read, is a hole.
    state text not null default 'open' check (state in ('open', 'written', 'refused', 'unreadable')),
    -- How often the service has refused it. What was refused less often is tried first.
    refusals integer not null default 0,
    primary key (transcript_id, number),
    foreign key (transcript_id, participant_id) references transcript_speakers on delete cascade
);

create table transcript_lines (
    transcript_id text not null,
    -- Counted by transcripts.next_line.
    id integer not null,
    participant_id text not null,
    -- Milliseconds since the recording began.
    start_ms bigint not null,
    end_ms bigint not null check (end_ms >= start_ms),
    text text not null,
    -- What the service heard, once somebody has corrected it. A line that was emptied is deleted.
    original text,
    primary key (transcript_id, id),
    foreign key (transcript_id, participant_id) references transcript_speakers on delete cascade
);
create index on transcript_lines (transcript_id, start_ms, id);

create table summaries (
    transcript_id text primary key references transcripts on delete cascade,
    state text not null default 'waiting' check (state in ('waiting', 'done', 'failed')),
    failure text check ((failure is not null) = (state = 'failed')),
    again_at timestamptz,
    -- Random, a new one each time that somebody asks. An answer to an older question hits nothing.
    asked text not null,
    -- The service that was asked for, 'anthropic'.
    service text not null,
    asked_by text references accounts on delete set null,
    -- Requests sent for this question, over restarts too.
    tries integer not null default 0,
    -- The last one that worked, as JSON; the revision of the transcript that it was made of; the model that wrote it.
    content jsonb,
    revision integer,
    model text,
    made_at timestamptz
);

-- What a speech service may still keep although we have it. A row goes when the service has deleted it.
create table service_leftovers (
    service text not null,
    id text not null,
    since timestamptz not null default now(),
    primary key (service, id)
);

-- What was sent to the services on one day (UTC), against a bill that nobody expects.
create table service_use (
    day date primary key,
    speech_ms bigint not null default 0,
    -- Tokens in, and five times the tokens out, as the prices are.
    summary_units bigint not null default 0
);

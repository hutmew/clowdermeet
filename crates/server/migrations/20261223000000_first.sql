-- Ids are random. Tokens are only here as their SHA-256, so nobody can use what a copy of this database
-- shows. The words that a column allows are those of the contract, crates/protocol.

create table rooms (
    id text primary key,
    title text not null,
    recording_access text not null check (recording_access in ('hosts', 'everyone')),
    created_at timestamptz not null default now()
);

create table invites (
    token_hash bytea primary key,
    room_id text not null references rooms on delete cascade,
    role text not null check (role in ('host', 'co_host', 'guest')),
    -- For whom the link was made. Links for guests are for everybody.
    name text,
    expires_at timestamptz not null
);

-- Everybody who ever came in. The id is also the identity in the media room.
create table participants (
    id text primary key,
    room_id text not null references rooms on delete cascade,
    role text not null check (role in ('host', 'co_host', 'guest')),
    display_name text not null,
    joined_at timestamptz not null default now()
);

create table sessions (
    token_hash bytea primary key,
    participant_id text not null references participants on delete cascade,
    expires_at timestamptz not null
);

-- A room with recordings cannot be deleted, because their files would be forgotten on the disk.
create table recordings (
    -- Also the name of its folder.
    id text primary key,
    room_id text not null references rooms,
    -- Milliseconds since 1970 on the clock of the server program, as in manifest.json.
    started_at bigint not null,
    -- Null while it is running.
    ended_at bigint,
    video text not null default 'none' check (video in ('none', 'finishing', 'complete', 'lost')),
    -- The files that may be served, as a JSON list of RecordingFile.
    files jsonb not null default '[]'
);

create index on recordings (room_id);

-- The Egress jobs of a recording. A server that starts again finds out here which videos are its own.
create table video_jobs (
    id text primary key,
    recording_id text not null references recordings on delete cascade,
    file text not null
);

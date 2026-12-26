-- People who can log in, and the one link that every meeting has.
--
-- Rights come from the login alone: the owner of a room is its host, invited has everybody else with a place in it. A
-- session only says which participant somebody is. Secrets are here only as hashes. The exception is rooms.invite.

create table accounts (
    id text primary key,
    -- Trimmed and in lower case. Only the name to log in with: nothing is ever sent there.
    email text not null unique,
    display_name text not null,
    -- The name as names are compared, worked out by the server. Unique, because people pick whom they invite by it.
    name_key text not null unique,
    -- Argon2id as a PHC string. Null until a password link was used.
    password_hash text,
    is_admin boolean not null default false,
    -- Accounts are stopped and not deleted, because meetings and their recordings belong to them.
    disabled boolean not null default false,
    created_at timestamptz not null default now()
);

-- Sets a password, once. At most one for each account: a new one replaces the old one.
create table password_links (
    token_hash bytea primary key,
    account_id text not null unique references accounts on delete cascade,
    expires_at timestamptz not null
);

-- A browser or a desktop app in which somebody is logged in.
create table logins (
    token_hash bytea primary key,
    -- What the list of somebody's logins calls it. Gives nothing.
    id text not null unique,
    account_id text not null references accounts on delete cascade,
    kind text not null check (kind in ('browser', 'app')),
    -- Fixed words that the server chose, like "Chrome / macOS".
    label text not null,
    created_at timestamptz not null default now(),
    -- To within 5 minutes.
    last_used_at timestamptz not null default now(),
    expires_at timestamptz not null
);
create index on logins (account_id);

-- The logins that are worth something. Everything that asks who somebody is reads this and not the table, so a login
-- of a stopped account gives nothing, however it got there.
create view working_logins as
    select token_hash, account_id
    from logins join accounts on accounts.id = account_id
    where expires_at > now() and not disabled;

-- Browsers in which somebody has logged in to an account before. This gives no right. It only keeps a stranger who
-- sends wrong passwords from holding up the people of that account.
create table known_browsers (
    token_hash bytea not null,
    account_id text not null references accounts on delete cascade,
    primary key (token_hash, account_id)
);

-- Everybody has to come in again. The sessions go with the participants.
delete from participants;
drop table invites;
-- Nobody could get into these any more, and there is nothing in them.
delete from rooms where not exists (select from recordings where room_id = rooms.id);

alter table rooms
    -- The host. Null only for rooms from before there were accounts. Nobody has rights in those until the first
    -- `clowdermeet-server admin-link` gives them to that account.
    add column owner_id text references accounts,
    -- The last part of the room's one link. Readable, because hosts have to see it again whenever they want. It gives
    -- no right beyond coming in as a guest, or asking to.
    add column invite text not null unique default replace(gen_random_uuid()::text, '-', ''),
    -- Who replaced the link last, and when. Both null for the first link.
    add column invite_replaced_by text references accounts,
    add column invite_replaced_at timestamptz,
    -- How somebody comes in who is neither the host nor invited.
    add column guest_entry text not null default 'ask' check (guest_entry in ('open', 'ask', 'closed')),
    -- When somebody last came in. The dashboard has the last used first.
    add column last_used_at timestamptz not null default now();
update rooms set last_used_at = created_at;
alter table rooms alter column invite drop default;
create index on rooms (owner_id);

-- Who comes in without asking, besides the owner.
create table invited (
    room_id text not null references rooms on delete cascade,
    account_id text not null references accounts,
    co_host boolean not null default false,
    primary key (room_id, account_id)
);
create index on invited (account_id);

-- What somebody is follows from the login under which they came in.
alter table participants drop column role;
alter table participants
    -- Null for guests, and once that login is gone.
    add column login bytea references logins on delete set null,
    -- When the media room last had them, to within a minute. Guests can come back without asking for a while after it.
    add column seen_at timestamptz not null default now();
create index on participants (login);
-- What looking for the people of a room and for their sessions needs.
create index on participants (room_id);
create index on sessions (participant_id);

-- The one place that says who is what. A guest is everybody else, also without an account.
create function role_of(account text, room text) returns text language sql stable as $$
    select coalesce(
        (select 'host' from rooms where id = room and owner_id = account),
        (select case when co_host then 'co_host' else 'invited' end
         from invited where room_id = room and account_id = account),
        'guest')
$$;

-- Guests who ask to come in, from asking until they have joined.
create table entry_requests (
    -- What host and co-hosts name it by. Gives nothing.
    id text primary key,
    room_id text not null references rooms on delete cascade,
    -- The secret of whoever asks.
    token_hash bytea not null unique,
    -- Typed by whoever asks. Proves nothing.
    display_name text not null,
    login bytea references logins on delete set null,
    -- One that was taken back stays too, because it keeps its place for a minute like one that was refused.
    state text not null default 'waiting' check (state in ('waiting', 'let_in', 'refused', 'taken_back')),
    asked_at timestamptz not null default now(),
    -- The last sign of life of whoever asks.
    seen_at timestamptz not null default now(),
    -- When it was let in, refused or taken back.
    decided_at timestamptz
);
create index on entry_requests (room_id);
create index on entry_requests (login);

-- The one place that says who still waits: whoever has given a sign of life within 2 minutes, for an hour at most, and
-- is still a guest.
create view waiting_requests as
    select entry_requests.id, room_id, display_name, account_id, asked_at
    from entry_requests left join working_logins on working_logins.token_hash = login
    where state = 'waiting'
        and seen_at > now() - interval '2 minutes' and asked_at > now() - interval '1 hour'
        and role_of(account_id, room_id) = 'guest';

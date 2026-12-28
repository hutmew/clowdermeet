-- Accounts that people make for themselves, addresses that a mail has proven, and inviting by address.
alter table accounts drop column name_key;
-- When a mail has reached the person at this address. Null if nobody has shown that yet. Only a proven address gets a
-- new password by mail, and only it finds the invitations that wait for an address.
alter table accounts add column email_proven_at timestamptz;
-- Whoever is stopped has no role any more. To start the account again would give it back, and that needs no password.
update accounts set is_admin = false where disabled;

-- Addresses that accounts have given up. For 30 days, so that whoever runs the server can give one back.
create table former_addresses (
    account_id text not null references accounts,
    email text not null,
    proven_at timestamptz,
    left_at timestamptz not null default now()
);
create index on former_addresses (email);

create table server_settings (
    id boolean primary key default true check (id),
    registering text not null default 'link' check (registering in ('link', 'domains', 'anybody', 'nobody')),
    domains text[] not null default '{}'
);
insert into server_settings default values;

create table registration_links (
    id text primary key,
    token_hash bytea not null unique,
    -- The last four characters of the token, so that people can tell the links of the list apart.
    ending text not null,
    made_by text not null references accounts,
    created_at timestamptz not null default now(),
    expires_at timestamptz not null,
    max_uses integer not null check (max_uses > 0),
    uses integer not null default 0 check (uses between 0 and max_uses)
);
create view working_registration_links as
    select * from registration_links where expires_at > now() and uses < max_uses;

create table proofs (
    token_hash bytea primary key,
    purpose text not null check (purpose in ('register', 'reset', 'change')),
    email text not null,
    account_id text references accounts,
    link_id text references registration_links on delete set null,
    needs_code boolean not null,
    -- For a change that was begun without the password: only to prove the address that the account has.
    only_own_address boolean not null default false,
    code_hash bytea,
    tries integer not null default 0,
    proven_at timestamptz,
    created_at timestamptz not null default now(),
    expires_at timestamptz not null
);
create index on proofs (account_id);

alter table invited drop constraint invited_pkey;
alter table invited alter column account_id drop not null;
alter table invited
    add column id text,
    add column email text,
    add column added_at timestamptz not null default now(),
    add column came_at timestamptz;
update invited set id = replace(gen_random_uuid()::text, '-', ''), email = accounts.email, came_at = now()
    from accounts where accounts.id = account_id;
alter table invited alter column id set not null;
alter table invited add primary key (id);
alter table invited add unique (room_id, email);
-- Without an account it waits for whoever proves the address. Without an address its account has moved on, and somebody
-- else has the address now.
alter table invited add check (email is not null or account_id is not null);
create index on invited (email);

create or replace function role_of(account text, room text) returns text language sql stable as $$
    select coalesce(
        (select 'host' from rooms where id = room and owner_id = account),
        (select case when bool_or(co_host) then 'co_host' else 'invited' end
         from invited where room_id = room and account_id = account having count(*) > 0),
        'guest')
$$;

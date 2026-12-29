-- The services that administrators have set for the whole server on a page, and those that each account has set for the
-- meetings that it hosts. What .env sets is not in here.
create table service_settings (
    -- Null: for the whole server.
    account_id text references accounts on delete cascade,
    kind text not null check (kind in ('speech', 'summary')),
    -- 'elevenlabs' or 'azure', and 'anthropic', 'openai' or 'google'.
    service text not null,
    -- The name of the resource of Azure, out of which the server makes the address.
    resource text check ((resource is not null) = (service = 'azure')),
    -- Null: the usual one of the service.
    model text check (model is null or kind = 'summary'),
    -- Hours of audio or tokens, only for the whole server.
    per_day bigint check ((per_day is not null) = (account_id is null)),
    -- The key, sealed with a secret that is not in the database, for exactly what stands in this row beside it.
    sealed bytea not null,
    saved_at timestamptz not null default now(),
    unique nulls not distinct (account_id, kind)
);

-- Whose key it was made with, because no other one can delete it. Null: that of the whole server.
alter table service_leftovers
    add column account_id text references accounts on delete cascade,
    -- Which key that was: a hash of it and of the id. Null: one that .env has set, from before this was noted.
    add column made_with bytea;

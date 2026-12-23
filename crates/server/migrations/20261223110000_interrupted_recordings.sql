-- Recordings that broke off with people still in the room, as after a crash of the server.
alter table recordings
    add column interrupted boolean not null default false;

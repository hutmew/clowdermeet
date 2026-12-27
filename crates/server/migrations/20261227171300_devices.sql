-- Which device a login was given to, and which devices an account still knows.

-- The mark of the browser or the app, as in known_browsers. Null for logins from before. By this the next login of the
-- same device finds one that never arrived there: nobody has used that one, so its last_used_at is still its created_at.
alter table logins add column mark bytea;
create index on logins (mark);

-- When somebody last logged in to the account there. An account knows the last few only, and none from before its
-- password was set, because each of them may try passwords on its own count. Desktop apps are in this table too.
alter table known_browsers add column last_used_at timestamptz not null default now();

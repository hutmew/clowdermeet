//! What the media room shows next to people, and who may stay there.
//!
//! The media server says who is there and what it shows, the database says what is right. One task compares the
//! two and corrects the media server.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::Context;
use clowdermeet_protocol::{ParticipantAttributes, ParticipantId, RoomId};
use tracing::{info, warn};

use crate::App;

/// Keeps the media rooms as the database says, for as long as the server runs: the role next to every name is
/// true, and whoever has no right to be there any more goes.
///
/// `App::roles_changed` starts a round at once. Nothing depends on it, because the next one comes anyway.
pub async fn keep_roles(app: Arc<App>) {
    let mut trouble = Trouble::default();
    loop {
        correct_all(&app, &mut trouble).await;
        tokio::select! {
            () = app.roles_changed.notified() => {}
            () = tokio::time::sleep(app.config.timing.roles) => {}
        }
    }
}

async fn correct_all(app: &App, trouble: &mut Trouble) {
    let rooms = match app.within_patience(app.media.rooms()).await {
        Ok(rooms) => rooms,
        Err(error) => {
            trouble.begins(None, &error);
            // Nobody can be in a call that has no media server.
            app.inside().clear();
            return;
        }
    };
    trouble.is_over(None);
    let rooms: Vec<RoomId> = rooms.into_iter().map(|(room, _)| room).collect();
    app.inside().retain(|room, _| rooms.contains(room));
    trouble.keep(&rooms);
    for room in rooms {
        match correct(app, &room).await {
            Ok(()) => trouble.is_over(Some(&room)),
            Err(error) => trouble.begins(Some(&room), &error),
        }
    }
}

async fn correct(app: &App, room: &RoomId) -> anyhow::Result<()> {
    let shown = app.within_patience(app.media.occupants(room)).await?.people;
    app.inside().insert(room.clone(), shown.len());
    let people: Vec<ParticipantId> = shown.keys().cloned().collect();
    app.store.seen(&people).await?;
    let mut result = Ok(());
    for (person, role) in app.store.roles_in(room, &people).await? {
        let corrected = match role {
            None => {
                info!(%room, %person, "nothing lets this participant stay");
                app.within_patience(app.media.remove(room, &person)).await
            }
            Some(role) if shown.get(&person) != Some(&Some(role)) => {
                let attributes = ParticipantAttributes { role };
                let change = app.media.set_attributes(room, &person, &attributes);
                app.within_patience(change).await
            }
            Some(_) => Ok(()),
        };
        // The others too, whatever is the matter with this one.
        result = result.and(corrected);
    }
    result
}

/// What does not work at the moment, so that the log says so once and not at every round.
#[derive(Default)]
struct Trouble(HashSet<Option<RoomId>>);

impl Trouble {
    /// `room` is None if it is about all of them.
    fn begins(&mut self, room: Option<&RoomId>, error: &anyhow::Error) {
        if self.0.insert(room.cloned()) {
            warn!(?room, error = %format!("{error:#}"), "cannot keep the roles in the call up to date");
        }
    }

    fn is_over(&mut self, room: Option<&RoomId>) {
        if self.0.remove(&room.cloned()) {
            info!(?room, "the roles in the call are up to date again");
        }
    }

    fn keep(&mut self, rooms: &[RoomId]) {
        self.0
            .retain(|room| room.as_ref().is_none_or(|room| rooms.contains(room)));
    }
}

/// Has the media server refuse these participants, who have no session any more. `keep_roles` alone would find
/// them only after they have come in with a token that they still have, heard and recorded for a moment. Nobody
/// waits for this, and whoever gets in after all is found then.
pub fn turn_away(app: &Arc<App>, room: &RoomId, people: Vec<ParticipantId>) {
    let (app, room) = (app.clone(), room.clone());
    tokio::spawn(async move {
        for person in people {
            let removed = app.within_patience(app.media.remove(&room, &person)).await;
            if let Err(error) = removed {
                return warn!(%room, error = %format!("{error:#}"), "cannot turn everybody away");
            }
        }
    });
}

impl App {
    /// One question to the media server. It is not to hold up everything else if it does not answer.
    pub(crate) async fn within_patience<T>(
        &self,
        question: impl Future<Output = anyhow::Result<T>>,
    ) -> anyhow::Result<T> {
        tokio::time::timeout(self.config.timing.media_patience, question)
            .await
            .context("the media server takes too long")?
    }

    /// How many people are in each call, as the last round has found it.
    pub(crate) fn inside(&self) -> std::sync::MutexGuard<'_, HashMap<RoomId, usize>> {
        self.inside
            .lock()
            .expect("nothing panics while holding the numbers")
    }
}

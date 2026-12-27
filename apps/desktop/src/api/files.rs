//! The bytes of a recording's files.

use std::ops::Range;

use clowdermeet_protocol::{RecordingId, RoomId, SessionToken};
use reqwest::header::{CONTENT_RANGE, HeaderMap};
use reqwest::{Response, StatusCode};
use tokio::sync::mpsc;

use super::{Failure, unreachable};

/// The recordings of a room, and who asks for them.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RecordingsOf {
    pub room: RoomId,
    /// Of somebody who is in the call, or was in it. Without one the login alone counts.
    pub session: Option<SessionToken>,
}

/// One file of a recording, and who asks for it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FileOf {
    pub recording: RecordingId,
    pub name: String,
    /// The same as in `RecordingsOf`.
    pub session: Option<SessionToken>,
}

/// A part of a file, piece by piece. It reads on only while somebody takes the pieces. Dropping it ends the request.
pub struct FileStream {
    pieces: mpsc::Receiver<Piece>,
    /// How many bytes are still missing.
    left: u64,
}

pub type Piece = Result<Vec<u8>, Failure>;

impl FileStream {
    /// `length` is what the pieces have together.
    pub fn new(length: u64) -> (mpsc::Sender<Piece>, Self) {
        let (sender, pieces) = mpsc::channel(1);
        let left = length;
        (sender, Self { pieces, left })
    }

    /// None at the end. After a failure nothing comes any more, and one that ends too early fails.
    pub async fn next(&mut self) -> Option<Piece> {
        if self.left == 0 {
            return None;
        }
        let piece = self.pieces.recv().await;
        Some(self.count(piece))
    }

    /// The same for a thread that may wait.
    pub fn blocking_next(&mut self) -> Option<Piece> {
        if self.left == 0 {
            return None;
        }
        let piece = self.pieces.blocking_recv();
        Some(self.count(piece))
    }

    fn count(&mut self, piece: Option<Piece>) -> Piece {
        let piece = piece.unwrap_or(Err(Failure::Unreachable));
        let left = match &piece {
            Ok(bytes) => self.left.checked_sub(bytes.len() as u64),
            Err(_) => None,
        };
        self.left = left.unwrap_or(0);
        match (left, piece) {
            (None, Ok(_)) => Err(Failure::UnreadableAnswer),
            (_, piece) => piece,
        }
    }

    /// Of an answer to a question about this part of a file.
    pub(super) fn read(mut response: Response, part: &Range<u64>) -> Result<Self, Failure> {
        let is_part = response.status() == StatusCode::PARTIAL_CONTENT;
        if !is_part || part_in(response.headers()) != Some(part.clone()) {
            return Err(Failure::UnreadableAnswer);
        }
        let (pieces, stream) = Self::new(part.end - part.start);
        tokio::spawn(async move {
            loop {
                let piece = tokio::select! {
                    biased;
                    _ = pieces.closed() => return,
                    piece = response.chunk() => piece,
                };
                let piece = match piece {
                    Ok(Some(bytes)) => Ok(bytes.to_vec()),
                    Ok(None) => return,
                    Err(error) => Err(unreachable(error)),
                };
                if pieces.send(piece).await.is_err() {
                    return;
                }
            }
        });
        Ok(stream)
    }
}

/// Of `bytes 0-99/1234`.
fn part_in(headers: &HeaderMap) -> Option<Range<u64>> {
    let part = headers.get(CONTENT_RANGE)?.to_str().ok()?;
    let (part, _) = part.strip_prefix("bytes ")?.split_once('/')?;
    let (first, last) = part.split_once('-')?;
    Some(first.parse().ok()?..last.parse::<u64>().ok()?.checked_add(1)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_stream_is_whole_or_fails() {
        let piece = |length| Ok(vec![0; length]);
        let read = async |length, pieces: Vec<Piece>| {
            let (sender, mut stream) = FileStream::new(length);
            tokio::spawn(async move {
                for piece in pieces {
                    let _ = sender.send(piece).await;
                }
            });
            let mut read = Vec::new();
            while let Some(piece) = stream.next().await {
                read.push(piece.map(|bytes| bytes.len()));
            }
            read
        };
        assert_eq!(read(5, vec![piece(3), piece(2)]).await, [Ok(3), Ok(2)]);
        assert_eq!(read(0, vec![]).await, []);
        let too_early = read(5, vec![piece(3)]).await;
        assert_eq!(too_early, [Ok(3), Err(Failure::Unreachable)]);
        let too_much = read(5, vec![piece(3), piece(3)]).await;
        assert_eq!(too_much, [Ok(3), Err(Failure::UnreadableAnswer)]);
        let broken = read(5, vec![Err(Failure::Unreachable), piece(5)]).await;
        assert_eq!(broken, [Err(Failure::Unreachable)]);
    }

    #[test]
    fn the_part_that_an_answer_has() {
        let part = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(CONTENT_RANGE, value.parse().unwrap());
            part_in(&headers)
        };
        assert_eq!(part("bytes 0-99/1234"), Some(0..100));
        assert_eq!(part("bytes 100-100/*"), Some(100..101));
        assert_eq!(part("bytes */1234"), None);
        assert_eq!(part("0-99/1234"), None);
        assert_eq!(part_in(&HeaderMap::new()), None);
    }
}

//! What the person does when, and what they read.

use std::ops::Range;
use std::time::Duration;

use crate::measure::Parts;

/// Spoken by the computer in the role of the other side.
pub const FAR_TEXT: &str = "こちらはスタジオの外からお送りしています。川沿いの道は風が強くて、\
自転車の人が帽子を押さえながら走っています。橋の向こうでは、秋のお祭りの準備が始まりました。\
太鼓の練習の音が、ここまで聞こえてきます。屋台の人に話を聞くと、今年は焼きそばを三百人分用意する\
そうです。天気予報によると、週末は晴れて暖かくなる見込みです。電車で来る人は、北口から出ると\
会場まで歩いて五分ほどです。それでは、次のお便りを読んでみましょう。";

pub const NEAR_TEXT: &str = "今夜の放送は、駅前の小さなパン屋さんの話から始めます。\n\
朝の五時、まだ暗い道に、焼きたての匂いが流れてきます。\n\
店主は毎日、三十種類のパンを一人で焼くそうです。\n\
みなさんの町には、どんな朝の匂いがありますか。\n\
ぜひ番組まで教えてください。お便りをお待ちしています。";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Silence,
    FarOnly,
    Both,
    NearOnly,
}

impl Stage {
    pub fn far_speaks(self) -> bool {
        matches!(self, Self::FarOnly | Self::Both)
    }
}

/// How long each stage takes, in seconds.
#[derive(Clone, Copy)]
pub struct Script {
    pub silence: f32,
    pub far_only: f32,
    pub both: f32,
    pub near_only: f32,
}

impl Script {
    /// Under a minute, so that both ways and the reading of the instructions fit in three.
    pub const PERSON: Self = Self {
        silence: 3.0,
        far_only: 15.0,
        both: 22.0,
        near_only: 15.0,
    };

    pub fn stages(self) -> [(Stage, Duration); 4] {
        [
            (Stage::Silence, self.silence),
            (Stage::FarOnly, self.far_only),
            (Stage::Both, self.both),
            (Stage::NearOnly, self.near_only),
        ]
        .map(|(stage, seconds)| (stage, Duration::from_secs_f32(seconds)))
    }

    /// The parts to measure when the first stage begins at `start`. A person needs a moment to start
    /// reading, and the far voice is still in the room for a moment after it stops.
    pub fn parts(self, start: f32) -> Parts {
        let far_only = start + self.silence;
        let both = far_only + self.far_only;
        let near_only = both + self.both;
        let within = |start: f32, length: f32| -> Range<f32> { start + 1.0..start + length - 0.1 };
        Parts {
            silence: within(start, self.silence),
            far_only: within(far_only, self.far_only),
            both: within(both, self.both),
            near_only: within(near_only, self.near_only),
        }
    }
}

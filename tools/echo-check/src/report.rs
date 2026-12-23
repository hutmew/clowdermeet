//! What the numbers mean, in Japanese.

use crate::measure::{EchoWhileBoth, Findings, Loss, Voice};

/// Echo above this, against the voice, is heard clearly. Below it a voice that speaks at the same time
/// covers it.
const CLEAR: f32 = -25.0;
/// Echo below this is not even heard while nobody else speaks.
const GONE: f32 = -40.0;

/// How a conversation feels in which both speak at the same time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Talk {
    Open,
    Choppy,
    /// Only one side gets through at a time.
    OneAtATime,
}

impl From<Loss> for Talk {
    fn from(loss: Loss) -> Self {
        match loss.lost {
            ..0.1 => Self::Open,
            0.1..0.3 => Self::Choppy,
            _ => Self::OneAtATime,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Echo {
    Gone,
    Faint,
    Clear,
    /// Nothing clear was found, but it was not possible to look for everything.
    Unknown,
}

impl From<&Findings> for Echo {
    fn from(findings: &Findings) -> Self {
        match (findings.echo_left, findings.echo_while_both) {
            (CLEAR.., _) => Self::Clear,
            (_, Some(EchoWhileBoth::Measured(CLEAR..) | EchoWhileBoth::AtLeast(CLEAR..))) => {
                Self::Clear
            }
            (_, Some(EchoWhileBoth::AtLeast(_)) | None) => Self::Unknown,
            (GONE.., _) => Self::Faint,
            _ => Self::Gone,
        }
    }
}

pub fn describe(findings: &Findings) -> String {
    let mut lines = Vec::new();
    if let Some(echo) = findings.echo_in_microphone {
        lines.push(format!("マイクに入ったエコー: {}", against_voice(echo)));
        if echo < -30.0 {
            lines.push(
                "注意: スピーカーの音がほとんどマイクに入っていません。音量を上げて試してください"
                    .into(),
            );
        }
    }
    let echo = match findings.echo_left > findings.noise {
        true => against_voice(findings.echo_left),
        false => format!(
            "雑音に隠れて測れないほど小さい (雑音は{})",
            against_voice(findings.noise)
        ),
    };
    lines.push(format!("相手に届いたエコー、あなたが黙っている間: {echo}"));
    if let Some(echo) = findings.echo_while_both {
        let echo = match echo {
            EchoWhileBoth::Measured(level) => against_voice(level),
            EchoWhileBoth::AtLeast(level @ CLEAR..) => {
                format!("{}か、それより大きい", against_voice(level))
            }
            EchoWhileBoth::AtLeast(_) => {
                "測りきれませんでした。エコーが大きすぎるか、声の切れ目が足りません。\
スピーカーの音量を2、3段下げると測れることがあります"
                    .into()
            }
        };
        lines.push(format!("相手に届いたエコー、二人が話している間: {echo}"));
    }
    match &findings.voice {
        Ok(voice) => lines.extend(describe_voice(voice)),
        Err(reason) => lines.push(format!(
            "二人同時に話したときの声と、遅れ: 測れませんでした。{reason}。"
        )),
    }
    lines.push(format!("判定: {}", judge(findings)));
    lines.iter().map(|line| format!("  {line}\n")).collect()
}

fn describe_voice(voice: &Voice) -> Vec<String> {
    let mut lines = vec![format!(
        "二人同時に話したときに消えた声: {:.0}% (一人で話したときは {:.0}%)、残った声の大きさの変化 {:+.1} dB",
        voice.loss.lost * 100.0,
        voice.loss_alone.lost * 100.0,
        voice.loss.change,
    )];
    let echo = match voice.echo_delay_ms {
        Some(delay) => format!("スピーカーからマイクまで {delay:.0} ms"),
        None => "スピーカーからマイクまでは、エコーが小さくて不明".into(),
    };
    let delay = voice.delay_ms;
    lines.push(format!(
        "遅れ: マイクから相手側まで {delay:.0} ms (Mac の中の通話を含む)、{echo}"
    ));
    if !is_sound(voice) {
        lines.push(
            "注意: 一人で話したときの声も消えています。この回の数字は当てになりません".into(),
        );
    }
    lines
}

/// Without the far voice nothing should be lost.
fn is_sound(voice: &Voice) -> bool {
    voice.loss_alone.lost <= 0.1
}

fn against_voice(level: f32) -> String {
    match level > 0.0 {
        true => format!("声より {level:.0} dB 大きい"),
        false => format!("声より {:.0} dB 小さい", -level),
    }
}

fn judge(findings: &Findings) -> String {
    let echo = match Echo::from(findings) {
        Echo::Gone => "エコーはほとんど聞こえません。",
        Echo::Faint => "エコーがかすかに残ります。",
        Echo::Clear => "エコーがはっきり残ります。",
        Echo::Unknown => {
            "二人が話している間のエコーは分かりません。○○-sent.wav を聞いて確かめてください。"
        }
    };
    let voice = match findings.voice.as_ref().map(|voice| Talk::from(voice.loss)) {
        Ok(Talk::Open) => "相手の声にかぶせて話しても、声はほぼ全部届きます。",
        Ok(Talk::Choppy) => "相手の声にかぶせて話すと、声がところどころ途切れます。",
        Ok(Talk::OneAtATime) => {
            "相手の声にかぶせて話すと声の多くが消えるので、交互に話すしかありません。"
        }
        Err(_) => "相手の声にかぶせて話したときの声は分かりません。",
    };
    format!("{voice}{echo}")
}

/// Names a better way only if everything that matters was measured for both.
pub fn compare(webrtc: &Findings, macos: &Findings) -> String {
    let ways = [webrtc, macos];
    let [Some(a), Some(b)] = ways.map(|way| way.voice.as_ref().ok().filter(|it| is_sound(it)))
    else {
        return "かぶせて話したときの声が両方では測れていないので、どちらが良いとは言えません。"
            .into();
    };
    let lost = [a, b].map(|voice| voice.loss.lost * 100.0);
    let numbers = format!("消えた声は WebRTC {:.0}%、macOS {:.0}%", lost[0], lost[1]);
    let [
        Some(EchoWhileBoth::Measured(a)),
        Some(EchoWhileBoth::Measured(b)),
    ] = ways.map(|way| way.echo_while_both)
    else {
        return format!(
            "二人が話している間のエコーが両方では測れていないので、どちらが良いとは言えません ({numbers})。\
webrtc-sent.wav と macos-sent.wav を聞き比べてください。"
        );
    };
    let numbers = format!(
        "{numbers}。二人が話している間のエコーは、WebRTC では{}、macOS では{}",
        against_voice(a),
        against_voice(b)
    );
    let better = |[webrtc, macos]: [f32; 2], margin: f32| match webrtc - macos {
        difference if difference >= margin => Some("macOS の音声処理"),
        difference if difference <= -margin => Some("WebRTC の音声処理"),
        _ => None,
    };
    // Differences between echoes that nobody hears do not count.
    let found: Vec<(&str, &str)> = [
        ("声が消えにくいのは", better(lost, 10.0)),
        (
            "二人が話している間のエコーが小さいのは",
            better([a.max(CLEAR), b.max(CLEAR)], 6.0),
        ),
        (
            "あなたが黙っている間のエコーが小さいのは",
            better(ways.map(|way| way.echo_left.max(GONE)), 6.0),
        ),
    ]
    .into_iter()
    .filter_map(|(point, way)| Some((point, way?)))
    .collect();
    match &found[..] {
        [] => format!("差は小さいです ({numbers})。"),
        [(_, way), others @ ..] if others.iter().all(|(_, other)| other == way) => {
            format!("{way}のほうが良い結果です ({numbers})。")
        }
        _ => {
            let points: Vec<String> = (found.iter())
                .map(|(point, way)| format!("{point} {way}"))
                .collect();
            format!(
                "一長一短です。{}です ({numbers})。\
webrtc-sent.wav と macos-sent.wav を聞き比べてください。",
                points.join("、")
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::Unmeasurable;

    /// A way with an echo of `echo` dB while both speak.
    fn findings(echo: f32, lost: f32) -> Findings {
        let loss = |lost| Loss { lost, change: 0.0 };
        Findings {
            echo_left: -50.0,
            noise: -60.0,
            echo_in_microphone: Some(3.0),
            echo_while_both: Some(EchoWhileBoth::Measured(echo)),
            voice: Ok(Voice {
                echo_delay_ms: Some(40.0),
                delay_ms: 70.0,
                loss: loss(lost),
                loss_alone: loss(0.0),
            }),
        }
    }

    #[test]
    fn the_judgement_follows_the_worst_of_all_problems() {
        let good = judge(&findings(-29.0, 0.02));
        assert!(good.contains("ほぼ全部届きます") && good.contains("ほとんど聞こえません"));
        assert!(judge(&findings(-29.0, 0.62)).contains("交互に話すしかありません"));
        assert!(judge(&findings(-15.0, 0.02)).contains("はっきり残ります"));
        let mut echo_in_silence = findings(-29.0, 0.02);
        echo_in_silence.echo_left = -30.0;
        assert!(judge(&echo_in_silence).contains("かすかに残ります"));
        echo_in_silence.echo_left = -10.0;
        assert!(judge(&echo_in_silence).contains("はっきり残ります"));
    }

    #[test]
    fn an_echo_that_was_not_measured_is_not_called_gone() {
        let good = findings(-29.0, 0.02);
        let mut unknown = findings(-29.0, 0.02);
        for echo in [None, Some(EchoWhileBoth::AtLeast(-45.0))] {
            unknown.echo_while_both = echo;
            assert!(judge(&unknown).contains("エコーは分かりません"));
            for text in [compare(&unknown, &good), compare(&good, &unknown)] {
                assert!(text.contains("どちらが良いとは言えません"), "{text}");
            }
        }
        unknown.echo_while_both = Some(EchoWhileBoth::AtLeast(5.0));
        assert!(judge(&unknown).contains("はっきり残ります"));
    }

    #[test]
    fn a_voice_that_could_not_be_measured_is_not_judged() {
        let good = findings(-29.0, 0.0);
        let mut unknown = findings(-29.0, 0.0);
        unknown.voice = Err(Unmeasurable::NoMicrophone);
        assert!(judge(&unknown).contains("声は分かりません"));
        assert!(compare(&unknown, &good).contains("どちらが良いとは言えません"));
        let mut broken = findings(-29.0, 0.6);
        broken.voice.as_mut().unwrap().loss_alone.lost = 0.5;
        assert!(compare(&broken, &good).contains("どちらが良いとは言えません"));
    }

    #[test]
    fn a_loud_echo_is_reported_with_what_to_do() {
        let mut loud = findings(-29.0, 0.0);
        loud.echo_in_microphone = Some(15.0);
        loud.voice = Err(Unmeasurable::EchoCoversVoice);
        let text = describe(&loud);
        assert!(
            text.contains("マイクに入ったエコー: 声より 15 dB 大きい"),
            "{text}"
        );
        assert!(text.contains("音量を2、3段下げて、もう一度"), "{text}");
    }

    #[test]
    fn the_comparison_weighs_voice_and_echo() {
        let good = findings(-29.0, 0.05);
        let cuts = findings(-45.0, 0.6);
        let leaks = findings(8.0, 0.05);
        assert!(compare(&cuts, &good).contains("macOS の音声処理のほうが良い"));
        assert!(compare(&good, &cuts).contains("WebRTC の音声処理のほうが良い"));
        assert!(compare(&leaks, &good).contains("macOS の音声処理のほうが良い"));
        assert!(compare(&good, &good).contains("差は小さい"));
        let text = compare(&cuts, &leaks);
        assert!(text.contains("一長一短"), "{text}");
        assert!(
            text.contains("声が消えにくいのは macOS の音声処理"),
            "{text}"
        );
        assert!(text.contains("エコーが小さいのは WebRTC"), "{text}");
    }
}

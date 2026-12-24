//! Compares two ways to keep the far voice out of the microphone: WebRTC, which the desktop app uses
//! now, and the voice processing of macOS.
//!
//!     cargo run --release -p clowdermeet-echo-check
//!     cargo run --release -p clowdermeet-echo-check -- --devices
//!
//! The first form touches no audio device. It checks the measuring itself in a simulated room. The
//! second one is for a person: it plays a voice on the speakers and records the microphone.

use std::io::{BufRead as _, IsTerminal as _, Write as _};
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use anyhow::{Context as _, Result, bail, ensure};
use clowdermeet_echo_check::call::{Call, Missing, Way};
use clowdermeet_echo_check::devices::{Device, Direction, InputVolume, check_rate};
use clowdermeet_echo_check::measure::{EchoWhileBoth, Findings, Take, measure};
use clowdermeet_echo_check::report::{compare, describe};
use clowdermeet_echo_check::script::{FAR_TEXT, NEAR_TEXT, Script, Stage};
use clowdermeet_echo_check::simulation::{Canceller, Damage, Echo, Room, Trouble, rehearse};
use clowdermeet_echo_check::voice::{Pitch, speak, write};
use tokio::sync::watch;
use tokio::time::{Instant, sleep, sleep_until};

const USAGE: &str = "使い方: clowdermeet-echo-check [--devices]
  何も付けない  音声機器を使わずに、測り方そのものを検査します。
  --devices     実際のスピーカーとマイクで測ります。人が一度だけ実行します。約2分半。";

#[tokio::main]
async fn main() -> Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => simulated().await,
        ["--devices"] => with_devices().await,
        _ => bail!("{USAGE}"),
    }
}

async fn simulated() -> Result<()> {
    println!("音声機器は使いません。計算で作った部屋で、測り方そのものを検査します。\n");
    let far = speak(FAR_TEXT, Pitch::Normal)?;
    let person = speak(NEAR_TEXT, Pitch::Low)?;
    let room = |level, trouble| Room::new(&far, &person, Echo { level, trouble });

    println!("1. 分かっている害を与えて、その大きさを正しく言い当てるか (正解 → 測った値)");
    let mut wrong = 0;
    for (level, trouble, echo, echo_while_both, cut, delay_ms) in [
        (-6.0, None, 0.0, 0.0, 0.0, 0),
        (-6.0, None, -30.0, -10.0, 0.2, 70),
        (10.0, None, -40.0, -20.0, 0.6, 150),
        (6.0, Some(Trouble::Distortion), -40.0, 0.0, 0.0, 70),
        (0.0, Some(Trouble::Distortion), -20.0, -20.0, 0.4, 70),
        (0.0, Some(Trouble::Movement), -20.0, -10.0, 0.4, 70),
        (0.0, Some(Trouble::Drift), -20.0, -10.0, 0.4, 300),
    ] {
        let name = match trouble {
            None => "ふつうの部屋",
            Some(Trouble::Distortion) => "音が割れるスピーカー",
            Some(Trouble::Movement) => "読み始めに人が動く",
            Some(Trouble::Drift) => "別々の機器で時計がずれる",
        };
        let damage = Damage {
            echo,
            echo_while_both,
            cut,
            delay_ms,
        };
        let canceller = Canceller::known(damage);
        let take = rehearse(Script::PERSON, &far, room(level, trouble), canceller)?.take;
        let findings = measure(&take)?;
        let both = echo_while_both_of(&findings);
        let voice = findings.voice?;
        let (left, lost, delay) = (findings.echo_left, voice.loss.lost, voice.delay_ms);
        let right = (left - level - echo).abs() < 2.0
            && (both - level - echo_while_both).abs() < 4.0
            && (lost - cut).abs() < 0.05
            && (delay - delay_ms as f32).abs() < 3.0;
        wrong += u32::from(!right);
        println!(
            "  {} 残ったエコー {:4.0} → {left:5.1} dB   二人が話す間 {:4.0} → {both:5.1} dB   消えた声 {:3.0} → {:3.0}%   遅れ {delay_ms:3} → {delay:3.0} ms   {name}",
            if right { "合格" } else { "不合格" },
            level + echo,
            level + echo_while_both,
            cut * 100.0,
            lost * 100.0,
        );
    }

    println!("\n2. WebRTC のエコー除去を同じ部屋で測った参考値 (実機の結果ではありません)");
    for level in [-40.0, -20.0, -6.0, 0.0, 10.0] {
        let rehearsal = rehearse(
            Script::PERSON,
            &far,
            room(level, None),
            Canceller::web_rtc(),
        )?;
        let findings = measure(&rehearsal.take)?;
        let both = echo_while_both_of(&findings);
        let lost = findings.voice?.loss.lost;
        // The same with the voice as it really was instead of the one taken out of the microphone.
        let truth = measure(&Take {
            microphone: rehearsal.voice,
            far: vec![0.0; rehearsal.take.far.len()],
            ..rehearsal.take
        })?;
        println!(
            "  マイクのエコーが声より {level:+3.0} dB: 残ったエコー {:5.1} dB   二人が話す間 {both:5.1} dB (本当は {:5.1} dB)   消えた声 {:3.0}% (本当は {:3.0}%)",
            findings.echo_left,
            echo_while_both_of(&truth),
            lost * 100.0,
            truth.voice?.loss.lost * 100.0,
        );
    }

    println!("\n3. 実機と同じ通話と手順を、計算で作った部屋と人で通す (約40秒)");
    println!(
        "   正解: 残ったエコーは声より 36 dB 小さい、二人が話している間は 16 dB 小さい、消えた声 30%\n"
    );
    let script = Script {
        silence: 3.0,
        far_only: 10.0,
        both: 16.0,
        near_only: 10.0,
    };
    let canceller = Canceller::known(Damage {
        echo: -30.0,
        echo_while_both: -10.0,
        cut: 0.3,
        delay_ms: 0,
    });
    let way = Way::Simulated(room(-6.0, None), canceller);
    let take = perform(way, far, script).await?;
    let findings = measure(&take)?;
    println!("\n■ 計算で作った部屋\n{}", describe(&findings));
    let both = echo_while_both_of(&findings);
    let lost = findings.voice?.loss.lost;
    let right = (findings.echo_left + 36.0).abs() < 2.0
        && (both + 16.0).abs() < 4.0
        // The call blurs the edges of the cuts, and never twice in the same way.
        && (lost - 0.3).abs() < 0.07;
    wrong += u32::from(!right);
    save(&take, "simulated", &folder()?)?;
    ensure!(
        wrong == 0,
        "{wrong} 件が正解から外れました。測り方を信用しないでください"
    );
    println!("測り方の検査はすべて合格です。");
    Ok(())
}

/// Not a number if it could not be measured, which is never right.
fn echo_while_both_of(findings: &Findings) -> f32 {
    match findings.echo_while_both {
        Some(EchoWhileBoth::Measured(level)) => level,
        Some(EchoWhileBoth::AtLeast(_)) | None => f32::NAN,
    }
}

async fn with_devices() -> Result<()> {
    ensure!(
        std::io::stdin().is_terminal(),
        "--devices は、人がターミナルで実行するためのものです"
    );
    let microphone = Device::default(Direction::Input)?;
    check_rate(microphone.rate()?)?;
    let speakers = Device::default(Direction::Output)?;
    let volume = match speakers.volume(Direction::Output) {
        Some(volume) => format!("音量 {:.0}%", volume * 100.0),
        None => "音量は不明".into(),
    };
    println!("このテストは、スピーカーから人の声を流し、マイクを録音します。約2分半かかります。");
    println!("録音はこの Mac の中だけに残り、どこにも送りません。\n");
    println!("  スピーカー: {} ({volume})", speakers.name()?);
    println!("  マイク:     {}\n", microphone.name()?);
    println!("始める前に:");
    println!("  ・イヤホンではなく、いつも使うスピーカーといつもの音量にしてください。");
    println!("  ・静かな部屋で、いつもの距離に座ってください。");
    println!("  ・ほかの音楽や通話は止めてください。");
    println!("  ・声に出して読む文は次のとおりです。一度目を通してください。\n");
    println!("{}\n", quoted(NEAR_TEXT));
    println!("手順は二回くり返します。一回目は WebRTC、二回目は macOS の音声処理です。");
    println!(
        "結果に「測れませんでした」と出ることがあります。スピーカーの音が大きいと起きやすく、"
    );
    println!("その行に、次にどうすればよいかが書いてあります。\n");
    print!("始めてよければ「はい」と入力して Enter を押してください: ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer)?;
    if answer.trim() != "はい" {
        println!("何もせずに終わります。");
        return Ok(());
    }
    let input_volume = InputVolume::remember();
    tokio::select! {
        result = both_ways(input_volume.as_ref()) => result,
        _ = tokio::signal::ctrl_c() => bail!("中断しました"),
    }
}

async fn both_ways(input_volume: Option<&InputVolume>) -> Result<()> {
    let far = speak(FAR_TEXT, Pitch::Normal)?;
    let folder = folder()?;
    let ways = [
        ("A: WebRTC (今のデスクトップアプリ)", "webrtc", Way::WebRtc),
        ("B: macOS の音声処理", "macos", Way::MacOs),
    ];
    let mut results = Vec::new();
    for (number, (title, name, way)) in (1..).zip(ways) {
        println!("\n===== {number}回目 / 2回 =====");
        sleep(Duration::from_secs(3)).await;
        // One way that fails must not cost the result of the other.
        let result = match perform(way, far.clone(), Script::PERSON).await {
            Ok(take) => {
                save(&take, name, &folder)?;
                measure(&take).map_err(Into::into)
            }
            Err(error) => Err(error),
        };
        // The other way would only wait for the same microphone.
        let no_microphone = (result.as_ref().err())
            .is_some_and(|error| error.downcast_ref() == Some(&Missing::Microphone));
        if let Some((before, now)) = input_volume.and_then(InputVolume::restore) {
            println!(
                "この方式がマイクの入力音量を {:.0}% から {:.0}% に変えたので、元に戻しました。",
                before * 100.0,
                now * 100.0,
            );
        }
        results.push((title, result));
        if no_microphone {
            break;
        }
    }

    println!("\n===== 結果 =====");
    for (title, result) in &results {
        match result {
            Ok(findings) => println!("\n■ {title}\n{}", describe(findings)),
            Err(error) => println!("\n■ {title}\n  測れませんでした: {error:#}\n"),
        }
    }
    let findings: Vec<&Findings> = results.iter().flat_map(|(_, result)| result).collect();
    if let [webrtc, macos] = findings[..] {
        println!("まとめ: {}", compare(webrtc, macos));
        println!("一つの部屋で一回測った結果です。音量や座る位置を変えると変わります。");
    }
    if folder.exists() {
        println!("\n録音を聞けます: {}", folder.display());
        println!("  ○○-sent.wav が、相手に聞こえた音です。");
    }
    Ok(())
}

/// Leads the person through one test.
async fn perform(way: Way, far: Vec<f32>, script: Script) -> Result<Take> {
    let (stage, watched) = watch::channel(Stage::Silence);
    let call = Call::start(way, far, watched).await?;
    wait_until_running(|| call.missing()).await?;
    if let Some(error) = call.no_microphone() {
        println!("マイクの生の音を別に録れないので、一部は測れません: {error:#}");
    }
    let begin = Instant::now();
    let parts = script.parts((begin.into_std() - call.zero).as_secs_f32());
    let mut end = begin;
    for (next, duration) in script.stages() {
        stage.send_replace(next);
        match next {
            Stage::Silence => println!("\n【1】声を出さずに待ってください。まもなく声が流れます。"),
            Stage::FarOnly => println!("     声が流れています。まだ黙っていてください。"),
            Stage::Both => println!(
                "\n【2】今すぐ読んでください。流れる声は気にせず、終わったら最初から繰り返してください。\n\n{}\n",
                quoted(NEAR_TEXT)
            ),
            Stage::NearOnly => {
                println!(
                    "\n【3】流れる声が止まりました。同じ文を、もう一度最初から読んでください。"
                )
            }
        }
        end += duration;
        for left in (5..duration.as_secs()).rev().filter(|left| left % 5 == 0) {
            sleep_until(end - Duration::from_secs(left)).await;
            println!("     あと {left} 秒");
        }
        sleep_until(end).await;
    }
    println!("\n     そこまでです。ありがとうございます。");
    Ok(call.finish(parts))
}

async fn wait_until_running(missing: impl Fn() -> Option<Missing>) -> Result<(), Missing> {
    let start = Instant::now();
    let mut told = false;
    while let Some(missing) = missing() {
        let limit = match missing {
            Missing::Microphone => Duration::from_secs(30),
            Missing::Connection | Missing::Speakers => Duration::from_secs(10),
        };
        if start.elapsed() > limit {
            return Err(missing);
        }
        // Said early, so that nobody wonders what the test is waiting for or stops it without having
        // read the reason.
        if missing == Missing::Microphone && !told && start.elapsed() > Duration::from_secs(2) {
            told = true;
            println!("{missing}。\n{} 秒まで待ちます。", limit.as_secs());
        }
        sleep(Duration::from_millis(50)).await;
    }
    Ok(())
}

fn quoted(text: &str) -> String {
    let lines: Vec<String> = text.lines().map(|line| format!("    {line}")).collect();
    lines.join("\n")
}

/// Where the recordings of this run go. Git ignores it.
fn folder() -> Result<PathBuf> {
    let now = Command::new("/bin/date").arg("+%Y%m%d-%H%M%S").output()?;
    let name = String::from_utf8(now.stdout)?;
    Ok(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/output")).join(name.trim()))
}

fn save(take: &Take, name: &str, folder: &std::path::Path) -> Result<()> {
    std::fs::create_dir_all(folder).context("output folder")?;
    write(&folder.join(format!("{name}-far.wav")), &take.far)?;
    write(
        &folder.join(format!("{name}-microphone.wav")),
        &take.microphone,
    )?;
    write(&folder.join(format!("{name}-sent.wav")), &take.sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_silent_microphone_is_given_up_with_the_reason() {
        let start = Instant::now();
        let reason = wait_until_running(|| Some(Missing::Microphone)).await;
        assert_eq!(reason, Err(Missing::Microphone));
        assert!(start.elapsed() < Duration::from_secs(31));
        assert!(
            Missing::Microphone
                .to_string()
                .contains("プライバシーとセキュリティ")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_permission_that_is_given_late_is_enough() {
        let start = Instant::now();
        let asked = || (start.elapsed() < Duration::from_secs(20)).then_some(Missing::Microphone);
        assert_eq!(wait_until_running(asked).await, Ok(()));
    }
}

//! The measuring against rooms and cancellers whose truth is known.

use std::sync::LazyLock;

use clowdermeet_echo_check::measure::{
    EchoWhileBoth, Findings, RATE, Take, Unmeasurable, Voice, measure,
};
use clowdermeet_echo_check::script::{FAR_TEXT, NEAR_TEXT, Script};
use clowdermeet_echo_check::simulation::{
    Canceller, Damage, Echo, Rehearsal, Room, Trouble, rehearse,
};
use clowdermeet_echo_check::voice::{Pitch, speak};

static VOICES: LazyLock<(Vec<f32>, Vec<f32>)> = LazyLock::new(|| {
    let far = speak(FAR_TEXT, Pitch::Normal).unwrap();
    (far, speak(NEAR_TEXT, Pitch::Low).unwrap())
});

fn test(level: f32, trouble: Option<Trouble>, canceller: Canceller) -> Rehearsal {
    let (far, person) = &*VOICES;
    let room = Room::new(far, person, Echo { level, trouble });
    rehearse(Script::PERSON, far, room, canceller).unwrap()
}

/// 30 dB less echo, but only 10 dB while both speak, and a fifth of the voice cut.
fn known() -> Canceller {
    Canceller::known(Damage {
        echo: -30.0,
        echo_while_both: -10.0,
        cut: 0.2,
        delay_ms: 70,
    })
}

/// Leaves the voice alone and changes the echo by as many dB, whoever speaks.
fn perfect(echo: f32) -> Canceller {
    Canceller::known(Damage {
        echo,
        echo_while_both: echo,
        cut: 0.0,
        delay_ms: 0,
    })
}

fn voice(findings: Findings) -> Voice {
    findings.voice.unwrap()
}

/// None if some kinds of echo could not be looked for.
fn echo_while_both(findings: &Findings) -> Option<f32> {
    match findings.echo_while_both? {
        EchoWhileBoth::Measured(level) => Some(level),
        EchoWhileBoth::AtLeast(_) => None,
    }
}

/// With the voice as it was, which nobody could record in a real room.
fn truth(rehearsal: Rehearsal) -> Findings {
    let take = Take {
        microphone: rehearsal.voice,
        far: vec![0.0; rehearsal.take.far.len()],
        ..rehearsal.take
    };
    measure(&take).unwrap()
}

// Without optimization these take minutes instead of seconds.

#[test]
#[cfg_attr(debug_assertions, ignore = "run it with --release")]
fn known_damage_is_found_although_the_room_is_difficult() {
    for (level, trouble) in [
        (0.0, None),
        (0.0, Some(Trouble::Distortion)),
        (0.0, Some(Trouble::Movement)),
        (-6.0, Some(Trouble::Drift)),
    ] {
        let findings = measure(&test(level, trouble, known()).take).unwrap();
        let left = findings.echo_left - (level - 30.0);
        assert!(left.abs() < 2.0, "{trouble:?}: echo is off by {left}");
        let both = echo_while_both(&findings).unwrap() - (level - 10.0);
        assert!(both.abs() < 4.0, "{trouble:?}: echo is off by {both}");
        let before = findings.echo_in_microphone.unwrap() - level;
        assert!(before.abs() < 2.0, "{trouble:?}: echo is off by {before}");
        let voice = voice(findings);
        assert!(
            (voice.loss.lost - 0.2).abs() < 0.04,
            "{trouble:?}: {voice:?}"
        );
        assert!(voice.loss_alone.lost < 0.01, "{trouble:?}: {voice:?}");
        assert!(
            (voice.delay_ms - 70.0).abs() < 3.0,
            "{trouble:?}: {voice:?}"
        );
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "run it with --release")]
fn echo_that_nobody_removes_is_not_taken_for_a_lost_voice() {
    for (level, trouble) in [(6.0, Some(Trouble::Drift)), (15.0, None)] {
        let findings = measure(&test(level, trouble, perfect(0.0)).take).unwrap();
        let both = echo_while_both(&findings).unwrap() - level;
        assert!(both.abs() < 4.0, "{trouble:?}: echo is off by {both}");
        let voice = voice(findings);
        assert!(voice.loss.lost < 0.01, "{trouble:?}: {voice:?}");
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "run it with --release")]
fn a_canceller_that_works_is_not_blamed_for_echo() {
    for (level, trouble) in [
        (-35.0, None),
        (-25.0, Some(Trouble::Drift)),
        (-14.0, Some(Trouble::Drift)),
        (-6.0, None),
    ] {
        let findings = measure(&test(level, trouble, perfect(-30.0)).take).unwrap();
        let both = echo_while_both(&findings).unwrap();
        assert!(both < -25.0, "{both} at {level}, {trouble:?}");
    }
}

/// Like an echo that a canceller has bent out of shape: nothing in the microphone looks like it.
#[test]
#[cfg_attr(debug_assertions, ignore = "run it with --release")]
fn an_echo_in_another_shape_is_noticed() {
    let mut take = test(0.0, Some(Trouble::Movement), perfect(-40.0)).take;
    let start = (take.parts.both.start * RATE as f32) as usize;
    let end = (take.parts.near_only.start * RATE as f32) as usize;
    let late = RATE * 3 / 10;
    for at in start..end {
        take.sent[at] += 0.1 * take.far[at - late];
    }
    // The far voice has -20 dB, the near one -26.
    let both = echo_while_both(&measure(&take).unwrap()).unwrap();
    assert!((both + 14.0).abs() < 4.0, "{both}");
}

/// It looks perfect while only one person speaks.
#[test]
#[cfg_attr(debug_assertions, ignore = "run it with --release")]
fn a_canceller_that_gives_up_while_both_speak_is_noticed() {
    for (level, trouble, echo_while_both) in [
        (-6.0, Trouble::Movement, 0.0),
        (6.0, Trouble::Distortion, 0.0),
        // Too loud to find the pauses of the voice.
        (10.0, Trouble::Drift, -20.0),
        (15.0, Trouble::Distortion, 0.0),
    ] {
        let gives_up = Canceller::known(Damage {
            echo: -40.0,
            echo_while_both,
            cut: 0.0,
            delay_ms: 70,
        });
        let findings = measure(&test(level, Some(trouble), gives_up).take).unwrap();
        assert!(findings.echo_left < level - 38.0);
        let (EchoWhileBoth::Measured(both) | EchoWhileBoth::AtLeast(both)) =
            findings.echo_while_both.unwrap();
        let both = both - (level + echo_while_both);
        assert!(both.abs() < 4.0, "{trouble:?}: echo is off by {both}");
    }
}

/// WebRTC has to learn the room again after the person has moved. That takes about a second.
#[test]
#[cfg_attr(debug_assertions, ignore = "run it with --release")]
fn a_short_burst_of_echo_is_noticed() {
    for level in [0.0, 10.0] {
        let rehearsal = test(level, Some(Trouble::Movement), Canceller::web_rtc());
        let findings = measure(&rehearsal.take).unwrap();
        let found = echo_while_both(&findings).unwrap();
        let truth = echo_while_both(&truth(rehearsal)).unwrap();
        println!(
            "echo {found:.0}, in truth {truth:.0}, alone {:.0}",
            findings.echo_left
        );
        assert!(truth > -20.0, "there is no burst");
        assert!((found - truth).abs() < 5.0, "{found} instead of {truth}");
    }
}

/// The jitter buffer at the other end leaves out sound or repeats it to change its delay.
#[test]
#[cfg_attr(debug_assertions, ignore = "run it with --release")]
fn a_delay_that_changes_is_not_taken_for_a_lost_voice() {
    let mut take = test(0.0, None, known()).take;
    for (second, milliseconds) in [(21, 15), (26, 40), (31, 10), (36, 25)] {
        let (at, length) = (second * RATE, milliseconds * RATE / 1000);
        let again = take.sent[at - length..at].to_vec();
        take.sent.splice(at..at, again);
        take.sent.drain(at + 2 * RATE..at + 2 * RATE + length / 2);
    }
    let findings = measure(&take).unwrap();
    let both = echo_while_both(&findings).unwrap();
    assert!((both + 10.0).abs() < 4.0, "{findings:?}");
    let voice = voice(findings);
    assert!((voice.loss.lost - 0.2).abs() < 0.04, "{voice:?}");
}

/// The computer was busy for a moment, and the call takes seconds to make up for it.
#[test]
#[cfg_attr(debug_assertions, ignore = "run it with --release")]
fn a_call_that_stalls_is_not_taken_for_a_lost_voice() {
    let mut take = test(0.0, None, known()).take;
    let (at, length) = (28 * RATE, RATE / 4);
    take.sent.splice(at..at, vec![0.0; length]);
    take.sent.drain(at + 5 * RATE..at + 5 * RATE + length);
    let voice = voice(measure(&take).unwrap());
    assert!((voice.loss.lost - 0.2).abs() < 0.04, "{voice:?}");
}

#[test]
#[cfg_attr(debug_assertions, ignore = "run it with --release")]
fn webrtc_is_measured_as_if_the_voice_were_known() {
    let rehearsal = test(0.0, None, Canceller::web_rtc());
    let found = voice(measure(&rehearsal.take).unwrap()).loss.lost;
    let truth = voice(truth(rehearsal)).loss.lost;
    println!("lost {found:.2}, in truth {truth:.2}");
    assert!((found - truth).abs() < 0.04, "{found} instead of {truth}");
    assert!(truth > 0.3, "the test would also pass if nothing was lost");
}

#[test]
#[cfg_attr(debug_assertions, ignore = "run it with --release")]
fn an_echo_that_hides_the_voice_is_not_turned_into_a_number() {
    let findings = measure(&test(10.0, Some(Trouble::Drift), known()).take).unwrap();
    assert!((findings.echo_in_microphone.unwrap() - 10.0).abs() < 2.0);
    let reason = findings.voice.unwrap_err();
    assert_eq!(reason, Unmeasurable::EchoCoversVoice);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "run it with --release")]
fn a_person_who_does_not_read_along_is_told_so() {
    let Rehearsal { mut take, voice } = test(-6.0, None, perfect(0.0));
    let near_only = (take.parts.near_only.start * RATE as f32) as usize;
    for at in 0..near_only {
        take.microphone[at] -= voice[at];
        take.sent[at] -= voice[at];
    }
    let reason = measure(&take).unwrap().voice.unwrap_err();
    assert_eq!(reason, Unmeasurable::TooLittleVoice);
}

#[test]
fn a_missing_microphone_still_leaves_the_echo() {
    let mut take = test(0.0, None, known()).take;
    take.microphone.clear();
    let findings = measure(&take).unwrap();
    assert!((findings.echo_left + 30.0).abs() < 2.0);
    assert_eq!(findings.echo_while_both, None);
    assert_eq!(findings.voice.unwrap_err(), Unmeasurable::NoMicrophone);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "run it with --release")]
fn a_far_voice_that_breaks_off_is_no_reason_to_crash() {
    let mut take = test(0.0, None, known()).take;
    take.far.truncate(2 * RATE);
    let findings = measure(&take).unwrap();
    assert!((findings.echo_left + 30.0).abs() < 2.0);
}

#[test]
fn a_person_who_says_nothing_is_noticed() {
    let mut take = test(0.0, None, known()).take;
    take.sent.fill(0.0);
    assert_eq!(measure(&take).unwrap_err(), Unmeasurable::NoVoice);
}

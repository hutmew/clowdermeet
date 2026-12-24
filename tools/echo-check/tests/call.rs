//! The call and the script as a person goes through them, with a simulated room instead of devices.

use std::time::Duration;

use clowdermeet_echo_check::call::{Call, Way};
use clowdermeet_echo_check::measure::{EchoWhileBoth, measure};
use clowdermeet_echo_check::script::{FAR_TEXT, NEAR_TEXT, Script, Stage};
use clowdermeet_echo_check::simulation::{Canceller, Damage, Echo, Room};
use clowdermeet_echo_check::voice::{Pitch, speak};
use tokio::sync::watch;

/// Takes 25 s, because the call runs at the speed of the clock.
#[tokio::test(flavor = "multi_thread")]
async fn known_damage_is_found_at_the_other_end_of_a_call() {
    let far = speak(FAR_TEXT, Pitch::Normal).unwrap();
    let person = speak(NEAR_TEXT, Pitch::Low).unwrap();
    let echo = Echo {
        level: 0.0,
        trouble: None,
    };
    let canceller = Canceller::known(Damage {
        echo: -30.0,
        echo_while_both: -10.0,
        cut: 0.3,
        delay_ms: 0,
    });
    let way = Way::Simulated(Room::new(&far, &person, echo), canceller);
    let (stage, watched) = watch::channel(Stage::Silence);
    let call = Call::start(way, far, watched).await.unwrap();
    let connected = async {
        while call.missing().is_some() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), connected)
        .await
        .unwrap();

    let script = Script {
        silence: 2.0,
        far_only: 6.0,
        both: 10.0,
        near_only: 6.0,
    };
    let parts = script.parts(call.zero.elapsed().as_secs_f32());
    for (next, duration) in script.stages() {
        stage.send_replace(next);
        tokio::time::sleep(duration).await;
    }
    let findings = measure(&call.finish(parts)).unwrap();
    println!("{findings:?}");
    assert!((findings.echo_left + 30.0).abs() < 2.5);
    let Some(EchoWhileBoth::Measured(both)) = findings.echo_while_both else {
        panic!("{findings:?}");
    };
    assert!((both + 10.0).abs() < 4.0);
    let voice = findings.voice.unwrap();
    assert!((voice.loss.lost - 0.3).abs() < 0.07);
    assert!((10.0..300.0).contains(&voice.delay_ms));
    let echo_delay = voice.echo_delay_ms.unwrap();
    assert!((echo_delay - 40.0).abs() < 3.0);
}

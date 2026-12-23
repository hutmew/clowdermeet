//! The real microphone and speakers, through audio units of macOS. Only `--devices` leads here.

use std::ffi::c_void;
use std::ptr::{NonNull, null, null_mut};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use anyhow::{Context as _, Result, ensure};
use objc2_audio_toolbox::*;
use objc2_core_audio::*;
use objc2_core_audio_types::*;
use objc2_core_foundation::{CFRetained, CFString};

use crate::call::{Outgoing, Speaker, Tape};
use crate::measure::RATE;

/// A running audio unit. It stops when this is dropped.
pub struct Unit {
    unit: AudioUnit,
    /// From a box. The callbacks of the unit use it on their own thread.
    handlers: *mut Handlers,
}

struct Handlers {
    unit: AudioUnit,
    speaker: Option<Arc<Mutex<Speaker>>>,
    microphone: Heard,
    buffer: Vec<f32>,
}

/// Where the sound of the microphone goes.
enum Heard {
    Tape(Arc<Mutex<Tape>>),
    Call(Outgoing),
}

// SAFETY: the unit may be used from any thread, and only its own audio thread runs the callbacks.
unsafe impl Send for Unit {}

const SPEAKER: AudioUnitElement = 0;
const MICROPHONE: AudioUnitElement = 1;

impl Unit {
    /// The voice processing of macOS between the default microphone and speakers. It knows the echo
    /// because it plays the far voice itself.
    pub fn voice_processing(speaker: Arc<Mutex<Speaker>>, microphone: Outgoing) -> Result<Self> {
        let microphone = Heard::Call(microphone);
        let unit = Self::new(
            kAudioUnitSubType_VoiceProcessingIO,
            Some(speaker),
            microphone,
        )?;
        // Apple's headers say that this unit does input as well as output, but not whether it wants
        // to be told. A refusal is no problem, and a silent side is noticed before the test begins.
        for (scope, side) in [
            (kAudioUnitScope_Input, MICROPHONE),
            (kAudioUnitScope_Output, SPEAKER),
        ] {
            let _ = unit.set(kAudioOutputUnitProperty_EnableIO, scope, side, &1u32);
        }
        unit.set_format(kAudioUnitScope_Input, SPEAKER)?;
        unit.set_format(kAudioUnitScope_Output, MICROPHONE)?;
        unit.listen()?;
        unit.start()
    }

    /// The default microphone as it is, next to whoever else uses it.
    pub fn microphone(tape: Arc<Mutex<Tape>>) -> Result<Self> {
        let device = Device::default(Direction::Input)?;
        check_rate(device.rate()?)?;
        let unit = Self::new(kAudioUnitSubType_HALOutput, None, Heard::Tape(tape))?;
        unit.set(
            kAudioOutputUnitProperty_EnableIO,
            kAudioUnitScope_Input,
            MICROPHONE,
            &1u32,
        )?;
        unit.set(
            kAudioOutputUnitProperty_EnableIO,
            kAudioUnitScope_Output,
            SPEAKER,
            &0u32,
        )?;
        unit.set(
            kAudioOutputUnitProperty_CurrentDevice,
            kAudioUnitScope_Global,
            0,
            &device.0,
        )?;
        unit.set_format(kAudioUnitScope_Output, MICROPHONE)?;
        unit.listen()?;
        unit.start()
    }

    fn new(kind: u32, speaker: Option<Arc<Mutex<Speaker>>>, microphone: Heard) -> Result<Self> {
        let component = find(kind)?;
        let mut unit: AudioUnit = null_mut();
        // SAFETY: the component exists, and `unit` outlives the call.
        check("create", unsafe {
            AudioComponentInstanceNew(component, NonNull::from(&mut unit))
        })?;
        let plays = speaker.is_some();
        let handlers = Box::into_raw(Box::new(Handlers {
            unit,
            speaker,
            microphone,
            buffer: Vec::with_capacity(8192),
        }));
        let unit = Self { unit, handlers };
        if plays {
            let render = unit.callback(play);
            unit.set(
                kAudioUnitProperty_SetRenderCallback,
                kAudioUnitScope_Input,
                SPEAKER,
                &render,
            )?;
        }
        Ok(unit)
    }

    fn callback(&self, function: Callback) -> AURenderCallbackStruct {
        AURenderCallbackStruct {
            inputProc: Some(function),
            inputProcRefCon: self.handlers.cast(),
        }
    }

    fn listen(&self) -> Result<()> {
        let input = self.callback(record);
        self.set(
            kAudioOutputUnitProperty_SetInputCallback,
            kAudioUnitScope_Global,
            0,
            &input,
        )
    }

    fn set_format(&self, scope: AudioUnitScope, element: AudioUnitElement) -> Result<()> {
        self.set(kAudioUnitProperty_StreamFormat, scope, element, &format())
    }

    fn set<T>(&self, property: u32, scope: u32, element: u32, value: &T) -> Result<()> {
        // SAFETY: the unit exists, and every caller passes the type that the property wants.
        check("set a property", unsafe {
            let value: *const T = value;
            AudioUnitSetProperty(
                self.unit,
                property,
                scope,
                element,
                value.cast(),
                size_of::<T>() as u32,
            )
        })
        .with_context(|| format!("property {property}"))
    }

    fn start(self) -> Result<Self> {
        // SAFETY: the unit exists.
        check("initialize", unsafe { AudioUnitInitialize(self.unit) })?;
        // SAFETY: as above.
        check("start", unsafe { AudioOutputUnitStart(self.unit) })?;
        Ok(self)
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        // SAFETY: the unit exists. Once it is gone nothing uses the handlers any more, and they came
        // from a box.
        unsafe {
            AudioOutputUnitStop(self.unit);
            AudioUnitUninitialize(self.unit);
            AudioComponentInstanceDispose(self.unit);
            drop(Box::from_raw(self.handlers));
        }
    }
}

/// Looks the unit up without creating it.
fn find(kind: u32) -> Result<AudioComponent> {
    let wanted = AudioComponentDescription {
        componentType: kAudioUnitType_Output,
        componentSubType: kind,
        componentManufacturer: kAudioUnitManufacturer_Apple,
        componentFlags: 0,
        componentFlagsMask: 0,
    };
    // SAFETY: `wanted` outlives the call.
    let component = unsafe { AudioComponentFindNext(null_mut(), NonNull::from(&wanted)) };
    ensure!(!component.is_null(), "macOS has no audio unit {kind:#x}");
    Ok(component)
}

/// One channel of 32 bit floats.
fn format() -> AudioStreamBasicDescription {
    AudioStreamBasicDescription {
        mSampleRate: RATE as f64,
        mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
        mBytesPerPacket: 4,
        mFramesPerPacket: 1,
        mBytesPerFrame: 4,
        mChannelsPerFrame: 1,
        mBitsPerChannel: 32,
        mReserved: 0,
    }
}

type OSStatus = i32;

type Callback = unsafe extern "C-unwind" fn(
    NonNull<c_void>,
    NonNull<AudioUnitRenderActionFlags>,
    NonNull<AudioTimeStamp>,
    u32,
    u32,
    *mut AudioBufferList,
) -> OSStatus;

/// The unit wants sound for the speakers.
unsafe extern "C-unwind" fn play(
    handlers: NonNull<c_void>,
    _flags: NonNull<AudioUnitRenderActionFlags>,
    time: NonNull<AudioTimeStamp>,
    _bus: u32,
    count: u32,
    buffers: *mut AudioBufferList,
) -> OSStatus {
    // SAFETY: `handlers` lives as long as the unit. The unit hands over one buffer with room for
    // `count` samples, because the format has one channel.
    let (speaker, sound, time) = unsafe {
        let data = (*buffers).mBuffers[0].mData.cast::<f32>();
        let sound = std::slice::from_raw_parts_mut(data, count as usize);
        (
            &(*handlers.cast::<Handlers>().as_ptr()).speaker,
            sound,
            time.as_ref(),
        )
    };
    if let Some(speaker) = speaker {
        speaker.lock().unwrap().play(moment(time), sound);
    }
    0
}

/// The unit has sound from the microphone.
unsafe extern "C-unwind" fn record(
    handlers: NonNull<c_void>,
    flags: NonNull<AudioUnitRenderActionFlags>,
    time: NonNull<AudioTimeStamp>,
    bus: u32,
    count: u32,
    _buffers: *mut AudioBufferList,
) -> OSStatus {
    // SAFETY: as in `play`, which only touches the speaker.
    let (unit, buffer, microphone) = unsafe {
        let handlers = handlers.cast::<Handlers>().as_ptr();
        (
            (*handlers).unit,
            &mut (*handlers).buffer,
            &(*handlers).microphone,
        )
    };
    buffer.resize(count as usize, 0.0);
    let mut list = AudioBufferList {
        mNumberBuffers: 1,
        mBuffers: [AudioBuffer {
            mNumberChannels: 1,
            mDataByteSize: count * 4,
            mData: buffer.as_mut_ptr().cast(),
        }],
    };
    // SAFETY: `list` describes `buffer`, and both outlive the call.
    let status = unsafe {
        AudioUnitRender(
            unit,
            flags.as_ptr(),
            time,
            bus,
            count,
            NonNull::from(&mut list),
        )
    };
    if status != 0 {
        return status;
    }
    match microphone {
        // SAFETY: the time stamp is valid during the callback.
        Heard::Tape(tape) => tape
            .lock()
            .unwrap()
            .push(moment(unsafe { time.as_ref() }), buffer),
        // Fails only after the call has ended.
        Heard::Call(outgoing) => drop(outgoing.send(buffer.clone())),
    }
    0
}

/// When the first sample passes the device.
fn moment(time: &AudioTimeStamp) -> Instant {
    let now = Instant::now();
    if !time.mFlags.contains(AudioTimeStampFlags::HostTimeValid) {
        return now;
    }
    // SAFETY: plain arithmetic on clock values.
    let since =
        |host| std::time::Duration::from_nanos(unsafe { AudioConvertHostTimeToNanos(host) });
    // SAFETY: only reads the clock.
    let host = unsafe { AudioGetCurrentHostTime() };
    now + since(time.mHostTime.saturating_sub(host)) - since(host.saturating_sub(time.mHostTime))
}

fn check(step: &str, status: OSStatus) -> Result<()> {
    ensure!(status == 0, "audio unit: {step}: error {status}");
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub enum Direction {
    Input,
    Output,
}

impl Direction {
    fn scope(self) -> AudioObjectPropertyScope {
        match self {
            Self::Input => kAudioObjectPropertyScopeInput,
            Self::Output => kAudioObjectPropertyScopeOutput,
        }
    }
}

/// Asking a device about itself does not open it.
#[derive(Clone, Copy)]
pub struct Device(AudioObjectID);

impl Device {
    pub fn default(direction: Direction) -> Result<Self> {
        let property = match direction {
            Direction::Input => kAudioHardwarePropertyDefaultInputDevice,
            Direction::Output => kAudioHardwarePropertyDefaultOutputDevice,
        };
        let system = Self(kAudioObjectSystemObject as AudioObjectID);
        let device = system.get(property, kAudioObjectPropertyScopeGlobal, 0u32)?;
        ensure!(device != 0, "no default device: {direction:?}");
        Ok(Self(device))
    }

    pub fn name(self) -> Result<String> {
        let none: Option<CFRetained<CFString>> = None;
        let name = self.get(
            kAudioObjectPropertyName,
            kAudioObjectPropertyScopeGlobal,
            none,
        )?;
        Ok(name.context("a device without a name")?.to_string())
    }

    pub fn rate(self) -> Result<f64> {
        self.get(
            kAudioDevicePropertyNominalSampleRate,
            kAudioObjectPropertyScopeGlobal,
            0.0,
        )
    }

    /// From 0 to 1. Not every device has one.
    pub fn volume(self, direction: Direction) -> Option<f32> {
        let property = kAudioHardwareServiceDeviceProperty_VirtualMainVolume;
        self.get(property, direction.scope(), 0.0).ok()
    }

    fn set_volume(self, direction: Direction, volume: f32) -> Result<()> {
        let property = kAudioHardwareServiceDeviceProperty_VirtualMainVolume;
        let address = address(property, direction.scope());
        // SAFETY: this property is an f32, and both pointers outlive the call.
        check("volume", unsafe {
            let volume = NonNull::from(&volume).cast();
            AudioObjectSetPropertyData(self.0, NonNull::from(&address), 0, null(), 4, volume)
        })
    }

    /// `T` must be the type of the property.
    fn get<T>(self, property: u32, scope: u32, mut value: T) -> Result<T> {
        let address = address(property, scope);
        let mut size = size_of::<T>() as u32;
        // SAFETY: `value` has room for `size` bytes, and all pointers outlive the call.
        check("ask a device", unsafe {
            let (size, value) = (NonNull::from(&mut size), NonNull::from(&mut value).cast());
            AudioObjectGetPropertyData(self.0, NonNull::from(&address), 0, null(), size, value)
        })?;
        Ok(value)
    }
}

/// The unit that records the microphone does not convert its sample rate.
pub fn check_rate(rate: f64) -> Result<()> {
    ensure!(
        rate == RATE as f64,
        "マイクが {rate} Hz で動いていますが、このテストには {RATE} Hz が必要です。\
システム設定の「サウンド」→「入力」で Mac の内蔵マイクを選んでから、もう一度実行してください"
    );
    Ok(())
}

fn address(property: u32, scope: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: property,
        mScope: scope,
        mElement: kAudioObjectPropertyElementMain,
    }
}

/// WebRTC's gain control may turn the input volume of the Mac. This puts it back, at the latest when
/// dropped.
pub struct InputVolume {
    device: Device,
    before: f32,
}

impl InputVolume {
    pub fn remember() -> Option<Self> {
        let device = Device::default(Direction::Input).ok()?;
        let before = device.volume(Direction::Input)?;
        Some(Self { device, before })
    }

    /// Returns the volume before and the one found now if somebody changed it.
    pub fn restore(&self) -> Option<(f32, f32)> {
        let now = self.device.volume(Direction::Input)?;
        if (now - self.before).abs() < 0.01 {
            return None;
        }
        if let Err(error) = self.device.set_volume(Direction::Input, self.before) {
            let before = self.before * 100.0;
            eprintln!("マイクの入力音量を {before:.0}% に戻せませんでした: {error}");
        }
        Some((self.before, now))
    }
}

impl Drop for InputVolume {
    fn drop(&mut self) {
        self.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs both callbacks through an audio unit of macOS that has no device behind it: it hands on
    /// what it is given.
    #[test]
    fn sound_passes_through_a_unit_unchanged() {
        let zero = Instant::now();
        let [played, recorded] = std::array::from_fn(|_| Tape::new(zero));
        let speaker = Speaker::new(played.clone());
        let sound: Vec<f32> = (0..4096).map(|n| (n as f32 * 0.05).sin() * 0.5).collect();
        speaker.lock().unwrap().add(&sound);
        let microphone = Heard::Tape(recorded.clone());
        let unit = Unit::new(kAudioUnitSubType_GenericOutput, Some(speaker), microphone).unwrap();
        unit.set_format(kAudioUnitScope_Input, 0).unwrap();
        unit.set_format(kAudioUnitScope_Output, 0).unwrap();
        // SAFETY: the unit exists.
        check("initialize", unsafe { AudioUnitInitialize(unit.unit) }).unwrap();
        for number in 0..4 {
            let mut flags = AudioUnitRenderActionFlags(0);
            // SAFETY: a time stamp of zeros is a valid one that knows nothing.
            let mut time: AudioTimeStamp = unsafe { std::mem::zeroed() };
            time.mSampleTime = f64::from(number * 512);
            time.mFlags = AudioTimeStampFlags::SampleTimeValid;
            // SAFETY: called like the unit would, for its only output.
            let status = unsafe {
                record(
                    NonNull::new(unit.handlers).unwrap().cast(),
                    NonNull::from(&mut flags),
                    NonNull::from(&time),
                    0,
                    512,
                    null_mut(),
                )
            };
            assert_eq!(status, 0);
        }
        assert_eq!(recorded.lock().unwrap().sound, sound[..2048]);
        assert_eq!(played.lock().unwrap().sound, sound[..2048]);
    }

    #[test]
    fn devices_can_be_asked_without_opening_them() {
        // A machine without audio devices has no default one.
        for direction in [Direction::Input, Direction::Output] {
            let Ok(device) = Device::default(direction) else {
                continue;
            };
            assert!(!device.name().unwrap().is_empty());
            assert!(device.rate().unwrap() > 0.0);
            let volume = device.volume(direction);
            assert!(volume.is_none_or(|volume| (0.0..=1.0).contains(&volume)));
            println!(
                "{direction:?}: {}, volume {volume:?}",
                device.name().unwrap()
            );
        }
    }

    #[test]
    fn a_headset_that_is_too_slow_is_refused_with_what_to_do() {
        check_rate(48_000.0).unwrap();
        let reason = check_rate(24_000.0).unwrap_err().to_string();
        assert!(reason.contains("24000 Hz") && reason.contains("内蔵マイクを選んで"));
    }

    #[test]
    fn macos_has_the_units_that_the_test_with_devices_needs() {
        find(kAudioUnitSubType_VoiceProcessingIO).unwrap();
        find(kAudioUnitSubType_HALOutput).unwrap();
    }
}

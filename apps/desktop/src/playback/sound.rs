//! Takes the sound out of a player and gives it to the call. The player itself is mute then: what it played beside the
//! call would go from the speakers into the microphone, and so to everybody else.

use std::ffi::c_void;
use std::ptr::{NonNull, null};
use std::slice::from_raw_parts;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use anyhow::ensure;
use objc2::rc::Retained;
use objc2_av_foundation::{AVMutableAudioMix, AVMutableAudioMixInputParameters, AVPlayerItem};
use objc2_core_audio_types::{
    AudioBuffer, AudioBufferList, AudioStreamBasicDescription, kAudioFormatFlagIsFloat,
    kAudioFormatLinearPCM,
};
use objc2_core_foundation::CFRetained;
use objc2_core_media::{CMItemCount, CMPersistentTrackID, kCMTimeRangeInvalid};
use objc2_foundation::NSArray;
use objc2_media_toolbox::{
    MTAudioProcessingTap, MTAudioProcessingTapCallbacks, MTAudioProcessingTapFlags,
    kMTAudioProcessingTapCallbacksVersion_0, kMTAudioProcessingTapCreationFlag_PreEffects,
};

use super::SoundSink;

/// How long a sound is on its way through the call before somebody hears it: a tenth of a second inside the program, which
/// a test in `call/playout.rs` prints, and a little for the speakers.
const THROUGH_THE_CALL: f64 = 0.12;

/// Nothing goes through it any more from the moment when this is dropped.
pub struct Tap(Arc<Way>);

/// From the player to the call.
struct Way {
    sink: Mutex<Option<Arc<dyn SoundSink>>>,
    /// The place in the recording from which the last samples are, and when they came.
    last: Mutex<Option<(f64, Instant)>>,
}

/// macOS keeps it as long as it has the tap.
struct Flow {
    way: Arc<Way>,
    /// None for a kind of samples that we do not know.
    kind: Option<Kind>,
    samples: Vec<i16>,
}

#[derive(Clone, Copy)]
struct Kind {
    rate: u32,
    channels: u32,
}

impl Tap {
    /// Puts it on a track with sound, before the item is played.
    pub fn new(
        item: &AVPlayerItem,
        track: CMPersistentTrackID,
        sink: Arc<dyn SoundSink>,
    ) -> anyhow::Result<Self> {
        let way = Arc::new(Way {
            sink: Mutex::new(Some(sink)),
            last: Mutex::new(None),
        });
        let flow = Box::new(Flow {
            way: way.clone(),
            kind: None,
            samples: Vec::new(),
        });
        let mut callbacks = MTAudioProcessingTapCallbacks {
            version: kMTAudioProcessingTapCallbacksVersion_0,
            clientInfo: Box::into_raw(flow).cast(),
            init: Some(begin),
            finalize: Some(end),
            prepare: Some(prepare),
            unprepare: None,
            process: Some(process),
        };
        let mut tap = null();
        // SAFETY: both pointers are valid, and the callbacks are those of this kind of tap. It takes the flow over.
        let status = unsafe {
            MTAudioProcessingTap::create(
                None,
                NonNull::from(&mut callbacks),
                kMTAudioProcessingTapCreationFlag_PreEffects,
                NonNull::from(&mut tap),
            )
        };
        ensure!(status == 0, "make a tap: {status}");
        let tap = NonNull::new(tap.cast_mut()).expect("set on success");
        // SAFETY: the create call gave us this reference.
        let tap = unsafe { CFRetained::from_raw(tap) };
        // SAFETY: the parameters are made for the tap just above.
        unsafe {
            let parameters = AVMutableAudioMixInputParameters::audioMixInputParameters();
            parameters.setTrackID(track);
            parameters.setAudioTapProcessor(Some(&tap));
            let mix = AVMutableAudioMix::audioMix();
            let parameters = Retained::into_super(parameters);
            mix.setInputParameters(&NSArray::from_retained_slice(&[parameters]));
            item.setAudioMix(Some(&mix));
        }
        Ok(Self(way))
    }

    /// The place in the recording that somebody hears at this moment. macOS gives the samples away before it is their
    /// turn, so it is a little beyond the place of the player.
    pub fn heard(&self) -> Option<f64> {
        let (place, came) = (*locked(&self.0.last))?;
        Some(place + came.elapsed().as_secs_f64() - THROUGH_THE_CALL)
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        *locked(&self.0.sink) = None;
    }
}

/// Nobody keeps one of these for longer than a moment.
fn locked<T>(one: &Mutex<T>) -> MutexGuard<'_, T> {
    one.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Flow {
    /// # Safety
    /// The buffers have the kind of samples that `prepare` was told, and `frames` of them for each channel.
    unsafe fn push(&mut self, buffers: &AudioBufferList, frames: usize) {
        let Some(Kind { rate, channels }) = self.kind else {
            return;
        };
        // SAFETY: the list goes on behind its end, as its first field says.
        let buffers = unsafe {
            let first: *const AudioBuffer = (&raw const buffers.mBuffers).cast();
            from_raw_parts(first, buffers.mNumberBuffers as usize)
        };
        self.samples.clear();
        for frame in 0..frames {
            // Either one buffer has all channels, or each channel has its own.
            for buffer in buffers.iter().filter(|buffer| !buffer.mData.is_null()) {
                let width = buffer.mNumberChannels as usize;
                // SAFETY: the caller promises so many.
                let samples =
                    unsafe { from_raw_parts(buffer.mData.cast::<f32>().add(frame * width), width) };
                self.samples
                    .extend(samples.iter().map(|sample| as_i16(*sample)));
            }
        }
        if let Some(sink) = &*locked(&self.way.sink) {
            sink.push(&self.samples, rate, channels);
        }
    }
}

fn as_i16(sample: f32) -> i16 {
    // Too loud ones stay at the end of the range.
    (sample * 32_768.).round() as i16
}

/// # Safety
/// Only for a tap from above, and only in one of its callbacks.
unsafe fn flow_of(tap: NonNull<MTAudioProcessingTap>) -> *mut Flow {
    // SAFETY: the caller promises it.
    unsafe { tap.as_ref().storage().as_ptr().cast() }
}

unsafe extern "C-unwind" fn begin(
    _: NonNull<MTAudioProcessingTap>,
    flow: *mut c_void,
    storage: NonNull<*mut c_void>,
) {
    // SAFETY: macOS gives us a place for the pointer.
    unsafe { storage.write(flow) };
}

unsafe extern "C-unwind" fn end(tap: NonNull<MTAudioProcessingTap>) {
    // SAFETY: made by `Box::into_raw` above. This is called once, and nothing comes after it.
    drop(unsafe { Box::from_raw(flow_of(tap)) });
}

unsafe extern "C-unwind" fn prepare(
    tap: NonNull<MTAudioProcessingTap>,
    most_frames: CMItemCount,
    format: NonNull<AudioStreamBasicDescription>,
) {
    // SAFETY: macOS never calls this and `process` at the same time.
    let (flow, format) = unsafe { (&mut *flow_of(tap), format.as_ref()) };
    let is_known = format.mFormatID == kAudioFormatLinearPCM
        && format.mFormatFlags & kAudioFormatFlagIsFloat != 0
        && format.mBitsPerChannel == 32;
    if !is_known {
        tracing::warn!(?format, "a recording cannot be heard in the call");
    }
    flow.kind = is_known.then_some(Kind {
        rate: format.mSampleRate as u32,
        channels: format.mChannelsPerFrame,
    });
    // So that nothing has to be fetched while it plays.
    flow.samples.clear();
    flow.samples
        .reserve(most_frames as usize * format.mChannelsPerFrame as usize);
}

unsafe extern "C-unwind" fn process(
    tap: NonNull<MTAudioProcessingTap>,
    frames: CMItemCount,
    _: MTAudioProcessingTapFlags,
    buffers: NonNull<AudioBufferList>,
    given: NonNull<CMItemCount>,
    flags: NonNull<MTAudioProcessingTapFlags>,
) {
    // SAFETY: all pointers are those that macOS gave us for this.
    unsafe {
        let mut range = kCMTimeRangeInvalid;
        let status =
            tap.as_ref()
                .source_audio(frames, buffers, flags.as_ptr(), &mut range, given.as_ptr());
        // Before anything plays it is asked once for nothing.
        let place = range.start.seconds();
        if status != 0 || !place.is_finite() {
            return;
        }
        let flow = &mut *flow_of(tap);
        *locked(&flow.way.last) = Some((place, Instant::now()));
        flow.push(buffers.as_ref(), given.read() as usize);
    }
}

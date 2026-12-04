//! Voice-note recording: a cpal input stream captured to PCM in a
//! dedicated thread, encoded to an Opus-in-Ogg voice note on stop.
//! The UI reads elapsed time and recent level taps for the
//! recording bar; the bytes only exist when the user sends.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Target capture format for voice notes: WhatsApp voice notes are
/// 48 kHz mono Opus.
const TARGET_RATE: u32 = 48_000;
/// Opus frame length used for encoding: 20 ms at 48 kHz.
const FRAME: usize = 960;
/// Recording cap: levels and PCM stop growing past five minutes,
/// and the composer auto-sends at the cap. Long enough for a real
/// note, small enough that the PCM buffer stays modest.
pub(crate) const MAX_SECS: u64 = 300;
/// One level tap per 50 ms, enough resolution for a live waveform.
const LEVEL_CHUNK: usize = TARGET_RATE as usize / 20;

/// Converts device audio to the target format. The device hands
/// over interleaved frames at its own rate and channel count,
/// while the encoder, the length cap and the duration math all
/// assume 48 kHz mono; without this conversion a stereo or
/// 44.1 kHz microphone produces a note at the wrong speed with
/// a wrong duration. Frames are averaged to mono, then linearly
/// resampled to the target rate. The fractional position and
/// one anchor frame carry across buffers, so a capture split
/// into many callbacks stays continuous; the anchor means the
/// final source frame is held back, a 21 microsecond tail.
struct ToTarget {
    channels: usize,
    step: f64,
    buf: Vec<f32>,
    pos: f64,
}

impl ToTarget {
    fn new(rate: u32, channels: u16) -> Self {
        Self {
            channels: usize::from(channels.max(1)),
            step: f64::from(rate.max(1)) / f64::from(TARGET_RATE),
            buf: Vec::new(),
            pos: 0.0,
        }
    }

    /// Appends one interleaved device buffer, already scaled to
    /// the i16 range, to `out` as 48 kHz mono samples.
    fn push(&mut self, interleaved: &[i16], out: &mut Vec<i16>) {
        for frame in interleaved.chunks_exact(self.channels) {
            let sum: i32 = frame.iter().map(|s| i32::from(*s)).sum();
            self.buf.push(sum as f32 / self.channels as f32);
        }
        while self.pos + 1.0 < self.buf.len() as f64 {
            let i = self.pos.floor() as usize;
            let frac = (self.pos - i as f64) as f32;
            let v = self.buf[i] * (1.0 - frac) + self.buf[i + 1] * frac;
            out.push(v.round().clamp(-32768.0, 32767.0) as i16);
            self.pos += self.step;
        }
        // The last frame always stays as the anchor for the
        // next buffer: above a 96 kHz capture rate the step
        // overshoots the buffer's end, and draining to the
        // raw position would panic and lose the anchor.
        if !self.buf.is_empty() {
            let keep_from = (self.pos.floor() as usize).min(self.buf.len() - 1);
            if keep_from > 0 {
                self.buf.drain(..keep_from);
                self.pos -= keep_from as f64;
            }
        }
    }
}

/// Shared capture buffer between the cpal thread and the UI.
#[derive(Default)]
struct Capture {
    samples: Vec<i16>,
    /// RMS level per 50 ms chunk, 0.0-1.0, newest last.
    levels: Vec<f32>,
    chunk_acc: Vec<i16>,
    capped: bool,
}

/// A running voice recording. Dropping it stops the capture thread
/// and discards the audio; call [`Recorder::finish`] to encode.
pub(crate) struct Recorder {
    capture: Arc<Mutex<Capture>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    started: Instant,
}

impl Recorder {
    /// Starts capturing the default input device. Fails honestly
    /// when there is no microphone or the host refuses the stream.
    pub(crate) fn start() -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host.default_input_device().ok_or("No microphone found.")?;
        let supported =
            device.default_input_config().map_err(|e| format!("Microphone unavailable: {e}"))?;
        let capture = Arc::new(Mutex::new(Capture::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let err_fn = |err: cpal::Error| {
            // Stream errors surface as silence, not a crash; the
            // recording bar keeps running and the user can cancel.
            tracing::warn!("microphone stream error: {err}");
        };

        // The stream lives inside the worker thread (cpal streams
        // are platform-bound); the stop flag ends the thread and
        // drops the stream with it.
        let thread_capture = Arc::clone(&capture);
        let thread_stop = Arc::clone(&stop);
        let sample_format = supported.sample_format();
        let rate = supported.sample_rate();
        let channels = supported.channels();
        let config: cpal::StreamConfig = supported.into();
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);
        let thread = std::thread::Builder::new()
            .name("whatsheaven-recorder".into())
            .spawn(move || match sample_format {
                cpal::SampleFormat::F32 => {
                    let mut conv = ToTarget::new(rate, channels);
                    run_stream::<f32, _>(
                        &device,
                        config,
                        &thread_stop,
                        err_fn,
                        thread_capture,
                        ready_tx,
                        move |d, c| {
                            let scaled: Vec<i16> =
                                d.iter().map(|s| (s.clamp(-1.0, 1.0) * 32767.0) as i16).collect();
                            let mut out = Vec::new();
                            conv.push(&scaled, &mut out);
                            push_samples(&out, c);
                        },
                    )
                }
                cpal::SampleFormat::I16 => {
                    let mut conv = ToTarget::new(rate, channels);
                    run_stream::<i16, _>(
                        &device,
                        config,
                        &thread_stop,
                        err_fn,
                        thread_capture,
                        ready_tx,
                        move |d, c| {
                            let mut out = Vec::new();
                            conv.push(d, &mut out);
                            push_samples(&out, c);
                        },
                    )
                }
                cpal::SampleFormat::U16 => {
                    let mut conv = ToTarget::new(rate, channels);
                    run_stream::<u16, _>(
                        &device,
                        config,
                        &thread_stop,
                        err_fn,
                        thread_capture,
                        ready_tx,
                        move |d, c| {
                            let scaled: Vec<i16> =
                                d.iter().map(|s| (*s as i32 - 32768) as i16).collect();
                            let mut out = Vec::new();
                            conv.push(&scaled, &mut out);
                            push_samples(&out, c);
                        },
                    )
                }
                cpal::SampleFormat::F64 => capture_via_f32::<f64>(
                    &device,
                    config,
                    &thread_stop,
                    err_fn,
                    thread_capture,
                    rate,
                    channels,
                    ready_tx,
                ),
                cpal::SampleFormat::I32 => capture_via_f32::<i32>(
                    &device,
                    config,
                    &thread_stop,
                    err_fn,
                    thread_capture,
                    rate,
                    channels,
                    ready_tx,
                ),
                cpal::SampleFormat::U32 => capture_via_f32::<u32>(
                    &device,
                    config,
                    &thread_stop,
                    err_fn,
                    thread_capture,
                    rate,
                    channels,
                    ready_tx,
                ),
                cpal::SampleFormat::I64 => capture_via_f32::<i64>(
                    &device,
                    config,
                    &thread_stop,
                    err_fn,
                    thread_capture,
                    rate,
                    channels,
                    ready_tx,
                ),
                cpal::SampleFormat::U64 => capture_via_f32::<u64>(
                    &device,
                    config,
                    &thread_stop,
                    err_fn,
                    thread_capture,
                    rate,
                    channels,
                    ready_tx,
                ),
                cpal::SampleFormat::I8 => capture_via_f32::<i8>(
                    &device,
                    config,
                    &thread_stop,
                    err_fn,
                    thread_capture,
                    rate,
                    channels,
                    ready_tx,
                ),
                cpal::SampleFormat::U8 => capture_via_f32::<u8>(
                    &device,
                    config,
                    &thread_stop,
                    err_fn,
                    thread_capture,
                    rate,
                    channels,
                    ready_tx,
                ),
                cpal::SampleFormat::I24 => capture_via_f32::<cpal::I24>(
                    &device,
                    config,
                    &thread_stop,
                    err_fn,
                    thread_capture,
                    rate,
                    channels,
                    ready_tx,
                ),
                cpal::SampleFormat::U24 => capture_via_f32::<cpal::U24>(
                    &device,
                    config,
                    &thread_stop,
                    err_fn,
                    thread_capture,
                    rate,
                    channels,
                    ready_tx,
                ),
                _ => {
                    let _ = ready_tx
                        .send(Err("That microphone's audio format is not supported.".to_owned()));
                }
            })
            .map_err(|e| format!("Could not start the recorder: {e}"))?;
        // The capture thread reports its stream startup over
        // the ready channel: a stream that will not open fails
        // the start honestly here instead of leaving a
        // recording that captures nothing and only fails when
        // the user tries to send it.
        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(())) => Ok(Self { capture, stop, thread: Some(thread), started: Instant::now() }),
            Ok(Err(e)) => {
                stop.store(true, Ordering::SeqCst);
                Err(e)
            }
            Err(_) => {
                stop.store(true, Ordering::SeqCst);
                Err("Could not start the recorder.".to_owned())
            }
        }
    }

    /// A recorder with no device or capture thread behind it,
    /// holding `samples` as if already captured. Exists so app
    /// state tests can stand in for a recording in progress
    /// without a microphone; `finish` encodes the held samples
    /// exactly like a real take.
    #[cfg(test)]
    pub(crate) fn for_test(samples: &[i16]) -> Self {
        let capture = Capture { samples: samples.to_vec(), ..Capture::default() };
        Self {
            capture: Arc::new(Mutex::new(capture)),
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
            started: Instant::now(),
        }
    }

    /// Seconds since the recording started.
    pub(crate) fn elapsed_secs(&self) -> u64 {
        self.started.elapsed().as_secs().min(MAX_SECS)
    }

    /// The last `bars` level taps, resampled to exactly `bars`
    /// values in 0.0-1.0 for the live waveform.
    pub(crate) fn levels(&self, bars: usize) -> Vec<f32> {
        let guard = self.capture.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        resample_bars(&guard.levels, bars)
    }

    /// Whether the capture hit the length cap (the composer then
    /// auto-sends the note).
    pub(crate) fn capped(&self) -> bool {
        self.capture.lock().unwrap_or_else(std::sync::PoisonError::into_inner).capped
    }

    /// Stops the capture and encodes the note to Ogg/Opus. Returns
    /// the file bytes and its duration in whole seconds.
    pub(crate) fn finish(mut self) -> Result<(Vec<u8>, u32), String> {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        // The stream thread is gone, so the UI's levels() call is
        // the only other possible clone holder; the swap hands the
        // Arc out of the Drop-guarded self and both paths below
        // unwrap the capture by value.
        let capture_arc =
            std::mem::replace(&mut self.capture, Arc::new(Mutex::new(Capture::default())));
        let capture = match Arc::try_unwrap(capture_arc) {
            Ok(mutex) => mutex.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner),
            Err(arc) => {
                let mut guard = arc.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                std::mem::take(&mut *guard)
            }
        };
        let secs = u32::try_from(capture.samples.len() / TARGET_RATE as usize).unwrap_or(0);
        if capture.samples.is_empty() {
            return Err("Nothing was recorded.".to_owned());
        }
        let bytes = encode_ogg_opus(&capture.samples)?;
        Ok((bytes, secs))
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        // A recorder dropped without finish (cancel path) stops the
        // thread and discards the audio.
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Files converted samples into the capture and folds each
/// completed level chunk into the waveform levels.
fn push_samples(samples: &[i16], cap: &mut Capture) {
    if cap.capped {
        return;
    }
    cap.samples.extend_from_slice(samples);
    cap.chunk_acc.extend_from_slice(samples);
    while cap.chunk_acc.len() >= LEVEL_CHUNK {
        let chunk: &[i16] = &cap.chunk_acc[..LEVEL_CHUNK];
        let sum: f32 = chunk
            .iter()
            .map(|s| {
                let v = f32::from(*s) / 32768.0;
                v * v
            })
            .sum();
        cap.levels.push((sum / LEVEL_CHUNK as f32).sqrt().clamp(0.0, 1.0));
        cap.chunk_acc.drain(..LEVEL_CHUNK);
    }
    if cap.samples.len() >= MAX_SECS as usize * TARGET_RATE as usize {
        cap.capped = true;
    }
}

/// Capture arm for the sample formats that convert through
/// f32 (F64, the wider integers, the 24-bit pair, the 8-bit
/// pair): cpal's own conversion yields the float the F32 arm
/// would have received, and the samples take that arm's
/// converter path.
#[allow(clippy::too_many_arguments)]
fn capture_via_f32<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    stop: &AtomicBool,
    err_fn: impl FnMut(cpal::Error) + Send + 'static,
    capture: Arc<Mutex<Capture>>,
    rate: u32,
    channels: u16,
    ready: std::sync::mpsc::SyncSender<Result<(), String>>,
) where
    T: cpal::SizedSample,
    f32: cpal::FromSample<T>,
{
    let mut conv = ToTarget::new(rate, channels);
    run_stream::<T, _>(device, config, stop, err_fn, capture, ready, move |d, c| {
        let scaled: Vec<i16> =
            d.iter().map(|s| ((*s).to_sample::<f32>().clamp(-1.0, 1.0) * 32767.0) as i16).collect();
        let mut out = Vec::new();
        conv.push(&scaled, &mut out);
        push_samples(&out, c);
    });
}

/// Builds and runs one input stream, feeding every callback through
/// `push` against the shared capture. Reports the stream startup
/// over `ready`, then parks the calling thread until `stop` is
/// raised and returns (dropping the stream).
fn run_stream<T, F>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    stop: &AtomicBool,
    err_fn: impl FnMut(cpal::Error) + Send + 'static,
    capture: Arc<Mutex<Capture>>,
    ready: std::sync::mpsc::SyncSender<Result<(), String>>,
    mut push: F,
) where
    T: cpal::SizedSample,
    F: FnMut(&[T], &mut Capture) + Send + 'static,
{
    let stream = device.build_input_stream(
        config,
        move |data: &[T], _info| {
            let mut cap = capture.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            push(data, &mut cap);
        },
        err_fn,
        None,
    );
    match stream {
        Ok(stream) => match stream.play() {
            Ok(()) => {
                let _ = ready.send(Ok(()));
                // Park until stop: the stream is owned by this frame
                // and only stays alive while the thread runs.
                while !stop.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            Err(e) => {
                let _ = ready.send(Err(format!("Could not start the recorder: {e}")));
            }
        },
        Err(e) => {
            let _ = ready.send(Err(format!("Microphone unavailable: {e}")));
        }
    }
}

fn resample_bars(levels: &[f32], bars: usize) -> Vec<f32> {
    if levels.is_empty() {
        return vec![0.0; bars];
    }
    if levels.len() <= bars {
        let mut out = levels.to_vec();
        out.resize(bars, 0.0);
        return out;
    }
    (0..bars)
        .map(|i| {
            let start = i * levels.len() / bars;
            let end = ((i + 1) * levels.len() / bars).max(start + 1);
            levels[start..end].iter().cloned().fold(0.0_f32, f32::max)
        })
        .collect()
}

/// Encodes mono i16 PCM at 48 kHz into an Opus-in-Ogg voice note
/// (OpusHead, OpusTags, 20 ms frames, 48 kHz granule clock).
/// Shared with the player module's tests: the bytes a recording
/// produces are exactly what playback must be able to decode.
/// Failures are reported in user words; the technical error goes
/// to the log, never to the notice bar.
pub(crate) fn encode_ogg_opus(pcm: &[i16]) -> Result<Vec<u8>, String> {
    encode_ogg_opus_inner(pcm).map_err(|e| {
        tracing::error!("voice note encode failed: {e}");
        "That voice note could not be finished.".to_owned()
    })
}

fn encode_ogg_opus_inner(pcm: &[i16]) -> Result<Vec<u8>, String> {
    let mut encoder =
        opus::Encoder::new(TARGET_RATE, opus::Channels::Mono, opus::Application::Audio)
            .map_err(|e| format!("Opus encoder: {e}"))?;
    encoder.set_bitrate(opus::Bitrate::Bits(48_000)).map_err(|e| format!("Opus bitrate: {e}"))?;

    // Encode every 20 ms frame first: the final audio packet must
    // carry EndPage so the Ogg muxer flushes the last partial page
    // (this writer has no flush of its own).
    let mut packets: Vec<(Vec<u8>, u64)> = Vec::new();
    let mut packet = [0u8; 4_000];
    let mut granule: u64 = 0;
    for chunk in pcm.chunks(FRAME) {
        // opus_encode only accepts Opus-valid frame sizes, and a
        // recording's tail is whatever length the capture stopped
        // at, so a raw tail is an invalid argument. Pad the tail
        // to a full frame with silence; the granule still advances
        // by the true length, and playback trims the padding back
        // off the announced end (the player's final-granule cut).
        let padded;
        let frame: &[i16] = if chunk.len() < FRAME {
            let mut buf = chunk.to_vec();
            buf.resize(FRAME, 0);
            padded = buf;
            &padded
        } else {
            chunk
        };
        let n = encoder.encode(frame, &mut packet).map_err(|e| format!("Opus encode: {e}"))?;
        granule += u64::try_from(chunk.len()).unwrap_or(0);
        packets.push((packet[..n].to_vec(), granule));
    }

    let mut out = Vec::new();
    let serial = 0x5A_50_56_4E; // "ZPVN": stable per-note stream id
    let mut writer = ogg::PacketWriter::new(&mut out);

    writer
        .write_packet(opus_head(1, TARGET_RATE), serial, ogg::PacketWriteEndInfo::EndPage, 0)
        .map_err(|e| format!("Ogg header: {e}"))?;
    writer
        .write_packet(opus_tags(), serial, ogg::PacketWriteEndInfo::EndPage, 0)
        .map_err(|e| format!("Ogg tags: {e}"))?;
    let last = packets.len().saturating_sub(1);
    for (i, (bytes, granule)) in packets.into_iter().enumerate() {
        let info = if i == last {
            ogg::PacketWriteEndInfo::EndPage
        } else {
            ogg::PacketWriteEndInfo::NormalPacket
        };
        writer
            .write_packet(bytes, serial, info, granule)
            .map_err(|e| format!("Ogg packet: {e}"))?;
    }
    Ok(out)
}

/// The Opus identification header: magic, version, channel count,
/// pre-skip and the input sample rate (little endian).
fn opus_head(channels: u8, rate: u32) -> Vec<u8> {
    let mut head = Vec::with_capacity(19);
    head.extend_from_slice(b"OpusHead");
    head.push(1); // version
    head.push(channels);
    head.extend_from_slice(&0u16.to_le_bytes()); // pre-skip
    head.extend_from_slice(&rate.to_le_bytes()); // input sample rate
    head.extend_from_slice(&0i16.to_le_bytes()); // output gain
    head.push(0); // channel mapping family
    head
}

/// A minimal Opus comment header: vendor string, no comments.
fn opus_tags() -> Vec<u8> {
    let mut tags = Vec::new();
    tags.extend_from_slice(b"OpusTags");
    let vendor = b"whatsheaven";
    tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    tags.extend_from_slice(vendor);
    tags.extend_from_slice(&0u32.to_le_bytes()); // comment count
    tags
}

/// Compresses the recording's level taps into the 28-bar waveform
/// shape the voice bubble renders.
/// A staged video's duration in whole seconds, probed from its
/// bytes with the app's own demuxer. A file the demuxer cannot
/// read (not an MP4, or damaged) honestly probes as 0: the send
/// then states no duration rather than an invented one.
pub(crate) fn probe_video_seconds(bytes: &[u8]) -> u32 {
    crate::video::demux(bytes).map(|demuxed| demuxed.info.duration_secs.round() as u32).unwrap_or(0)
}

pub(crate) fn waveform_from_levels(levels: &[f32]) -> Vec<f32> {
    let mut bars: Vec<f32> = levels.to_vec();
    bars.resize(28, 0.0);
    let peak = bars.iter().cloned().fold(0.0_f32, f32::max);
    if peak > 0.0 {
        for b in &mut bars {
            *b = (*b / peak).clamp(0.06, 1.0);
        }
    }
    bars
}

#[cfg(test)]
mod tests {
    use super::{encode_ogg_opus, opus_head, opus_tags, resample_bars, ToTarget, FRAME, MAX_SECS};

    fn tone(len: usize) -> Vec<i16> {
        (0..len).map(|i| ((i % 97) as i16 - 48) * 300).collect()
    }

    #[test]
    fn a_partial_final_frame_still_encodes() {
        // 500 samples past a full frame: 500 is not an Opus-valid
        // frame size, so the tail has to be padded before encoding,
        // and the announced length stays the true one.
        let pcm = tone(FRAME + 500);
        let bytes = encode_ogg_opus(&pcm).expect("a partial final frame encodes");
        let decoded = crate::player::decode_voice(&bytes).expect("the note decodes");
        assert_eq!(decoded.len(), pcm.len(), "the announced length is the true length");
    }

    #[test]
    fn a_note_shorter_than_one_frame_still_encodes() {
        // 100 samples is below even the smallest Opus frame
        // (2.5 ms = 120 samples); the whole note is one tail.
        let pcm = tone(100);
        let bytes = encode_ogg_opus(&pcm).expect("a sub-frame note encodes");
        let decoded = crate::player::decode_voice(&bytes).expect("the note decodes");
        assert_eq!(decoded.len(), pcm.len());
    }

    #[test]
    fn a_whole_number_of_frames_still_encodes() {
        let pcm = tone(FRAME * 3);
        let bytes = encode_ogg_opus(&pcm).expect("whole frames encode");
        let decoded = crate::player::decode_voice(&bytes).expect("the note decodes");
        assert_eq!(decoded.len(), pcm.len());
    }

    #[test]
    fn a_stereo_buffer_is_averaged_to_mono() {
        let mut conv = ToTarget::new(48_000, 2);
        let mut out = Vec::new();
        // Frames (1000, 3000), (-2000, 2000), (4000, 4000).
        conv.push(&[1000, 3000, -2000, 2000, 4000, 4000], &mut out);
        assert_eq!(out, vec![2000, 0]);
    }

    #[test]
    fn a_48k_mono_buffer_passes_through() {
        let mut conv = ToTarget::new(48_000, 1);
        let input: Vec<i16> = (0..100).map(|i| i * 10).collect();
        let mut out = Vec::new();
        conv.push(&input, &mut out);
        // Every sample but the held anchor frame comes through
        // unchanged.
        assert_eq!(out.len(), 99);
        assert_eq!(out, input[..99]);
    }

    #[test]
    fn a_44100_buffer_resamples_to_the_target_length() {
        let mut conv = ToTarget::new(44_100, 1);
        let mut out = Vec::new();
        conv.push(&vec![500; 4410], &mut out);
        // A tenth of a second at 44.1 kHz is a tenth of a second
        // at 48 kHz: 4800 samples, give or take the anchor.
        assert!((4795..=4800).contains(&out.len()), "got {}", out.len());
        assert!(out.iter().all(|s| *s == 500));
    }

    #[test]
    fn conversion_is_continuous_across_buffers() {
        let mut whole = ToTarget::new(44_100, 1);
        let mut whole_out = Vec::new();
        whole.push(&vec![500; 4410], &mut whole_out);
        let mut split = ToTarget::new(44_100, 1);
        let mut split_out = Vec::new();
        for chunk in vec![500; 4410].chunks(441) {
            split.push(chunk, &mut split_out);
        }
        assert!((whole_out.len() as i64 - split_out.len() as i64).abs() <= 2);
        assert!(split_out.iter().all(|s| *s == 500));
    }

    #[test]
    fn high_capture_rates_do_not_panic_and_stay_honest() {
        // Above 96 kHz the resample step overshoots the
        // buffer's end within one callback; the drain has
        // to clamp to the anchor frame instead of panicking
        // (a panic inside the capture callback kills the
        // recording). USB interfaces commonly run at these
        // rates.
        for rate in [144_000u32, 176_400, 192_000] {
            for frames in [5usize, 102, 512, 1026] {
                let mut conv = ToTarget::new(rate, 1);
                let mut out = Vec::new();
                conv.push(&vec![500; frames], &mut out);
                let expect = frames as f64 * 48_000.0 / f64::from(rate);
                let got = out.len() as f64;
                assert!(
                    (got - expect).abs() <= 3.0,
                    "rate {rate} frames {frames}: got {got}, expect about {expect}"
                );
                assert!(out.iter().all(|s| *s == 500));
            }
        }
    }

    #[test]
    fn a_high_rate_stream_stays_continuous_across_buffers() {
        let signal: Vec<i16> = (0..4410).map(|i| ((i * 7) % 2000 - 1000) as i16).collect();
        let mut whole = ToTarget::new(176_400, 1);
        let mut whole_out = Vec::new();
        whole.push(&signal, &mut whole_out);
        let mut split = ToTarget::new(176_400, 1);
        let mut split_out = Vec::new();
        for chunk in signal.chunks(441) {
            split.push(chunk, &mut split_out);
        }
        assert!((whole_out.len() as i64 - split_out.len() as i64).abs() <= 2);
        let common = whole_out.len().min(split_out.len());
        assert!(
            whole_out[..common]
                .iter()
                .zip(&split_out[..common])
                .all(|(a, b)| (i32::from(*a) - i32::from(*b)).abs() <= 2),
            "split and whole agree sample for sample"
        );
    }

    #[test]
    fn a_stereo_44100_note_encodes_with_an_honest_duration() {
        // One second of stereo 44.1 kHz capture, both channels
        // at the same level: the converted note must hold one
        // second of 48 kHz mono and decode at that length.
        let mut conv = ToTarget::new(44_100, 2);
        let mut pcm = Vec::new();
        conv.push(&vec![800; 44_100 * 2], &mut pcm);
        assert!((47_995..=48_000).contains(&pcm.len()), "got {}", pcm.len());
        let bytes = encode_ogg_opus(&pcm).expect("the converted note encodes");
        let decoded = crate::player::decode_voice(&bytes).expect("the note decodes");
        assert_eq!(decoded.len(), pcm.len());
    }

    #[test]
    fn opus_head_is_well_formed() {
        let head = opus_head(1, 48_000);
        assert_eq!(&head[..8], b"OpusHead");
        assert_eq!(head.len(), 19);
        assert_eq!(head[8], 1); // version
        assert_eq!(head[9], 1); // channels
        let rate = u32::from_le_bytes([head[12], head[13], head[14], head[15]]);
        assert_eq!(rate, 48_000);
    }

    #[test]
    fn opus_tags_are_well_formed() {
        let tags = opus_tags();
        assert_eq!(&tags[..8], b"OpusTags");
        let vendor_len = u32::from_le_bytes([tags[8], tags[9], tags[10], tags[11]]);
        assert_eq!(vendor_len, 11);
        assert_eq!(&tags[12..23], b"whatsheaven");
        let comments = u32::from_le_bytes([tags[23], tags[24], tags[25], tags[26]]);
        assert_eq!(comments, 0);
    }

    #[test]
    fn level_bars_resample_to_the_requested_count() {
        let empty = resample_bars(&[], 28);
        assert_eq!(empty.len(), 28);
        assert!(empty.iter().all(|v| *v == 0.0));

        let levels: Vec<f32> = (0..280).map(|i| i as f32 / 280.0).collect();
        let bars = resample_bars(&levels, 28);
        assert_eq!(bars.len(), 28);
        // Each bar is the max of its 10-tap window, so the first bar
        // peaks at 9/280 and the last at 279/280.
        assert!((bars[0] - 9.0 / 280.0).abs() < 1e-6);
        assert!((bars[27] - 279.0 / 280.0).abs() < 1e-6);
    }

    #[test]
    fn the_cap_is_five_minutes() {
        assert_eq!(MAX_SECS, 300);
    }
}

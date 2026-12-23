//! Live audio from the mic: the level meter, hearing yourself, and the record-and-play test.
//! The mic is only held open while one of these is in use.
use crate::audio;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

const RATE: u32 = 48_000;
const CHANNELS: usize = 2;
const TEST_SAMPLES: usize = RATE as usize * CHANNELS * 5;
/// How much may wait to be played: 30 ms keeps the delay short.
const PLAY_AHEAD: u32 = RATE * 3 / 100;

pub const IDLE: u8 = 0;
pub const RECORDING: u8 = 1;
pub const PLAYING: u8 = 2;

#[derive(Default)]
pub struct Control {
    peak: AtomicU32,
    pub monitor: AtomicBool,
    pub gain: AtomicU32,
    pub test: AtomicU8,
    quit: AtomicBool,
}

impl Control {
    /// Loudest sample since the last call, 0 to 1.
    pub fn take_peak(&self) -> f32 {
        f32::from_bits(self.peak.swap(0, Relaxed))
    }
}

pub struct Engine {
    pub mic_id: String,
    handle: Option<JoinHandle<()>>,
    control: Arc<Control>,
}

impl Engine {
    pub fn start(mic_id: String, control: Arc<Control>) -> Self {
        control.quit.store(false, Relaxed);
        let (id, shared) = (mic_id.clone(), control.clone());
        let handle = std::thread::spawn(move || unsafe {
            if CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() {
                if run(&id, &shared).is_err() {
                    shared.test.store(IDLE, Relaxed);
                }
                CoUninitialize();
            }
        });
        Self { mic_id, handle: Some(handle), control }
    }

    pub fn finished(&self) -> bool {
        self.handle.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.control.quit.store(true, Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

struct Stream {
    client: IAudioClient,
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

/// Windows converts to and from this one format, whatever the device uses.
unsafe fn open(device: &IMMDevice) -> windows::core::Result<Stream> {
    let block = (CHANNELS * 4) as u16;
    let format = WAVEFORMATEX {
        wFormatTag: 3, // 32-bit float
        nChannels: CHANNELS as u16,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * u32::from(block),
        nBlockAlign: block,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    unsafe {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 1_000_000, 0, &format, None)?;
        Ok(Stream { client })
    }
}

unsafe fn run(mic_id: &str, control: &Control) -> windows::core::Result<()> {
    unsafe {
        let input = open(&audio::device(eCapture, Some(mic_id))?)?;
        let capture: IAudioCaptureClient = input.client.GetService()?;
        input.client.Start()?;
        let mut output: Option<(Stream, IAudioRenderClient)> = None;
        let mut queue: VecDeque<f32> = VecDeque::new();
        let mut recording: Vec<f32> = Vec::new();

        while !control.quit.load(Relaxed) {
            let test = control.test.load(Relaxed);
            let monitor = control.monitor.load(Relaxed) && test == IDLE;
            let gain = f32::from_bits(control.gain.load(Relaxed));

            while capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let (mut frames, mut flags) = (0u32, 0u32);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let count = frames as usize * CHANNELS;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                let samples: &[f32] = if silent { &[] } else { std::slice::from_raw_parts(data.cast(), count) };
                let peak = samples.iter().fold(0f32, |m, s| m.max(s.abs()));
                if peak > f32::from_bits(control.peak.load(Relaxed)) {
                    control.peak.store(peak.to_bits(), Relaxed);
                }
                if test == RECORDING {
                    recording.extend(samples.iter().copied().chain(std::iter::repeat(0.0)).take(count));
                }
                if monitor {
                    queue.extend(samples.iter().map(|s| (s * gain).clamp(-1.0, 1.0)));
                }
                capture.ReleaseBuffer(frames)?;
            }

            if test == RECORDING && recording.len() >= TEST_SAMPLES {
                queue.clear();
                queue.extend(recording.drain(..));
                control.test.store(PLAYING, Relaxed);
            }
            // Never let hearing yourself fall more than 80 ms behind.
            while monitor && queue.len() > RATE as usize * CHANNELS * 8 / 100 {
                queue.pop_front();
            }

            let playing = control.test.load(Relaxed) == PLAYING;
            if monitor || playing {
                if output.is_none() {
                    let stream = open(&audio::device(eRender, None)?)?;
                    let render: IAudioRenderClient = stream.client.GetService()?;
                    stream.client.Start()?;
                    output = Some((stream, render));
                }
                if let Some((stream, render)) = &output {
                    let waiting = stream.client.GetCurrentPadding()?;
                    let frames = PLAY_AHEAD.saturating_sub(waiting).min((queue.len() / CHANNELS) as u32);
                    if frames > 0 {
                        let data = render.GetBuffer(frames)?;
                        let out = std::slice::from_raw_parts_mut(data.cast::<f32>(), frames as usize * CHANNELS);
                        for sample in out {
                            *sample = queue.pop_front().unwrap_or(0.0);
                        }
                        render.ReleaseBuffer(frames, 0)?;
                    }
                    if playing && queue.is_empty() && waiting == 0 {
                        control.test.store(IDLE, Relaxed);
                    }
                }
            } else {
                output = None;
                if test == IDLE {
                    queue.clear();
                    recording.clear();
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }
}

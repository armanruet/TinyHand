use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

pub fn list_input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let Ok(devs) = host.input_devices() else {
        return Vec::new();
    };
    devs.filter_map(|d| d.name().ok()).collect()
}

pub struct AudioCapture {
    _stream: Stream,
    consumer: Consumer<f32>,
    sample_rate: u32,
    level_bits: Arc<AtomicU32>,
}

impl AudioCapture {
    /// Opens the CoreAudio input stream on demand. Dropping `AudioCapture`
    /// immediately closes the microphone stream and releases audio buffers.
    pub fn start(preferred_device: Option<&str>) -> Result<Self, String> {
        let host = cpal::default_host();
        let device = if let Some(name) = preferred_device {
            host.input_devices()
                .ok()
                .and_then(|mut ds| ds.find(|d| d.name().ok().as_deref() == Some(name)))
                .or_else(|| host.default_input_device())
        } else {
            host.default_input_device()
        }
        .ok_or_else(|| "No microphone input device available".to_string())?;

        let supported = device
            .default_input_config()
            .map_err(|e| format!("Failed to query microphone config: {e}"))?;
        let sample_rate = supported.sample_rate().0;
        let channels = supported.channels() as usize;
        let sample_format = supported.sample_format();
        let config: StreamConfig = supported.into();

        // Fixed 4-second ring buffer (zero allocations inside audio callback)
        let ring_cap = (sample_rate as usize * 4).max(65_536);
        let (mut producer, consumer) = RingBuffer::<f32>::new(ring_cap);
        let level_bits = Arc::new(AtomicU32::new(0.0f32.to_bits()));
        let level_cb = Arc::clone(&level_bits);

        let err_fn = |err| {
            eprintln!("[tinyhand-audio] input stream error: {err}");
        };

        let stream = match sample_format {
            SampleFormat::F32 => device.build_input_stream(
                &config,
                move |data: &[f32], _| {
                    push_mono(data, channels, &mut producer, &level_cb, |s| s);
                },
                err_fn,
                None,
            ),
            SampleFormat::I16 => device.build_input_stream(
                &config,
                move |data: &[i16], _| {
                    push_mono(data, channels, &mut producer, &level_cb, |s| {
                        s as f32 / i16::MAX as f32
                    });
                },
                err_fn,
                None,
            ),
            SampleFormat::U16 => device.build_input_stream(
                &config,
                move |data: &[u16], _| {
                    push_mono(data, channels, &mut producer, &level_cb, |s| {
                        (s as f32 / u16::MAX as f32) * 2.0 - 1.0
                    });
                },
                err_fn,
                None,
            ),
            other => {
                return Err(format!("Unsupported microphone sample format: {other:?}"));
            }
        }
        .map_err(|e| format!("Failed to open microphone stream: {e}"))?;

        stream
            .play()
            .map_err(|e| format!("Failed to start microphone stream: {e}"))?;

        Ok(Self {
            _stream: stream,
            consumer,
            sample_rate,
            level_bits,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Smoothed RMS microphone level in [0.0, 1.0] for HUD visualization.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level_bits.load(Ordering::Relaxed))
    }

    /// Drains currently available mono samples into `out` without blocking.
    pub fn drain_into(&mut self, out: &mut Vec<f32>) -> usize {
        let avail = self.consumer.slots();
        if avail == 0 {
            return 0;
        }
        let mut count = 0;
        if let Ok(chunk) = self.consumer.read_chunk(avail) {
            let (a, b) = chunk.as_slices();
            out.extend_from_slice(a);
            out.extend_from_slice(b);
            count = a.len() + b.len();
            chunk.commit_all();
        }
        count
    }
}

#[inline]
fn push_mono<T: Copy>(
    data: &[T],
    channels: usize,
    producer: &mut Producer<f32>,
    level_bits: &AtomicU32,
    to_f32: impl Fn(T) -> f32,
) {
    let ch = channels.max(1);
    let frames = data.len() / ch;
    if frames == 0 {
        return;
    }
    let inv_ch = 1.0 / ch as f32;
    let mut sum_sq = 0.0f32;
    for f in 0..frames {
        let mut acc = 0.0f32;
        for c in 0..ch {
            acc += to_f32(data[f * ch + c]);
        }
        let sample = acc * inv_ch;
        sum_sq += sample * sample;
        let _ = producer.push(sample);
    }
    let rms = (sum_sq / frames as f32).sqrt();
    // Scale speech RMS (~0.01..0.25) to visually responsive [0, 1]
    let norm = (rms * 4.5).clamp(0.0, 1.0);
    let prev = f32::from_bits(level_bits.load(Ordering::Relaxed));
    let smoothed = prev * 0.55 + norm * 0.45;
    level_bits.store(smoothed.to_bits(), Ordering::Relaxed);
}

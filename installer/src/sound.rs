//! The same local Home bed and navigation cues as the compositor.
use sdl2::audio::{AudioCallback, AudioDevice, AudioSpecDesired};
use std::{
    fs::File,
    sync::mpsc::{sync_channel, Receiver},
    thread,
};
use symphonia::core::{
    audio::SampleBuffer, codecs::Decoder, formats::FormatReader, io::MediaSourceStream, probe::Hint,
};

struct Track {
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
}

impl Track {
    fn open(name: &str) -> Option<Self> {
        let input = File::open(format!("ui/{name}.mp3")).ok()?;
        let stream = MediaSourceStream::new(Box::new(input), Default::default());
        let reader = symphonia::default::get_probe()
            .format(
                Hint::new().with_extension("mp3"),
                stream,
                &Default::default(),
                &Default::default(),
            )
            .ok()?
            .format;
        let decoder = symphonia::default::get_codecs()
            .make(&reader.default_track()?.codec_params, &Default::default())
            .ok()?;
        Some(Self { reader, decoder })
    }

    fn chunk(&mut self) -> Option<Vec<f32>> {
        let packet = self.reader.next_packet().ok()?;
        let buf = self.decoder.decode(&packet).ok()?;
        let spec = *buf.spec();
        let mut samples = SampleBuffer::<f32>::new(buf.capacity() as u64, spec);
        samples.copy_interleaved_ref(buf);
        let data = samples.samples();
        let channels = spec.channels.count();
        let n = data.len() / channels;
        let mut stereo = Vec::new();
        for i in 0..n * 44100 / spec.rate as usize {
            let at = i as f64 * f64::from(spec.rate) / 44100.;
            let j = at as usize;
            for c in [0, channels - 1] {
                let a = data[j * channels + c];
                let b = data[(j + 1).min(n - 1) * channels + c];
                stereo.push(a + (b - a) * at.fract() as f32);
            }
        }
        Some(stereo)
    }
}

#[derive(Clone, Copy)]
pub enum Cue {
    Start,
    Move,
    Select,
    Back,
    Done,
}

pub struct Mixer {
    music: Receiver<Vec<f32>>,
    buffer: Vec<f32>,
    index: usize,
    sounds: Vec<Vec<f32>>,
    active: Vec<(usize, usize)>,
    gain: f32,
    target: f32,
}

impl AudioCallback for Mixer {
    type Channel = f32;
    fn callback(&mut self, out: &mut [f32]) {
        out.fill(0.);
        for dst in out.iter_mut() {
            if self.index == self.buffer.len() {
                let Ok(buffer) = self.music.try_recv() else {
                    break;
                };
                self.buffer = buffer;
                self.index = 0;
            }
            *dst = self.buffer[self.index] * 0.25;
            self.index += 1;
        }
        for (i, cursor) in &mut self.active {
            let data = &self.sounds[*i];
            for (dst, s) in out.iter_mut().zip(&data[*cursor..]) {
                *dst += s * 0.58;
                *cursor += 1;
            }
        }
        self.active
            .retain(|(i, cursor)| *cursor < self.sounds[*i].len());
        for sample in out {
            self.gain += (self.target - self.gain) * 0.001;
            *sample = (*sample * self.gain).clamp(-0.95, 0.95);
        }
    }
}

pub struct Sound(Option<AudioDevice<Mixer>>);
impl Sound {
    pub fn new(sdl: &sdl2::Sdl, enabled: bool) -> Self {
        let init = || {
            let audio = sdl.audio().ok()?;
            let (tx, music) = sync_channel(20);
            thread::spawn(move || {
                while let Some(mut track) = Track::open("PS5_Home_Menu") {
                    let mut any = false;
                    while let Some(buffer) = track.chunk() {
                        if tx.send(buffer).is_err() {
                            return;
                        }
                        any = true;
                    }
                    if !any {
                        return;
                    }
                }
            });
            let sounds = [
                "PS5_Startup",
                "PS5_Change",
                "PS5_Select",
                "Cancel",
                "Prompt_Enter",
            ]
            .iter()
            .map(|name| {
                let mut samples = Vec::new();
                if let Some(mut track) = Track::open(name) {
                    while let Some(block) = track.chunk() {
                        samples.extend(block);
                    }
                }
                samples
            })
            .collect();
            let spec = AudioSpecDesired {
                freq: Some(44100),
                channels: Some(2),
                samples: Some(512),
            };
            let device = audio
                .open_playback(None, &spec, |_| Mixer {
                    music,
                    sounds,
                    buffer: vec![],
                    index: 0,
                    active: Vec::with_capacity(8),
                    gain: 0.,
                    target: 1.,
                })
                .ok()?;
            device.resume();
            Some(device)
        };
        Self(if enabled { init() } else { None })
    }
    pub fn play(&mut self, cue: Cue) {
        if let Some(device) = &mut self.0 {
            let mut mixer = device.lock();
            if mixer.active.len() < 8 {
                mixer.active.push((cue as usize, 0));
            }
        }
    }
    pub fn audible(&mut self, on: bool) {
        if let Some(device) = &mut self.0 {
            device.lock().target = if on { 1. } else { 0. };
        }
    }
    pub fn available(&self) -> bool {
        self.0.is_some()
    }
}

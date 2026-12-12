//! Decoding WAV, OGG Vorbis and MP3 with symphonia (`docs/ARCHITECTURE.md` §9).
//!
//! [`load`] reads a whole file from memory and picks how it is kept: short sounds are
//! decoded into `i16` PCM ([`PcmSound`]), long ones stay compressed ([`EncodedSound`]) and
//! are decoded while they play by the music worker ([`crate::stream`]).

use std::fmt;
use std::io::Cursor;
use std::sync::Arc;

use symphonia::core::audio::conv::ConvertibleSample;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// Sounds longer than this are streamed instead of decoded at load. 10 s of 44.1 kHz stereo
/// `i16` is 1.7 MB; most effects are well under a second, most music loops are longer.
pub const STREAM_THRESHOLD_SECONDS: f64 = 10.0;

/// The highest sample rate a sound may have (studio formats stop at 384 kHz). A file's
/// header can claim any `u32`: at 4 GHz the "10 s" decode limit, the music ring buffer
/// (half a second of samples) and the resampling step per output frame would all be
/// billions, so such a file is refused instead.
pub const MAX_SAMPLE_RATE: u32 = 384_000;

/// Why a file cannot be played.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// Not a WAV, OGG Vorbis or MP3 file (or an unsupported variant of one).
    Unsupported(String),
    /// The file is a known format but broken.
    Broken(String),
    /// The file decodes to no samples at all.
    Empty,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::Unsupported(m) if m.is_empty() => {
                f.write_str("not a WAV, OGG Vorbis or MP3 sound")
            }
            DecodeError::Unsupported(m) => write!(f, "not a WAV, OGG Vorbis or MP3 sound ({m})"),
            DecodeError::Broken(m) => write!(f, "the sound file is broken ({m})"),
            DecodeError::Empty => f.write_str("the sound file has no sound in it"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// A short sound decoded into memory: interleaved `i16`, one or two channels.
#[derive(Debug, PartialEq, Eq)]
pub struct PcmSound {
    pub rate: u32,
    /// 1 (mono) or 2 (stereo); files with more channels keep the first two.
    pub channels: u16,
    pub samples: Vec<i16>,
}

impl PcmSound {
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels.max(1))
    }

    pub fn duration(&self) -> f64 {
        self.frames() as f64 / f64::from(self.rate.max(1))
    }
}

/// A long sound kept as its file's bytes; decoded while it plays.
#[derive(Debug)]
pub struct EncodedSound {
    pub bytes: Arc<[u8]>,
    /// Lowercase file extension, a hint for the format probe.
    pub extension: Option<String>,
    pub rate: u32,
    /// Channels after decoding (1 or 2).
    pub channels: u16,
    /// Length in seconds when the file says it (`None` for some MP3 and OGG files).
    pub duration: Option<f64>,
}

/// A loaded sound, decoded or streamed.
#[derive(Clone, Debug)]
pub enum Sound {
    Pcm(Arc<PcmSound>),
    Stream(Arc<EncodedSound>),
}

impl Sound {
    pub fn is_stream(&self) -> bool {
        matches!(self, Sound::Stream(_))
    }

    pub fn rate(&self) -> u32 {
        match self {
            Sound::Pcm(p) => p.rate,
            Sound::Stream(s) => s.rate,
        }
    }

    pub fn channels(&self) -> u16 {
        match self {
            Sound::Pcm(p) => p.channels,
            Sound::Stream(s) => s.channels,
        }
    }

    /// Length in seconds, if known.
    pub fn duration(&self) -> Option<f64> {
        match self {
            Sound::Pcm(p) => Some(p.duration()),
            Sound::Stream(s) => s.duration,
        }
    }
}

/// Loads a sound from a whole file in memory. Short sounds (up to
/// [`STREAM_THRESHOLD_SECONDS`]) are decoded now; longer ones are checked (the first
/// packet must decode) and kept compressed.
pub fn load(bytes: Vec<u8>, extension: Option<&str>) -> Result<Sound, DecodeError> {
    load_with_threshold(bytes, extension, STREAM_THRESHOLD_SECONDS)
}

/// [`load`] with another length limit for decoding at load (tests: 0 streams everything).
pub fn load_with_threshold(
    bytes: Vec<u8>,
    extension: Option<&str>,
    threshold_seconds: f64,
) -> Result<Sound, DecodeError> {
    // Sound files come from games of strangers; a decoder bug on a malformed file must be a
    // load error, not the end of the game (or of the editor).
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        load_unguarded(bytes, extension, threshold_seconds)
    }))
    .unwrap_or_else(|_| Err(DecodeError::Broken("the decoder failed".to_owned())))
}

fn load_unguarded(
    bytes: Vec<u8>,
    extension: Option<&str>,
    threshold_seconds: f64,
) -> Result<Sound, DecodeError> {
    let bytes: Arc<[u8]> = Arc::from(bytes);
    let extension = extension.map(str::to_ascii_lowercase);
    let mut reader = Reader::open(Arc::clone(&bytes), extension.as_deref())?;
    let known_long = reader.duration.is_some_and(|d| d > threshold_seconds);
    let encoded = |reader: &Reader| {
        Sound::Stream(Arc::new(EncodedSound {
            bytes: Arc::clone(&bytes),
            extension: extension.clone(),
            rate: reader.rate,
            channels: reader.channels,
            duration: reader.duration,
        }))
    };
    if known_long {
        // Decode one packet so a broken file is an error of the load, not of the play.
        let mut first = Vec::new();
        reader.next_f32(&mut first)?;
        return Ok(encoded(&reader));
    }
    let limit =
        (threshold_seconds * f64::from(reader.rate)) as usize * usize::from(reader.channels);
    let mut samples: Vec<i16> = Vec::new();
    let mut chunk = Vec::new();
    while reader.next_i16(&mut chunk)? {
        samples.extend_from_slice(&chunk);
        if samples.len() > limit {
            // The file did not say how long it is, and it is long: stream it.
            return Ok(encoded(&reader));
        }
    }
    if samples.is_empty() {
        return Err(DecodeError::Empty);
    }
    Ok(Sound::Pcm(Arc::new(PcmSound {
        rate: reader.rate,
        channels: reader.channels,
        samples,
    })))
}

/// A format reader and decoder over a file in memory (also used by the music worker).
pub(crate) struct Reader {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    pub rate: u32,
    pub channels: u16,
    pub duration: Option<f64>,
    scratch_f32: Vec<f32>,
    scratch_i16: Vec<i16>,
}

fn unsupported(e: SymError) -> DecodeError {
    match e {
        // The probe found no format: say only what the file is not.
        SymError::Unsupported(m) if m.contains("no suitable format reader") => {
            DecodeError::Unsupported(String::new())
        }
        SymError::Unsupported(m) => DecodeError::Unsupported(m.to_owned()),
        // The probe ran out of data before it found a format (an empty or tiny file).
        SymError::IoError(_) => DecodeError::Unsupported(String::new()),
        other => DecodeError::Broken(other.to_string()),
    }
}

impl Reader {
    pub(crate) fn open(bytes: Arc<[u8]>, extension: Option<&str>) -> Result<Reader, DecodeError> {
        let mss = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = extension {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(unsupported)?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| DecodeError::Unsupported("no audio track".to_owned()))?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or_else(|| DecodeError::Unsupported("no audio track".to_owned()))?;
        let rate = params
            .sample_rate
            .filter(|&r| r > 0)
            .ok_or_else(|| DecodeError::Unsupported("unknown sample rate".to_owned()))?;
        if rate > MAX_SAMPLE_RATE {
            return Err(DecodeError::Unsupported(format!(
                "sample rate {rate} Hz, at most {MAX_SAMPLE_RATE} Hz"
            )));
        }
        let source_channels = params.channels.as_ref().map_or(0, |c| c.count());
        let duration = track
            .num_frames
            .map(|n| n as f64 / f64::from(rate))
            .filter(|d| d.is_finite());
        let id = track.id;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(unsupported)?;
        Ok(Reader {
            format,
            decoder,
            track: id,
            rate,
            // Unknown before the first packet: assume stereo, corrected by `next_*`.
            channels: if source_channels == 1 { 1 } else { 2 },
            duration,
            scratch_f32: Vec::new(),
            scratch_i16: Vec::new(),
        })
    }

    pub(crate) fn next_f32(&mut self, out: &mut Vec<f32>) -> Result<bool, DecodeError> {
        let got = next_packet(
            self.format.as_mut(),
            self.decoder.as_mut(),
            self.track,
            &mut self.scratch_f32,
            out,
        )?;
        Ok(self.update_channels(got))
    }

    fn next_i16(&mut self, out: &mut Vec<i16>) -> Result<bool, DecodeError> {
        let got = next_packet(
            self.format.as_mut(),
            self.decoder.as_mut(),
            self.track,
            &mut self.scratch_i16,
            out,
        )?;
        Ok(self.update_channels(got))
    }

    fn update_channels(&mut self, got: Option<usize>) -> bool {
        match got {
            Some(channels) => {
                self.channels = if channels == 1 { 1 } else { 2 };
                true
            }
            None => false,
        }
    }
}

/// Decodes the next packet of track `track` into `out` (interleaved, at most two channels).
/// Returns the file's channel count, or `None` at the end of the file.
fn next_packet<S: ConvertibleSample>(
    format: &mut dyn FormatReader,
    decoder: &mut dyn AudioDecoder,
    track: u32,
    scratch: &mut Vec<S>,
    out: &mut Vec<S>,
) -> Result<Option<usize>, DecodeError> {
    out.clear();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => return Ok(None),
            // Some readers report the end of the data as an unexpected EOF.
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                return Ok(None);
            }
            Err(SymError::ResetRequired) => return Ok(None),
            Err(e) => return Err(DecodeError::Broken(e.to_string())),
        };
        if packet.track_id != track {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(buf) => buf,
            // A damaged packet is skipped (players do the same).
            Err(SymError::DecodeError(_)) => continue,
            Err(e) => return Err(DecodeError::Broken(e.to_string())),
        };
        if decoded.frames() == 0 {
            continue;
        }
        let channels = decoded.spec().channels().count().max(1);
        decoded.copy_to_vec_interleaved(scratch);
        let keep = channels.min(2);
        if channels == keep {
            out.extend_from_slice(scratch);
        } else {
            for frame in scratch.chunks_exact(channels) {
                out.extend_from_slice(&frame[..keep]);
            }
        }
        return Ok(Some(channels));
    }
}

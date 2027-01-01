use crate::load::DecodeBudget;
use crate::{AssetError, ProjectPath, fits};

const MAX_FILE_BYTES: usize = 256 * 1024 * 1024;
const MAX_FRAMES: usize = 10_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clip {
    pub rate: u32,
    pub channels: u16,
    pub samples: Vec<i16>,
}

fn supported(rate: u32, channels: u16) -> bool {
    (8_000..=48_000).contains(&rate) && matches!(channels, 1 | 2)
}

fn whole_frames(samples: usize, channels: u16) -> bool {
    let channels = usize::from(channels);
    samples.is_multiple_of(channels) && (1..=MAX_FRAMES).contains(&(samples / channels))
}

impl Clip {
    pub(super) fn check(&self, id: &str) -> Result<(), AssetError> {
        fits(
            supported(self.rate, self.channels),
            "clip",
            id,
            "needs one or two channels at 8,000 to 48,000 Hz",
        )?;
        fits(
            whole_frames(self.samples.len(), self.channels),
            "clip",
            id,
            "must contain 1 to 10,000,000 complete frames",
        )
    }

    pub fn from_wav(path: &ProjectPath, bytes: &[u8]) -> Result<Self, AssetError> {
        Self::decode_wav(path, bytes, &mut DecodeBudget::full())
    }

    pub(super) fn decode_wav(
        path: &ProjectPath,
        bytes: &[u8],
        budget: &mut DecodeBudget,
    ) -> Result<Self, AssetError> {
        let file = path.as_str();
        let invalid = |problem: &str| {
            AssetError::new(
                "asset.invalid_data",
                format!("The WAV {file:?} {problem}."),
                "Export a WAV of at most 256 MiB with 1 to 10,000,000 complete frames.",
            )
            .in_file(file)
        };
        if bytes.len() > MAX_FILE_BYTES {
            return Err(invalid("exceeds 256 MiB"));
        }
        let (mut format, data) = wav_chunks(bytes)
            .ok_or_else(|| invalid("has a damaged RIFF header or chunk layout"))?;
        let damaged = || invalid("has a damaged format chunk");
        let encoding = u16::from_le_bytes(take(&mut format).ok_or_else(damaged)?);
        let channels = u16::from_le_bytes(take(&mut format).ok_or_else(damaged)?);
        let rate = u32::from_le_bytes(take(&mut format).ok_or_else(damaged)?);
        let byte_rate = u32::from_le_bytes(take(&mut format).ok_or_else(damaged)?);
        let frame_bytes = u16::from_le_bytes(take(&mut format).ok_or_else(damaged)?);
        let bits = u16::from_le_bytes(take(&mut format).ok_or_else(damaged)?);
        if encoding != 1 || bits != 16 || !supported(rate, channels) {
            return Err(AssetError::new(
                "asset.unsupported_format",
                format!("The WAV {file:?} uses format {encoding}, {bits} bits, {channels} channels and {rate} Hz."),
                "Export 16-bit PCM with one or two channels at 8,000 to 48,000 Hz.",
            )
            .in_file(file));
        }
        if !format.is_empty() {
            let extra = u16::from_le_bytes(take(&mut format).ok_or_else(damaged)?);
            if usize::from(extra) != format.len() {
                return Err(damaged());
            }
        }
        if channels.checked_mul(2) != Some(frame_bytes)
            || rate.checked_mul(u32::from(frame_bytes)) != Some(byte_rate)
        {
            return Err(damaged());
        }
        let (samples, partial) = data.as_chunks::<2>();
        if !partial.is_empty() || !whole_frames(samples.len(), channels) {
            return Err(invalid("must contain 1 to 10,000,000 complete frames"));
        }
        budget.charge::<i16>(samples.len(), path)?;
        Ok(Self {
            rate,
            channels,
            samples: samples.iter().copied().map(i16::from_le_bytes).collect(),
        })
    }
}

fn take<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
    let (head, rest) = bytes.split_first_chunk()?;
    *bytes = rest;
    Some(*head)
}

fn wav_chunks(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut riff = bytes.strip_prefix(b"RIFF")?;
    let size = u32::from_le_bytes(take(&mut riff)?);
    if usize::try_from(size).ok()? != riff.len() {
        return None;
    }
    let mut remaining = riff.strip_prefix(b"WAVE")?;
    let mut format = None;
    let mut data = None;
    while !remaining.is_empty() {
        let tag = take::<4>(&mut remaining)?;
        let length = u32::from_le_bytes(take(&mut remaining)?);
        let payload = remaining.split_off(..usize::try_from(length).ok()?)?;
        if !length.is_multiple_of(2) {
            remaining.split_off_first()?;
        }
        match &tag {
            b"fmt " if format.is_none() => format = Some(payload),
            b"data" if format.is_some() && data.is_none() => data = Some(payload),
            b"fmt " | b"data" => return None,
            _ => {}
        }
    }
    Some((format?, data?))
}

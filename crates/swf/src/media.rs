//! Bitmap and sound tags: `DefineBitsLossless2`, `DefineSound`, `StartSound`,
//! `SoundStreamHead2` and `SoundStreamBlock`.

use anicraft_audio::Pcm;
use anicraft_doc::{Bitmap, Sound, SoundSync};
use crate::writer::Writer;

/// `DefineBitsLossless2` (format 5: premultiplied ARGB32, zlib). `char_id` is the character id.
pub(crate) fn define_bits_lossless2(char_id: u16, bitmap: &Bitmap) -> Result<Vec<u8>, String> {
    let px = bitmap.pixels().ok_or_else(|| format!("bitmap {} cannot be decoded", bitmap.name))?;
    let mut raw = Vec::with_capacity(px.rgba.len());
    for pixel in px.rgba.as_slice().as_chunks::<4>().0 {
        let a = f32::from(pixel[3]) / 255.0;
        // SWF v19 DefineBitsLossless2 format 5: premultiplied ARGB (A, R, G, B).
        raw.push(pixel[3]);
        raw.push((f32::from(pixel[0]) * a).round() as u8);
        raw.push((f32::from(pixel[1]) * a).round() as u8);
        raw.push((f32::from(pixel[2]) * a).round() as u8);
    }
    let z = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6);
    let mut w = Writer::new();
    w.u16(char_id);
    w.u8(5); // 32-bit ARGB
    w.u16(px.width as u16);
    w.u16(px.height as u16);
    w.bytes(&z);
    Ok(w.into_bytes())
}

/// The four SWF sample rates, nearest-first.
fn rate_code(rate: u32) -> (u8, u32) {
    const RATES: [(u8, u32); 4] = [(0, 5512), (1, 11025), (2, 22050), (3, 44100)];
    RATES.iter().copied().min_by_key(|&(_, r)| r.abs_diff(rate)).unwrap_or((3, 44100))
}

/// Linear resampling to `dst_rate`, returning interleaved f32 samples.
fn resample(pcm: &Pcm, dst_rate: u32) -> Vec<f32> {
    let ch = usize::from(pcm.channels.max(1));
    let frames = pcm.frames();
    if frames == 0 || pcm.rate == dst_rate {
        return pcm.samples.clone();
    }
    let out_frames = (frames as f64 * f64::from(dst_rate) / f64::from(pcm.rate.max(1))).round() as usize;
    let mut out = Vec::with_capacity(out_frames * ch);
    for i in 0..out_frames {
        let pos = i as f64 * f64::from(pcm.rate) / f64::from(dst_rate);
        let i0 = pos.floor() as usize;
        let frac = (pos - i0 as f64) as f32;
        let i1 = (i0 + 1).min(frames.saturating_sub(1));
        for c in 0..ch {
            let a = pcm.samples[i0 * ch + c];
            let b = pcm.samples[i1 * ch + c];
            out.push(a + (b - a) * frac);
        }
    }
    out
}

/// A sound prepared for export: interleaved 16-bit little-endian PCM at a SWF sample rate.
pub(crate) struct PreparedSound {
    pub rate_code: u8,
    pub rate: u32,
    pub channels: u16,
    /// Interleaved 16-bit little-endian samples.
    pub pcm16: Vec<u8>,
    /// Frames (samples per channel).
    pub frames: u32,
}

pub(crate) fn prepare_sound(sound: &Sound) -> Result<PreparedSound, String> {
    let dec = sound.decoded().ok_or_else(|| format!("sound {} cannot be decoded", sound.name))?;
    let (code, rate) = rate_code(dec.pcm.rate);
    let samples = resample(&dec.pcm, rate);
    let channels = dec.pcm.channels.max(1);
    let frames = (samples.len() / usize::from(channels)) as u32;
    let mut pcm16 = Vec::with_capacity(samples.len() * 2);
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        pcm16.extend_from_slice(&v.to_le_bytes());
    }
    Ok(PreparedSound { rate_code: code, rate, channels, pcm16, frames })
}

/// `DefineSound` (uncompressed 16-bit little-endian). `char_id` is the sound character id.
pub(crate) fn define_sound(char_id: u16, p: &PreparedSound) -> Vec<u8> {
    let mut w = Writer::new();
    w.u16(char_id);
    w.bits(3, 4); // SoundFormat = uncompressed little-endian
    w.bits(u32::from(p.rate_code), 2);
    w.bit(true); // 16-bit
    w.bit(p.channels == 2); // stereo
    w.u32(p.frames);
    w.bytes(&p.pcm16);
    w.into_bytes()
}

/// `StartSound` with a `SoundInfo`. `sync` picks the info flags; `loop_count` is written when
/// looping (0 loops forever for event sounds).
pub(crate) fn start_sound(char_id: u16, sync: SoundSync, repeat: u32, looping: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.u16(char_id);
    // SoundInfo
    w.bits(0, 2); // reserved
    w.bit(sync == SoundSync::Stop); // SyncStop
    w.bit(sync == SoundSync::Start); // SyncNoMultiple
    w.bit(false); // HasEnvelope
    let has_loops = looping || repeat > 1;
    w.bit(has_loops); // HasLoops
    w.bit(false); // HasOutPoint
    w.bit(false); // HasInPoint
    if has_loops {
        let count = if looping { 0 } else { repeat.clamp(1, 0xffff) as u16 };
        w.u16(count);
    }
    w.into_bytes()
}

/// `SoundStreamHead2` body (without the tag header). `samples_per_frame` is the per-frame
/// sample count of each `SoundStreamBlock`.
pub(crate) fn sound_stream_head(p: &PreparedSound, samples_per_frame: u16) -> Vec<u8> {
    let mut w = Writer::new();
    w.bits(0, 4); // reserved
    w.bits(u32::from(p.rate_code), 2); // PlaybackSoundRate
    w.bit(true); // 16-bit playback
    w.bit(p.channels == 2); // stereo playback
    w.bits(3, 4); // StreamSoundCompression = uncompressed little-endian
    w.bits(u32::from(p.rate_code), 2);
    w.bit(true); // 16-bit
    w.bit(p.channels == 2);
    w.u16(samples_per_frame);
    w.into_bytes()
}

/// `SoundStreamBlock` for one frame's worth of interleaved 16-bit PCM.
pub(crate) fn sound_stream_block(pcm16: &[u8]) -> Vec<u8> {
    pcm16.to_vec()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn rate_codes_choose_nearest() {
        assert_eq!(rate_code(44100).0, 3);
        assert_eq!(rate_code(22050).0, 2);
        assert_eq!(rate_code(48000).0, 3);
        assert_eq!(rate_code(8000).0, 0, "5512 Hz is nearest to 8000");
    }

    #[test]
    fn resample_preserves_rate_and_channel_count() {
        let pcm = Pcm::new(22050, 1, vec![0.0, 1.0, 0.0, -1.0]).unwrap();
        let out = resample(&pcm, 44100);
        assert_eq!(out.len(), 8, "doubled the frames");
        let pcm = Pcm::new(44100, 1, vec![0.0, 1.0, 0.0, -1.0]).unwrap();
        assert_eq!(resample(&pcm, 44100), pcm.samples);
    }

    #[test]
    fn define_sound_uses_uncompressed_16bit() {
        let p = PreparedSound { rate_code: 3, rate: 44100, channels: 1, pcm16: vec![0, 0, 1, 0], frames: 2 };
        let body = define_sound(7, &p);
        assert_eq!(&body[0..2], &[7, 0]);
        // Format(3, 4 bits) Rate(3, 2 bits) Size(16-bit = 1) Type(mono = 0) = 0b0011_1110.
        assert_eq!(body[2], 0b0011_1110);
    }
}

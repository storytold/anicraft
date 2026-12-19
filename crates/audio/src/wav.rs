//! WAV (RIFF WAVE) writing via `craft-audio`.

pub use craft_audio::wav_stream::{Bits, append, header};

/// A whole WAV file in memory (empty when it would not fit a WAV's 4 GB limit).
pub fn encode(rate: u32, channels: u16, samples: &[f32], bits: Bits) -> Vec<u8> {
    let depth = match bits {
        Bits::Int16 => craft_audio::BitDepth::Int16,
        Bits::Int24 => craft_audio::BitDepth::Int24,
        Bits::Float32 => craft_audio::BitDepth::Float32,
    };
    let buf = craft_audio::AudioBuffer::from_interleaved(rate, channels, samples);
    let opts = craft_audio::EncodeOptions::new(craft_audio::EncodeFormat::Wav).with_bit_depth(depth);
    craft_audio::encode(&buf, &opts).unwrap_or_default()
}

/// Whether `data` is a standard RIFF WAVE file holding plain mono or stereo PCM or IEEE float
/// samples (format tags 1 or 3, directly or as a WAVE_FORMAT_EXTENSIBLE sub-format), which
/// browsers play directly without re-encoding.
pub fn is_plain_pcm(data: &[u8]) -> bool {
    if data.get(..4) != Some(b"RIFF") || data.get(8..12) != Some(b"WAVE") {
        return false;
    }
    let mut at = 12usize;
    for _ in 0..64 {
        let Some(body) = at.checked_add(8) else { return false };
        let Some(head) = data.get(at..body) else { return false };
        let Some((id, size_bytes)) = head.split_at_checked(4) else { return false };
        let Ok(size_arr) = <[u8; 4]>::try_from(size_bytes) else { return false };
        let size = u32::from_le_bytes(size_arr) as usize;
        if id == b"fmt " {
            let Some(fmt) = data.get(body..body.saturating_add(16)) else { return false };
            let (Some(t), Some(ch)) = (fmt.get(0..2).and_then(|b| b.try_into().ok()), fmt.get(2..4).and_then(|b| b.try_into().ok())) else {
                return false;
            };
            let tag = match u16::from_le_bytes(t) {
                // WAVE_FORMAT_EXTENSIBLE: the sub-format GUID (at 24) starts with the real tag.
                0xFFFE if size >= 40 => data.get(body.saturating_add(24)..body.saturating_add(26)).and_then(|b| b.try_into().ok()).map_or(0, u16::from_le_bytes),
                tag => tag,
            };
            return size >= 16 && matches!(tag, 1 | 3) && matches!(u16::from_le_bytes(ch), 1 | 2);
        }
        let Some(next) = body.checked_add(size).and_then(|p| p.checked_add(size & 1)) else {
            return false;
        };
        at = next;
    }
    false
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::{AudioError, decode};

    const PCM: u16 = 1;
    const EXTENSIBLE: u16 = 0xFFFE;

    #[test]
    fn streaming_blocks_round_trip_all_formats() {
        let samples = [0.25, -0.5, 0.0, 0.75, -1.0, 0.5];
        for bits in [Bits::Int16, Bits::Int24, Bits::Float32] {
            let mut bytes = header(48_000, 2, bits, 3).unwrap();
            for block in samples.chunks(2) {
                append(&mut bytes, block, bits);
            }
            let decoded = decode(&bytes).unwrap();
            assert_eq!((decoded.rate, decoded.channels, decoded.frames()), (48_000, 2, 3));
            assert_eq!(decoded.samples, samples);
        }
    }

    #[test]
    fn sixteen_bit_round_trips_bit_exactly() {
        let src: Vec<i16> = vec![0, 1, -1, 32_767, -32_768, 12_345, -54, 7];
        let f: Vec<f32> = src.iter().map(|&v| f32::from(v) / 32_768.0).collect();
        let wav = encode(22_050, 2, &f, Bits::Int16);
        let p = decode(&wav).unwrap();
        assert_eq!((p.rate, p.channels, p.frames()), (22_050, 2, 4));
        assert_eq!(p.samples, f);
        let again = encode(22_050, 2, &p.samples, Bits::Int16);
        assert_eq!(again, wav, "bit-identical after a round trip");
    }

    #[test]
    fn every_sample_format_reads_to_the_same_values() {
        let vals = [0.0f32, 0.5, -0.5, 0.25];
        for bits in [Bits::Int16, Bits::Int24, Bits::Float32] {
            let p = decode(&encode(48_000, 1, &vals, bits)).unwrap();
            for (a, b) in p.samples.iter().zip(vals) {
                assert!((a - b).abs() < 1e-4, "{bits:?}: {a} vs {b}");
            }
        }
        // 8-bit unsigned, written by hand: 128 is silence.
        let mut w = header(8000, 1, Bits::Int16, 0).unwrap();
        w[34] = 8; // bits per sample
        w[32] = 1; // block align
        w.truncate(40);
        w.extend_from_slice(&4u32.to_le_bytes());
        w.extend_from_slice(&[128, 255, 0, 192]);
        let p = decode(&w).unwrap();
        assert_eq!(p.samples, vec![0.0, 127.0 / 128.0, -1.0, 0.5]);
    }

    #[test]
    fn extensible_surround_keeps_front_left_and_right_and_skips_unknown_chunks() {
        // 6 channels of 16-bit in a WAVE_FORMAT_EXTENSIBLE fmt, after a LIST chunk of odd size.
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF\0\0\0\0WAVE");
        w.extend_from_slice(b"LIST");
        w.extend_from_slice(&3u32.to_le_bytes());
        w.extend_from_slice(b"abc\0"); // odd size: one pad byte
        w.extend_from_slice(b"fmt ");
        w.extend_from_slice(&40u32.to_le_bytes());
        w.extend_from_slice(&EXTENSIBLE.to_le_bytes());
        w.extend_from_slice(&6u16.to_le_bytes());
        w.extend_from_slice(&44_100u32.to_le_bytes());
        w.extend_from_slice(&(44_100u32 * 12).to_le_bytes());
        w.extend_from_slice(&12u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(&22u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(&0x3fu32.to_le_bytes());
        w.extend_from_slice(&PCM.to_le_bytes());
        w.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71]);
        w.extend_from_slice(b"data");
        w.extend_from_slice(&12u32.to_le_bytes());
        for v in [16_384i16, -16_384, 1, 2, 3, 4] {
            w.extend_from_slice(&v.to_le_bytes());
        }
        let p = decode(&w).unwrap();
        assert_eq!((p.channels, p.samples.clone()), (2, vec![0.5, -0.5]));
        // Surround is re-encoded for HTML; the same layout in stereo is embedded as stored.
        assert!(!is_plain_pcm(&w));
        let ch = w.windows(4).position(|c| c == b"fmt ").unwrap() + 10;
        w[ch..ch + 2].copy_from_slice(&2u16.to_le_bytes());
        assert!(is_plain_pcm(&w));
    }

    #[test]
    fn unsupported_and_damaged_files_say_so() {
        let mut w = header(8000, 1, Bits::Int16, 4).unwrap();
        append(&mut w, &[0.0; 4], Bits::Int16);
        w[20] = 99; // unknown WAV codec tag
        assert!(matches!(decode(&w), Err(AudioError::Unsupported(_) | AudioError::Unreadable)));
        let mut ok = header(8000, 1, Bits::Int16, 4).unwrap();
        append(&mut ok, &[0.0; 4], Bits::Int16);
        assert!(decode(&ok[..36]).is_err(), "no data chunk");
        assert_eq!(decode(&ok[..20]), Err(AudioError::Unreadable), "fmt cut short");
        // A data chunk claiming more than there is reads what is there.
        let mut long = ok.clone();
        long[40..44].copy_from_slice(&1_000_000u32.to_le_bytes());
        assert_eq!(decode(&long).unwrap().frames(), 4);
        assert!(header(8000, 2, Bits::Float32, u64::MAX / 2).is_none(), "past the 4 GB limit");
    }

    /// Standard IMA ADPCM step-size and step-index delta tables (mono 4-bit, format tag 0x0011).
    const IMA_STEP: [i32; 89] = [
        7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190,
        209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499,
        2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350,
        22385, 24623, 27086, 29794, 32767,
    ];
    const IMA_INDEX: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];

    /// Builds a minimal mono 4-bit IMA ADPCM WAV (format tag 0x0011, 64-byte blocks = 121 samples
    /// each) from `samples` (truncated to whole blocks).
    fn build_ima_adpcm_wav(rate: u32, samples: &[i16]) -> Vec<u8> {
        const BLOCK_ALIGN: usize = 64;
        const SAMPLES_PER_BLOCK: usize = (BLOCK_ALIGN - 4) * 2 + 1; // 121
        let mut data = Vec::new();
        let mut index = 0i32;
        let mut total_samples = 0u32;
        for chunk in samples.as_chunks::<SAMPLES_PER_BLOCK>().0 {
            let mut pred = i32::from(chunk[0]);
            // Block header: initial 16-bit predictor (also sample 0), step index, reserved 0.
            data.extend_from_slice(&chunk[0].to_le_bytes());
            data.push(index as u8);
            data.push(0);
            let mut encode_nibble = |target: i16| -> u8 {
                let step = IMA_STEP[index as usize];
                let mut diff = i32::from(target) - pred;
                let mut nib = if diff < 0 {
                    diff = -diff;
                    8
                } else {
                    0
                };
                let mut vpdiff = step >> 3;
                if diff >= step {
                    nib |= 4;
                    diff -= step;
                    vpdiff += step;
                }
                if diff >= (step >> 1) {
                    nib |= 2;
                    diff -= step >> 1;
                    vpdiff += step >> 1;
                }
                if diff >= (step >> 2) {
                    nib |= 1;
                    vpdiff += step >> 2;
                }
                pred = if nib & 8 != 0 { pred - vpdiff } else { pred + vpdiff }.clamp(-32_768, 32_767);
                index = (index + IMA_INDEX[nib as usize]).clamp(0, 88);
                nib
            };
            // Remaining 120 samples packed two per byte, low nibble first.
            for &[s0, s1] in chunk[1..].as_chunks::<2>().0 {
                let lo = encode_nibble(s0);
                let hi = encode_nibble(s1);
                data.push(lo | (hi << 4));
            }
            total_samples += SAMPLES_PER_BLOCK as u32;
        }
        let avg_bytes = rate * BLOCK_ALIGN as u32 / SAMPLES_PER_BLOCK as u32;
        let riff_size = (4 + (8 + 20) + (8 + 4) + (8 + data.len())) as u32;
        let mut w = Vec::with_capacity(riff_size as usize + 8);
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&riff_size.to_le_bytes());
        w.extend_from_slice(b"WAVE");
        // fmt chunk: 18-byte WAVEFORMATEX + 2-byte samples_per_block.
        w.extend_from_slice(b"fmt ");
        w.extend_from_slice(&20u32.to_le_bytes());
        w.extend_from_slice(&0x0011u16.to_le_bytes()); // WAVE_FORMAT_DVI_ADPCM (IMA ADPCM)
        w.extend_from_slice(&1u16.to_le_bytes()); // mono
        w.extend_from_slice(&rate.to_le_bytes());
        w.extend_from_slice(&avg_bytes.to_le_bytes());
        w.extend_from_slice(&(BLOCK_ALIGN as u16).to_le_bytes());
        w.extend_from_slice(&4u16.to_le_bytes()); // 4 bits per sample
        w.extend_from_slice(&2u16.to_le_bytes()); // cbSize
        w.extend_from_slice(&(SAMPLES_PER_BLOCK as u16).to_le_bytes());
        // fact chunk: total decoded sample frames.
        w.extend_from_slice(b"fact");
        w.extend_from_slice(&4u32.to_le_bytes());
        w.extend_from_slice(&total_samples.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(data.len() as u32).to_le_bytes());
        w.extend_from_slice(&data);
        w
    }

    /// Standard MS ADPCM predictor coefficients and adaptation table (mono 4-bit, format tag 0x0002).
    const MS_COEFF: [(i16, i16); 7] = [(256, 0), (512, -256), (0, 0), (192, 64), (240, 0), (460, -208), (392, -232)];
    const MS_ADAPT: [i32; 16] = [230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230];

    /// Builds a minimal mono 4-bit MS ADPCM WAV (format tag 0x0002, 64-byte blocks = 116 samples
    /// each) using predictor 0 (first-order: `pred = samp1`) from `samples` (truncated to whole blocks).
    fn build_ms_adpcm_wav(rate: u32, samples: &[i16]) -> Vec<u8> {
        const BLOCK_ALIGN: usize = 64;
        const SAMPLES_PER_BLOCK: usize = (BLOCK_ALIGN - 7) * 2 + 2; // 116
        let mut data = Vec::new();
        let mut total_samples = 0u32;
        for chunk in samples.as_chunks::<SAMPLES_PER_BLOCK>().0 {
            let mut delta = 256i32;
            let mut s1 = i32::from(chunk[1]);
            // Block header: predictor index 0, initial delta, sample 1, sample 0 (output is s2 then s1).
            data.push(0);
            data.extend_from_slice(&(delta as i16).to_le_bytes());
            data.extend_from_slice(&chunk[1].to_le_bytes());
            data.extend_from_slice(&chunk[0].to_le_bytes());
            let mut encode_nibble = |target: i16| -> u8 {
                // Predictor 0 has coefficients (256, 0), so the predicted sample is s1.
                let err = i32::from(target) - s1;
                let round = if err >= 0 { delta / 2 } else { -(delta / 2) };
                let nib = ((err + round) / delta).clamp(-8, 7);
                s1 = (s1 + nib * delta).clamp(-32_768, 32_767);
                let u = (nib & 0x0f) as usize;
                delta = ((MS_ADAPT[u] * delta) / 256).max(16);
                u as u8
            };
            // Remaining 114 samples packed two per byte, high nibble first.
            for &[t0, t1] in chunk[2..].as_chunks::<2>().0 {
                let hi = encode_nibble(t0);
                let lo = encode_nibble(t1);
                data.push((hi << 4) | lo);
            }
            total_samples += SAMPLES_PER_BLOCK as u32;
        }
        let avg_bytes = rate * BLOCK_ALIGN as u32 / SAMPLES_PER_BLOCK as u32;
        let riff_size = (4 + (8 + 50) + (8 + 4) + (8 + data.len())) as u32;
        let mut w = Vec::with_capacity(riff_size as usize + 8);
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&riff_size.to_le_bytes());
        w.extend_from_slice(b"WAVE");
        // fmt chunk: 18-byte WAVEFORMATEX + 32-byte extra (samples_per_block, num_coef, 7 pairs).
        w.extend_from_slice(b"fmt ");
        w.extend_from_slice(&50u32.to_le_bytes());
        w.extend_from_slice(&0x0002u16.to_le_bytes()); // WAVE_FORMAT_ADPCM (MS ADPCM)
        w.extend_from_slice(&1u16.to_le_bytes()); // mono
        w.extend_from_slice(&rate.to_le_bytes());
        w.extend_from_slice(&avg_bytes.to_le_bytes());
        w.extend_from_slice(&(BLOCK_ALIGN as u16).to_le_bytes());
        w.extend_from_slice(&4u16.to_le_bytes()); // 4 bits per sample
        w.extend_from_slice(&32u16.to_le_bytes()); // cbSize
        w.extend_from_slice(&(SAMPLES_PER_BLOCK as u16).to_le_bytes());
        w.extend_from_slice(&(MS_COEFF.len() as u16).to_le_bytes());
        for (c1, c2) in MS_COEFF {
            w.extend_from_slice(&c1.to_le_bytes());
            w.extend_from_slice(&c2.to_le_bytes());
        }
        w.extend_from_slice(b"fact");
        w.extend_from_slice(&4u32.to_le_bytes());
        w.extend_from_slice(&total_samples.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(data.len() as u32).to_le_bytes());
        w.extend_from_slice(&data);
        w
    }

    /// A smooth 250 Hz sine wave at 8 kHz (half full scale), used to check ADPCM waveform tracking.
    fn adpcm_sine(n: usize) -> Vec<i16> {
        (0..n).map(|i| (((i as f64) * std::f64::consts::TAU * 250.0 / 8000.0).sin() * 16_000.0).round() as i16).collect()
    }

    fn check_adpcm_waveform(label: &str, decoded: &crate::Pcm, source: &[i16]) {
        assert_eq!((decoded.rate, decoded.channels, decoded.frames()), (8000, 1, source.len()), "{label}: shape");
        let peak = decoded.samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!((0.35..0.65).contains(&peak), "{label}: peak {peak}");
        let mut sq_err = 0.0f64;
        for (&got, &want) in decoded.samples.iter().zip(source) {
            let err = f64::from(got) - f64::from(want) / 32_768.0;
            sq_err += err * err;
        }
        let rms_err = (sq_err / source.len() as f64).sqrt();
        assert!(rms_err < 0.05, "{label}: decoded samples drifted from source (rms error {rms_err:.4})");
        let crossings = decoded.samples.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
        let src_crossings = source.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
        assert!(crossings.abs_diff(src_crossings) <= 4, "{label}: {crossings} crossings vs {src_crossings}");
    }

    #[test]
    fn ima_and_ms_adpcm_wavs_decode_and_truncated_files_fail_cleanly() {
        assert!(is_plain_pcm(&encode(8000, 1, &[0.0; 8], Bits::Int16)));
        assert!(is_plain_pcm(&encode(8000, 2, &[0.0; 8], Bits::Int16)));
        assert!(is_plain_pcm(&header(8000, 2, Bits::Float32, 4).unwrap()));

        let ima_src = adpcm_sine(121 * 4);
        let ima = build_ima_adpcm_wav(8000, &ima_src);
        assert_eq!(crate::Format::sniff(&ima), Some(crate::Format::Wav));
        assert!(!is_plain_pcm(&ima));
        check_adpcm_waveform("IMA ADPCM", &decode(&ima).unwrap(), &ima_src);

        let ms_src = adpcm_sine(116 * 4);
        let ms = build_ms_adpcm_wav(8000, &ms_src);
        assert_eq!(crate::Format::sniff(&ms), Some(crate::Format::Wav));
        assert!(!is_plain_pcm(&ms));
        check_adpcm_waveform("MS ADPCM", &decode(&ms).unwrap(), &ms_src);

        // Truncated ADPCM files: header cuts and cuts with no full block return Err, never panic.
        for (label, bytes) in [("IMA", &ima), ("MS", &ms)] {
            let data_body = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
            for cut in [0, 4, 12, 20, 36, data_body - 4, data_body, data_body + 3] {
                assert!(decode(&bytes[..cut.min(bytes.len())]).is_err(), "{label}: expected error at cut {cut}");
            }
            for cut in [data_body + 16, data_body + 63, data_body + 64, bytes.len() - 1] {
                let _ = decode(&bytes[..cut.min(bytes.len())]);
            }
        }
    }
}

//! What a recording is made of before an engine hears it.

pub use motile_protocol::voice::SAMPLE_RATE;

/// Resamples by averaging what each output sample covers, which also keeps out what is too high
/// to show at the lower rate.
pub fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || from == 0 || samples.is_empty() {
        return samples.to_vec();
    }
    let step = from as f64 / to as f64;
    let count = (samples.len() as f64 / step).floor() as usize;
    let sample = |index: usize| {
        let start = index as f64 * step;
        if step < 1.0 {
            let at = start.floor() as usize;
            let next = (at + 1).min(samples.len() - 1);
            let fraction = (start - at as f64) as f32;
            return samples[at] * (1.0 - fraction) + samples[next] * fraction;
        }
        let end = (start + step).min(samples.len() as f64);
        let (first, last) = (start.floor() as usize, (end.ceil() as usize).min(samples.len()));
        let slice = &samples[first..last.max(first + 1)];
        slice.iter().sum::<f32>() / slice.len() as f32
    };
    (0..count).map(sample).collect()
}

/// 20 milliseconds, what loudness is measured over.
const WINDOW: usize = (SAMPLE_RATE / 50) as usize;
/// How much quiet is kept before and after what is said.
const MARGIN: usize = SAMPLE_RATE as usize / 5;

fn is_loud(chunk: &[f32]) -> bool {
    let power = chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len() as f32;
    power.sqrt() > 0.01
}

/// Something in the samples, at `SAMPLE_RATE`, is louder than a whisper.
pub fn has_sound(samples: &[f32]) -> bool {
    samples.chunks(WINDOW).any(is_loud)
}

/// The samples from a little before the first sound to a little after the last; none for
/// silence. Whisper makes up words in the quiet it is given.
pub fn trim_silence(samples: &[f32]) -> &[f32] {
    let Some(first) = samples.chunks(WINDOW).position(is_loud) else { return &[] };
    let last = samples.chunks(WINDOW).rposition(is_loud).unwrap_or(first);
    let start = (first * WINDOW).saturating_sub(MARGIN);
    let end = ((last + 1) * WINDOW + MARGIN).min(samples.len());
    &samples[start..end]
}

/// When the last sound in the samples ends, in seconds.
pub fn speech_end(samples: &[f32]) -> f32 {
    let last = samples.chunks(WINDOW).rposition(is_loud).map_or(0, |at| (at + 1) * WINDOW);
    last as f32 / SAMPLE_RATE as f32
}

/// What Whisper writes for quiet it hears as words.
const MADE_UP: [&str; 6] = ["thank you", "thanks for watching", "thank you for watching", "you", "after", "bye"];

/// Whether a segment Whisper wrote, starting at `start` seconds, is one it made up of the quiet
/// after the last sound, which ends at `speech_end`.
pub fn is_made_up(text: &str, start: f32, speech_end: f32) -> bool {
    let words: String = text.chars().filter(|char| char.is_alphanumeric() || char.is_whitespace()).collect();
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    start >= speech_end - 0.1 && MADE_UP.contains(&words.as_str())
}

/// Whisper's text without what it writes for sounds that aren't words, like `[BLANK_AUDIO]`.
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut depth = 0;
    for char in text.chars() {
        match char {
            '[' => depth += 1,
            ']' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(char),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampling_keeps_the_length_in_time() {
        let samples = vec![0.5; 48_000];
        let out = resample(&samples, 48_000, 16_000);
        assert_eq!(out.len(), 16_000);
        assert!(out.iter().all(|sample| (sample - 0.5).abs() < 1e-6));
        assert_eq!(resample(&samples[..8_000], 8_000, 16_000).len(), 16_000);
    }

    #[test]
    fn resampling_averages_away_what_is_too_high() {
        let alternating: Vec<f32> = (0..48_000).map(|i| if i % 2 == 0 { 1.0 } else { -1.0 }).collect();
        let out = resample(&alternating, 48_000, 16_000);
        assert!(out.iter().all(|sample| sample.abs() <= 1.0 / 3.0 + 1e-6));
    }

    #[test]
    fn silence_has_no_sound_and_speech_has() {
        assert!(!has_sound(&vec![0.001; 16_000]));
        let tone: Vec<f32> = (0..16_000).map(|i| (i as f32 * 0.1).sin() * 0.2).collect();
        assert!(has_sound(&tone));
    }

    #[test]
    fn silence_is_trimmed_to_a_margin_around_what_is_said() {
        let mut samples = vec![0.0; 32_000];
        let tone: Vec<f32> = (0..16_000).map(|i| (i as f32 * 0.1).sin() * 0.2).collect();
        samples.extend(&tone);
        samples.extend(vec![0.001; 48_000]);

        let trimmed = trim_silence(&samples);

        assert_eq!(trimmed.len(), 16_000 + 2 * 3_200);
        assert!(trim_silence(&[0.001; 16_000]).is_empty());
        assert!((speech_end(&samples) - 3.0).abs() < 0.03);
    }

    #[test]
    fn only_what_whisper_makes_up_of_the_quiet_after_the_last_word_is_dropped() {
        assert!(is_made_up(" After.", 3.2, 3.0));
        assert!(is_made_up("Thank you.", 3.0, 3.05));
        assert!(!is_made_up(" After.", 1.0, 3.0));
        assert!(!is_made_up(" After the meeting.", 3.2, 3.0));
    }

    #[test]
    fn clean_drops_the_marks_for_sounds() {
        assert_eq!(clean(" [BLANK_AUDIO] Merhaba,  dünya. [Music]"), "Merhaba, dünya.");
        assert_eq!(clean(" Hello there"), "Hello there");
    }
}

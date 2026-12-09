//! Writing out a recording as it comes: a quick pass over all of it now and then while it goes
//! on, and the last pass once it ends.

use std::future::Future;
use std::pin::Pin;

use tokio::sync::mpsc;

use crate::audio::{SAMPLE_RATE, trim_silence};

/// How much more has to be said before the next preview.
const PREVIEW_EVERY: usize = SAMPLE_RATE as usize;
/// The longest recording that is written out.
const MAX_SAMPLES: usize = motile_protocol::voice::MAX_SECONDS as usize * SAMPLE_RATE as usize;

/// Takes samples at `SAMPLE_RATE` from `audio` until it closes, then answers with what `pass`
/// makes of them all. While `preview` is on, `pass` is also run, with `true`, over what has come
/// whenever another second has, and `text` is told what it makes of it. Every pass hears the
/// samples without the silence around what is said, and none runs over silence.
pub async fn dictate<F>(
    mut audio: mpsc::UnboundedReceiver<Vec<f32>>,
    preview: bool,
    pass: impl Fn(Vec<f32>, bool) -> F,
    mut text: impl FnMut(String),
) -> anyhow::Result<String>
where
    F: Future<Output = anyhow::Result<String>>,
{
    let mut samples: Vec<f32> = Vec::new();
    let mut previewed = 0;
    let mut running: Option<Pin<Box<F>>> = None;
    loop {
        let wants = preview && running.is_none() && samples.len() >= previewed + PREVIEW_EVERY;
        if wants {
            previewed = samples.len();
            let said = trim_silence(&samples);
            if !said.is_empty() {
                running = Some(Box::pin(pass(said.to_vec(), true)));
            }
        }
        tokio::select! {
            chunk = audio.recv() => match chunk {
                Some(chunk) => {
                    let room = MAX_SAMPLES.saturating_sub(samples.len());
                    samples.extend_from_slice(&chunk[..chunk.len().min(room)]);
                }
                None => break,
            },
            written = async { running.as_mut().expect("a preview runs").await }, if running.is_some() => {
                running = None;
                match written {
                    Ok(written) if !written.is_empty() => text(written),
                    Ok(_) => {}
                    Err(error) => tracing::debug!("a preview of the dictation failed: {error:#}"),
                }
            }
        }
    }
    drop(running);
    let said = trim_silence(&samples);
    if said.is_empty() {
        return Ok(String::new());
    }
    pass(said.to_vec(), false).await
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    fn tone(count: usize) -> Vec<f32> {
        (0..count).map(|at| (at as f32 * 0.1).sin() * 0.2).collect()
    }

    #[tokio::test]
    async fn previews_come_as_seconds_do_and_the_last_pass_hears_everything() {
        let (send, audio) = mpsc::unbounded_channel();
        let passes = Arc::new(Mutex::new(Vec::new()));
        let seen = passes.clone();
        let pass = move |samples: Vec<f32>, preview: bool| {
            seen.lock().unwrap().push((samples.len(), preview));
            async move { Ok(format!("{} samples", samples.len())) }
        };
        let previews = Arc::new(Mutex::new(Vec::new()));
        let told = previews.clone();
        let writing = tokio::spawn(dictate(audio, true, pass, move |text| told.lock().unwrap().push(text)));

        for _ in 0..25 {
            send.send(tone(1_600)).unwrap();
            tokio::task::yield_now().await;
        }
        drop(send);
        let text = writing.await.unwrap().unwrap();

        assert_eq!(text, "40000 samples");
        let passes = passes.lock().unwrap();
        assert_eq!(passes.last(), Some(&(40_000, false)));
        assert!(passes[..passes.len() - 1].iter().all(|(count, preview)| *preview && *count >= 16_000));
        assert!(!previews.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn without_previews_only_the_last_pass_runs() {
        let (send, audio) = mpsc::unbounded_channel();
        let pass = |samples: Vec<f32>, preview: bool| async move {
            assert!(!preview);
            Ok(samples.len().to_string())
        };
        send.send(tone(40_000)).unwrap();
        drop(send);

        assert_eq!(dictate(audio, false, pass, |_| panic!("no preview")).await.unwrap(), "40000");
    }

    #[tokio::test]
    async fn the_passes_hear_what_is_said_without_the_silence_after_it() {
        let (send, audio) = mpsc::unbounded_channel();
        let pass = |samples: Vec<f32>, _| async move { Ok(samples.len().to_string()) };
        send.send(tone(16_000)).unwrap();
        send.send(vec![0.0; 80_000]).unwrap();
        drop(send);

        assert_eq!(dictate(audio, false, pass, |_| {}).await.unwrap(), "19200");
    }

    #[tokio::test]
    async fn silence_is_not_written_out() {
        let (send, audio) = mpsc::unbounded_channel();
        send.send(vec![0.0; 48_000]).unwrap();
        drop(send);

        let pass = |_: Vec<f32>, _| async { anyhow::Ok("Thank you.".to_owned()) };
        assert_eq!(dictate(audio, true, pass, |_| panic!("no preview")).await.unwrap(), "");
    }
}

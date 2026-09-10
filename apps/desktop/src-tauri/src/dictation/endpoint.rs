//! Sample-clock endpointing; independent of model tokens and worker latency.
use std::collections::VecDeque;
pub const RATE: usize = 16_000;
pub const FRAME: usize = 320;
pub const MAX_SEGMENT: usize = RATE * 60;
#[derive(Default)]
pub struct Endpoint {
    pre: VecDeque<f32>,
    segment: Vec<f32>,
    frame: Vec<f32>,
    silence: usize,
    voiced: usize,
    noise: f32,
    limited: bool,
    whole_utterance: bool,
}
impl Endpoint {
    pub fn push(&mut self, samples: &[f32], pauses: bool) -> Vec<Vec<f32>> {
        let mut finished = vec![];
        // Preserve final-on-stop input, including quiet/short speech. Voice gating
        // applies only to pause-delimited live phrases.
        if !pauses {
            self.whole_utterance = true;
            self.segment.extend_from_slice(samples);
            while self.segment.len() >= MAX_SEGMENT {
                self.limited = true;
                finished.push(self.segment.drain(..MAX_SEGMENT).collect());
            }
            return finished;
        }

        for &sample in samples {
            self.frame.push(sample);
            if self.frame.len() < FRAME {
                continue;
            }
            let rms = (self.frame.iter().map(|x| x * x).sum::<f32>() / FRAME as f32).sqrt();
            let speech = rms > (self.noise * 3.0).max(0.008);
            if !speech {
                self.noise = self.noise * 0.98 + rms.min(0.01) * 0.02;
            }
            if self.segment.is_empty() && !speech {
                self.pre.extend(self.frame.drain(..));
                while self.pre.len() > RATE / 5 {
                    self.pre.pop_front();
                }
                continue;
            }
            if self.segment.is_empty() {
                self.segment.extend(self.pre.drain(..));
            }
            self.segment.append(&mut self.frame);
            if speech {
                self.voiced += FRAME;
                self.silence = 0;
            } else {
                self.silence += FRAME;
            }
            if self.segment.len() >= MAX_SEGMENT {
                self.limited = true;
                if let Some(segment) = self.finish() {
                    finished.push(segment);
                }
            }
            if pauses && self.silence >= RATE * 600 / 1000 {
                if let Some(segment) = self.finish() {
                    finished.push(segment);
                }
            }
        }
        finished
    }
    pub fn full(&self) -> bool {
        self.limited
    }
    pub fn finish(&mut self) -> Option<Vec<f32>> {
        self.segment.append(&mut self.frame);
        let segment = std::mem::take(&mut self.segment);
        let voiced = std::mem::take(&mut self.voiced);
        self.silence = 0;
        self.pre.clear();
        ((self.whole_utterance && !segment.is_empty()) || voiced >= RATE * 160 / 1000)
            .then_some(segment)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pause_is_sample_based_and_tail_finalizes_once() {
        let mut e = Endpoint::default();
        assert!(e.push(&vec![0.1; RATE], true).is_empty());
        assert_eq!(e.push(&vec![0.; RATE * 600 / 1000], true).len(), 1);
        assert!(e.finish().is_none());
        e.push(&vec![0.1; RATE / 2], true);
        assert!(e.finish().is_some());
        assert!(e.finish().is_none());
    }
    #[test]
    fn silence_and_short_noise_do_not_make_phrases() {
        let mut e = Endpoint::default();
        e.push(&vec![0.; RATE], true);
        assert!(e.finish().is_none());
        e.push(&vec![0.1; FRAME], true);
        assert!(e.finish().is_none());
    }
    #[test]
    fn final_on_stop_keeps_pauses_inside_one_utterance() {
        let mut e = Endpoint::default();
        e.push(&vec![0.1; RATE], false);
        assert!(e.push(&vec![0.; RATE], false).is_empty());
        assert!(e.finish().is_some());
    }
    #[test]
    fn continuous_speech_has_a_bounded_segment_and_signals_stop() {
        let mut endpoint = Endpoint::default();
        let segments = endpoint.push(&vec![0.1; MAX_SEGMENT + FRAME], false);
        assert!(endpoint.full());
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].len(), MAX_SEGMENT);
    }
    #[test]
    fn final_on_stop_preserves_quiet_short_audio_without_voice_gating() {
        let mut e = Endpoint::default();
        e.push(&[0.001; 73], false);
        assert_eq!(e.finish().unwrap().len(), 73);
        assert!(e.finish().is_none());
    }
}

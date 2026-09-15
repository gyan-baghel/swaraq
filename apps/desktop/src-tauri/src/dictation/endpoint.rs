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

/**
 * Source for the AudioWorklet processor that pulls raw PCM off the mic.
 *
 * This is shipped as a string and instantiated from a blob URL rather than as
 * a bundled module: `addModule` needs a real URL, and a blob keeps dev and
 * production builds on exactly the same code path instead of relying on
 * bundler-specific worklet handling.
 *
 * The processor runs on the audio thread, where `sampleRate` is a global
 * supplied by the engine. It forwards every 128-frame render quantum to the
 * main thread and does no buffering of its own.
 */
export const PCM_PROCESSOR_NAME = "pcm-capture";

export const PCM_WORKLET_SOURCE = /* js */ `
class PcmCapture extends AudioWorkletProcessor {
  constructor() {
    super();
    this.muted = false;
    this.port.onmessage = (event) => {
      if (event.data && event.data.type === "mute") this.muted = !!event.data.value;
    };
  }

  process(inputs) {
    const channel = inputs[0] && inputs[0][0];
    // No input yet (or the track ended): stay alive and wait.
    if (!channel) return true;
    if (this.muted) return true;

    let sumSquares = 0;
    for (let i = 0; i < channel.length; i++) sumSquares += channel[i] * channel[i];

    // Copy: the render quantum buffer is reused by the engine after we return.
    this.port.postMessage(
      { samples: new Float32Array(channel), rms: Math.sqrt(sumSquares / channel.length) },
    );
    return true;
  }
}

registerProcessor(${JSON.stringify(PCM_PROCESSOR_NAME)}, PcmCapture);
`;

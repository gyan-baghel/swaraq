import type { AudioResult } from "../types";
import { PCM_PROCESSOR_NAME, PCM_WORKLET_SOURCE } from "./pcmWorklet";

/** What the speech models expect. Requesting it here lets the browser do the
 *  resampling, so no codec or resampler is needed anywhere downstream. */
export const TARGET_SAMPLE_RATE = 16_000;

/** Join render quanta into the single contiguous buffer the backend wants. */
export function concatSamples(chunks: Float32Array[]): Float32Array {
  const total = chunks.reduce((sum, chunk) => sum + chunk.length, 0);
  const out = new Float32Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    out.set(chunk, offset);
    offset += chunk.length;
  }
  return out;
}

/**
 * Captures microphone audio as 16 kHz mono float PCM.
 *
 * Deliberately not `MediaRecorder`: that yields WebM/Opus, which would then
 * have to be decoded, and `decodeAudioData` support for Opus on WebKitGTK
 * depends on which GStreamer plugins happen to be installed. Reading raw
 * frames off an AudioWorklet sidesteps codecs entirely.
 */
export class AudioRecorder {
  private context: AudioContext | null = null;
  private stream: MediaStream | null = null;
  private source: MediaStreamAudioSourceNode | null = null;
  private node: AudioWorkletNode | null = null;
  private chunks: Float32Array[] = [];
  private paused = false;

  async requestPermission(deviceId = "default"): Promise<void> {
    this.dispose();
    this.stream = await navigator.mediaDevices.getUserMedia({
      audio:
        deviceId === "default"
          ? { channelCount: 1, echoCancellation: true, noiseSuppression: true }
          : { deviceId: { exact: deviceId }, channelCount: 1 },
    });
  }

  async listDevices(): Promise<MediaDeviceInfo[]> {
    const devices = await navigator.mediaDevices.enumerateDevices();
    return devices.filter((device) => device.kind === "audioinput");
  }

  /** Begin buffering. `onLevel` receives a 0..1 RMS envelope for metering. */
  async start(onLevel?: (rms: number) => void): Promise<void> {
    if (!this.stream) throw new Error("Microphone permission is required.");
    this.chunks = [];
    this.paused = false;

    const context = new AudioContext({ sampleRate: TARGET_SAMPLE_RATE });
    this.context = context;

    const blob = new Blob([PCM_WORKLET_SOURCE], {
      type: "application/javascript",
    });
    const url = URL.createObjectURL(blob);
    try {
      await context.audioWorklet.addModule(url);
    } finally {
      URL.revokeObjectURL(url);
    }

    this.node = new AudioWorkletNode(context, PCM_PROCESSOR_NAME, {
      numberOfInputs: 1,
      numberOfOutputs: 0,
      channelCount: 1,
    });
    this.node.port.onmessage = (
      event: MessageEvent<{ samples: Float32Array; rms: number }>,
    ) => {
      this.chunks.push(event.data.samples);
      onLevel?.(event.data.rms);
    };

    this.source = context.createMediaStreamSource(this.stream);
    this.source.connect(this.node);
    // No connection to `destination`: an output edge would echo the mic back
    // through the speakers. A worklet with zero outputs is pulled regardless.

    if (context.state === "suspended") await context.resume();
  }

  pause(): void {
    if (!this.node || this.paused) return;
    this.paused = true;
    this.node.port.postMessage({ type: "mute", value: true });
  }

  resume(): void {
    if (!this.node || !this.paused) return;
    this.paused = false;
    this.node.port.postMessage({ type: "mute", value: false });
  }

  get isPaused(): boolean {
    return this.paused;
  }

  /** Stop capture and hand back everything buffered so far. */
  stop(): AudioResult {
    const samples = concatSamples(this.chunks);
    this.chunks = [];
    this.teardown();
    return {
      samples,
      sampleRate: TARGET_SAMPLE_RATE,
      durationSec: samples.length / TARGET_SAMPLE_RATE,
    };
  }

  dispose(): void {
    this.chunks = [];
    this.teardown();
  }

  private teardown(): void {
    this.paused = false;
    if (this.node) {
      this.node.port.onmessage = null;
      this.node.disconnect();
      this.node = null;
    }
    this.source?.disconnect();
    this.source = null;
    void this.context?.close().catch(() => undefined);
    this.context = null;
    this.stream?.getTracks().forEach((track) => track.stop());
    this.stream = null;
  }
}

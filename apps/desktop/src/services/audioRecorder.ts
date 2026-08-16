import type { AudioResult } from "../types";

export class AudioRecorder {
  private recorder: MediaRecorder | null = null;
  private stream: MediaStream | null = null;
  private chunks: Blob[] = [];

  async requestPermission(deviceId = "default"): Promise<void> {
    this.dispose();
    this.stream = await navigator.mediaDevices.getUserMedia({
      audio: deviceId === "default" ? true : { deviceId: { exact: deviceId } },
    });
  }

  async listDevices(): Promise<MediaDeviceInfo[]> {
    const devices = await navigator.mediaDevices.enumerateDevices();
    return devices.filter((device) => device.kind === "audioinput");
  }

  start(onEnded: (result: AudioResult) => void): void {
    if (!this.stream) throw new Error("Microphone permission is required.");
    this.chunks = [];
    const preferred = ["audio/webm;codecs=opus", "audio/mp4", "audio/webm"].find(
      (type) => MediaRecorder.isTypeSupported(type),
    );
    this.recorder = new MediaRecorder(this.stream, preferred ? { mimeType: preferred } : undefined);
    this.recorder.ondataavailable = (event) => {
      if (event.data.size > 0) this.chunks.push(event.data);
    };
    this.recorder.onstop = () => {
      const mimeType = this.recorder?.mimeType || preferred || "audio/webm";
      const blob = new Blob(this.chunks, { type: mimeType });
      onEnded({ blob, url: URL.createObjectURL(blob), mimeType });
      this.stopTracks();
    };
    this.recorder.start(250);
  }

  pause(): void {
    if (this.recorder?.state === "recording") this.recorder.pause();
  }

  resume(): void {
    if (this.recorder?.state === "paused") this.recorder.resume();
  }

  stop(): void {
    if (this.recorder && this.recorder.state !== "inactive") this.recorder.stop();
  }

  dispose(): void {
    if (this.recorder && this.recorder.state !== "inactive") this.recorder.stop();
    this.stopTracks();
    this.recorder = null;
  }

  private stopTracks(): void {
    this.stream?.getTracks().forEach((track) => track.stop());
    this.stream = null;
  }
}

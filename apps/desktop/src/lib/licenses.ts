/**
 * Third-party notices, and the one licence a user actively accepts.
 *
 * Every entry here was read from the dependency's own metadata (npm
 * `package.json`, crate `Cargo.toml`, or the bundled licence file) rather than
 * from memory — a wrong licence claim is worse than none.
 */

export interface Notice {
  name: string;
  license: string;
  url: string;
  /** Why it is in the build, in the user's terms. */
  role: string;
}

/**
 * Model weights are NOT covered by this repository's licence.
 *
 * Downloading a model is the one moment a user accepts someone else's terms,
 * so the prompt has to say so before the download starts rather than after.
 */
export const MODEL_LICENSE = {
  name: "NVIDIA Open Model License",
  url: "https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/",
} as const;

export const NOTICES: Notice[] = [
  {
    name: "NVIDIA Nemotron & Parakeet",
    license: "NVIDIA Open Model License",
    url: MODEL_LICENSE.url,
    role: "Speech recognition model weights, downloaded on request",
  },
  {
    name: "parakeet-rs",
    license: "MIT OR Apache-2.0",
    url: "https://crates.io/crates/parakeet-rs",
    role: "Runs the speech models",
  },
  {
    name: "ort (ONNX Runtime)",
    license: "MIT OR Apache-2.0",
    url: "https://crates.io/crates/ort",
    role: "Executes the models on this device",
  },
  {
    name: "Tauri",
    license: "Apache-2.0 OR MIT",
    url: "https://tauri.app",
    role: "Desktop application framework",
  },
  {
    name: "React",
    license: "MIT",
    url: "https://react.dev",
    role: "User interface",
  },
  {
    name: "Tailwind CSS",
    license: "MIT",
    url: "https://tailwindcss.com",
    role: "Styling",
  },
  {
    name: "Lucide",
    license: "ISC",
    url: "https://lucide.dev",
    role: "Icons",
  },
  {
    name: "Figtree",
    license: "SIL Open Font License 1.1",
    url: "https://github.com/erikdkennedy/figtree",
    role: "Typeface, bundled with the app",
  },
];

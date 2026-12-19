import type { TranscriptionAudio, TranscriptionResult } from "./types";

export function savedTranscript({ text }: TranscriptionResult) {
  if (text === null) return { status: "unavailable" } as const;
  if (!text.trim()) return { status: "empty" } as const;
  return { status: "ready", text } as const;
}

// The native reader validates multipart boundaries and the audio format. The
// player only accepts captured bytes, never a URL from a request or response.
const max_audio_bytes = 10 * 1024 * 1024;

export function savedAudio({ mime_type, data_base64 }: TranscriptionAudio) {
  if (mime_type === null && data_base64 === null) return;
  if (
    (mime_type !== "audio/wav" && mime_type !== "audio/mpeg") ||
    !data_base64 ||
    data_base64.length > Math.ceil(max_audio_bytes / 3) * 4
  )
    throw new Error("Unsupported audio capture");

  const binary = atob(data_base64);
  const wav = binary.startsWith("RIFF") && binary.slice(8, 12) === "WAVE";
  const mp3 =
    binary.startsWith("ID3") ||
    (binary.charCodeAt(0) === 0xff && (binary.charCodeAt(1) & 0xe0) === 0xe0);
  if (
    binary.length > max_audio_bytes ||
    !(mime_type === "audio/wav" ? wav : mp3)
  )
    throw new Error("Invalid audio capture");

  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < bytes.length; i++) bytes[i] = binary.charCodeAt(i);
  return new Blob([bytes], { type: mime_type });
}

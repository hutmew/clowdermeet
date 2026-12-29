import { nothing } from "../../gallery/gallery";
import { picture, samples } from "../../gallery/samples";
import type { RecordingFile, RecordingSummary, TextServices } from "../../generated/protocol";
import { FilesView, type FilesProps, type Listing } from "./FilesView";
import type { Player } from "./Player";
import type { TextActions } from "./TextsRow";

// For the gallery only: the one recording that the design shows, and the ways in which its list can stand.
const { people } = samples;
const started_at = Date.UTC(2026, 11, 22, 5, 0, 0);

const voiceOf = (display_name: string, megabytes: number): RecordingFile => ({
  name: `${display_name}.wav`,
  size_bytes: megabytes * 1_000_000,
  kind: { type: "participant_audio", participant_id: display_name, display_name },
});

export const recording: RecordingSummary = {
  id: "sample",
  video: "complete",
  started_at,
  ended_at: started_at + 852_000,
  interrupted: false,
  files: [
    { name: "video.mp4", size_bytes: 84_200_000, kind: { type: "composite_video" } },
    { name: "mixed.wav", size_bytes: 9_400_000, kind: { type: "mixed_audio" } },
    voiceOf(people.C, 3.6),
    voiceOf(people.B, 3.8),
    voiceOf(people.D, 3.5),
    voiceOf(people.A, 3.6),
    { name: "manifest.json", size_bytes: 2000, kind: { type: "manifest" } },
  ],
  texts: {
    told_speech: false,
    told_summary: false,
    speech_by_host: false,
    summary_by_host: false,
    transcript: { status: "none" },
    summary: { status: "none" },
    version: "",
  },
};

/** Both are outside this server, so people are told of them. */
export const sampleServices: TextServices = {
  speech: { name: "ElevenLabs", outside: true },
  summary: { name: "Anthropic", outside: true },
};

type Sample = Pick<FilesProps, "titled"> & {
  listing?: Listing;
  /** The file that is open, and how far it is. */
  open?: { file: "video.mp4" | "mixed.wav"; playing: boolean; seconds: number };
  /** The file that could not be opened. */
  failed?: string;
  onFullscreen?: Player["onFullscreen"];
  /** What is different for whoever looks at the transcripts. Without it this is the host. */
  texts?: Partial<TextActions>;
};

const fileUrl = (id: string, name: string) => `#${id}/${name}`;

/** The room's side panel and the pages after a call show the same. */
export function sampleFiles({ listing, open, failed, onFullscreen = nothing, texts, ...look }: Sample = {}) {
  return (
    <FilesView
      listing={listing ?? { kind: "list", recordings: [recording], services: null }}
      player={{
        open: open ? { url: fileUrl(recording.id, open.file), ...open, length: 852 } : null,
        failed: failed ? fileUrl(recording.id, failed) : null,
        // Without an address there is nothing to load, and the drawn picture stands for the first one.
        media: { ref: (element) => (element && picture(0).attach(element)) || undefined, onError: nothing },
        onToggle: nothing,
        openAt: nothing,
        onSeek: nothing,
        onFullscreen,
      }}
      fileUrl={fileUrl}
      texts={{
        controls: true,
        url: ({ id }) => fileUrl(id, "transcript.txt"),
        onMake: nothing,
        onStop: nothing,
        onOpen: nothing,
        problem: null,
        ...texts,
      }}
      {...look}
    />
  );
}

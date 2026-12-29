// A page with nothing but the player of the recordings. gallery.spec.ts loads it from the dev server and presses its
// buttons, because a second to begin with can only be tried with a real element and a real file.
import { createRoot } from "react-dom/client";
import type { RecordingSummary } from "../src/generated/protocol";
import { PlayerView, usePlayer } from "../src/ui/records/Player";

const recording: RecordingSummary = {
  id: "one",
  video: "none",
  started_at: 0,
  ended_at: 60_000,
  interrupted: false,
  files: [],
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

/** A minute of silence, which a browser can seek in. */
function silence(): string {
  const rate = 8_000;
  const size = rate * 60;
  const header = new DataView(new ArrayBuffer(44));
  const write = (at: number, letters: string) =>
    [...letters].forEach((letter, i) => header.setUint8(at + i, letter.charCodeAt(0)));
  write(0, "RIFF");
  header.setUint32(4, 36 + size, true);
  write(8, "WAVEfmt ");
  header.setUint32(16, 16, true);
  header.setUint16(20, 1, true);
  header.setUint16(22, 1, true);
  header.setUint32(24, rate, true);
  header.setUint32(28, rate, true);
  header.setUint16(32, 1, true);
  header.setUint16(34, 8, true);
  write(36, "data");
  header.setUint32(40, size, true);
  return URL.createObjectURL(new Blob([header, new Uint8Array(size).fill(128)], { type: "audio/wav" }));
}

const files = [silence(), silence()];

function Page() {
  const player = usePlayer();
  const { open } = player;
  return (
    <main>
      {files.flatMap((url, i) =>
        [0, 10, 40].map((second) => (
          <button key={`${i} ${second}`} type="button" onClick={() => player.openAt(url, recording, second)}>
            {`file ${i + 1} at ${second}`}
          </button>
        )),
      )}
      {open && (
        <PlayerView
          player={player}
          open={open}
          label="音声"
          video={false}
          onToggle={() => player.onToggle(open.url, recording)}
        />
      )}
    </main>
  );
}

const place = document.body.appendChild(document.createElement("div"));
createRoot(place).render(<Page />);

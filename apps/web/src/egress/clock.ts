import type { RecordingClock } from "../generated/protocol";

/** How many answers the best one is taken from. */
const remembered = 10;

/** The time in the audio files, as the server tells it. Asking also tells the server that this page lives. */
export class AudioClock {
  private readonly answers: { took: number; ahead: number }[] = [];
  private readonly token: string;

  constructor(token: string) {
    this.token = token;
  }

  /** Asks once a second from now on. */
  run() {
    void this.ask().catch(() => {});
    setTimeout(() => this.run(), 1000);
  }

  private async ask() {
    const sent = performance.now();
    const answer = await fetch("/api/egress/clock", {
      method: "POST",
      headers: { authorization: `Bearer ${this.token}` },
      signal: AbortSignal.timeout(5000),
    });
    if (!answer.ok) return;
    const { position_ms }: RecordingClock = await answer.json();
    const now = performance.now();
    // The server looked at its clock at some moment in between.
    this.answers.push({ took: now - sent, ahead: position_ms - (sent + now) / 2 });
    if (this.answers.length > remembered) this.answers.shift();
  }

  /** The position in the audio files at a time of `performance.now()`, in ms. */
  at(time: number): number | null {
    const [first, ...others] = this.answers;
    if (!first) return null;
    return time + others.reduce((best, answer) => (answer.took < best.took ? answer : best), first).ahead;
  }
}

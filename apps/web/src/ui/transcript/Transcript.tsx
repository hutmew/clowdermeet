import { useEffect, useMemo, useRef, useState } from "react";
import {
  deleteSummary,
  deleteTranscript,
  getTranscript,
  makeSummary,
  recordingFileUrl,
  retryTranscript,
  stopSummary,
  stopTranscript,
  toApiFailure,
  transcriptTextUrl,
} from "../../api";
import type {
  RecordingSummary,
  Role,
  RoomId,
  SessionToken,
  TextServices,
  TranscriptLine,
} from "../../generated/protocol";
import { apiMessage, transcriptText } from "../../logic/messages";
import { isHostOrCoHost } from "../../logic/recording";
import { utcOffset } from "../../logic/transcript";
import { useChange, useFocusOnMount } from "../hooks";
import { useSay } from "../parts/Toast";
import { usePlayer } from "../records/Player";
import { lossByStopping, StopQuestion } from "../records/StopQuestion";
import { Ask } from "./Ask";
import { beginAt, playedLine } from "./playedLine";
import { DeleteQuestion, SummaryAgainQuestion, SummaryDeleteQuestion } from "./Questions";
import { whyRefused, type Refusal, type Wanted } from "./refused";
import {
  isOnItsWay,
  TranscriptView,
  type Place,
  type Pressed,
  type TranscriptActions,
  type TranscriptViewProps,
} from "./TranscriptView";
import { useLines } from "./useLines";
import { useReading } from "./useReading";

export type TranscriptProps = {
  roomId: RoomId;
  /** Absent for somebody who sees it by their login. */
  session?: SessionToken;
  /** At this moment. It decides what is offered. */
  role: Role;
  /**
   * From the list of recordings, which goes on being asked for beside this. Its `texts` have the state and the
   * percentage, and with another `version` the text is another one.
   */
  recording: RecordingSummary;
  /** Of the same list. */
  services: TextServices | null;
  place: Place;
  /** To the list, also after the transcript was deleted. */
  onBack: () => void;
  /** Something was begun, stopped or deleted here, and the list does not know it yet. */
  onChanged?: () => void;
};

type Question = {
  kind: "make" | "stop" | "delete" | "summary again" | "summary delete";
  /** Those that it names. They change only together with a word about that. */
  services: TextServices | null;
  busy: boolean;
  problem: string | null;
};

type About = keyof TranscriptViewProps["pressed"];

const noLines: TranscriptLine[] = [];

/** Asks the server for what was said in a recording, plays it, and has it corrected and made. */
export function Transcript(props: TranscriptProps) {
  const { roomId, session, role, recording, services, place, onBack, onChanged = () => {} } = props;
  const { id, texts } = recording;
  const { transcript, summary } = texts;
  const controls = isHostOrCoHost(role);
  const say = useSay();
  const heading = useFocusOnMount<HTMLHeadingElement>();
  const { reading, change } = useReading({ roomId, session, recording, onRefused: onChanged });
  const text = reading.kind === "there" ? reading.text : null;
  const { actions: lineActions, ...lines } = useLines({
    roomId,
    session,
    recording: id,
    lines: text?.lines ?? noLines,
    change,
    onChanged,
  });

  const [pressed, setPressed] = useState<TranscriptViewProps["pressed"]>({ transcript: null, summary: null });
  const press = (about: About, now: Pressed) => setPressed((all) => ({ ...all, [about]: now }));
  const [question, setQuestion] = useState<Question | null>(null);

  // The buttons wait for their answer, and then until the list knows what they did. One that comes earlier may be from
  // before. Why something did not work is of interest until it is made.
  const forget = (isOver: (last: Pressed) => boolean) =>
    setPressed(({ transcript, summary }) => {
      const still = (last: Pressed | null) => (last && (last.isAsking || !isOver(last)) ? last : null);
      return { transcript: still(transcript), summary: still(summary) };
    });
  useChange(recording, () => forget(({ problem }) => problem === null));
  const making = transcript.status === "complete" ? transcript.making : null;
  useChange(`${transcript.status} ${making?.whole} ${making?.state.status} ${summary.status}`, () => forget(() => true));

  const explain = (error: unknown, wanted?: Wanted, shown = services): Refusal | Promise<Refusal> =>
    wanted && shown
      ? whyRefused(error, shown, wanted, () => getTranscript(roomId, id, session))
      : { text: apiMessage(toApiFailure(error)) };

  /** For a button that asks nothing first. */
  async function run(about: About, what: () => Promise<unknown>, wanted?: Wanted) {
    if (isOnItsWay(pressed[about])) return;
    press(about, { isAsking: true, problem: null });
    let problem: string | null = null;
    try {
      await what();
    } catch (e) {
      const why = await explain(e, wanted);
      // Where the button was, there is something else in a moment.
      if (why.isBegun) say(why.text);
      else problem = why.text;
    }
    press(about, { isAsking: false, problem });
    onChanged();
  }

  /** For what stands in a question, which stays open if it does not work. */
  async function confirm(what: () => Promise<unknown>, then?: () => void, wanted?: Wanted) {
    const change = (part: Partial<Question>) => setQuestion((open) => open && { ...open, ...part });
    change({ busy: true, problem: null });
    try {
      await what();
      setQuestion(null);
      then?.();
    } catch (e) {
      const why = await explain(e, wanted, question?.services);
      change({ busy: false, problem: why.text, ...(why.now && { services: why.now.text_services }) });
    }
    onChanged();
  }

  const loss = lossByStopping(texts);
  const isReplaced = making?.whole === true && making.state.status !== "failed";
  // A question goes with the right to it, and with what it is about. It does not come back by itself.
  const isStill: Record<Question["kind"], boolean> = {
    make: true,
    stop: loss !== null,
    delete: transcript.status !== "none",
    "summary again": (summary.status === "complete" || summary.status === "failed") && !isReplaced,
    "summary delete": summary.status === "complete" || summary.status === "failed",
  };
  const isOver = question !== null && !(controls && isStill[question.kind]);
  useEffect(() => {
    if (isOver) setQuestion(null);
  }, [isOver]);

  const ask = (kind: Question["kind"]) => () => setQuestion({ kind, services, busy: false, problem: null });
  const stop = () => stopTranscript(roomId, id, session);
  const actions: TranscriptActions = {
    onMake: ask("make"),
    onRetry: () => services && void run("transcript", () => retryTranscript(roomId, id, services, session), "again"),
    onStop: loss ? ask("stop") : () => void run("transcript", stop),
    onDelete: ask("delete"),
    summary: {
      onMake: () => services && void run("summary", () => makeSummary(roomId, id, services, session), "summary"),
      onMakeAgain: ask("summary again"),
      onStop: () => void run("summary", () => stopSummary(roomId, id, session)),
      onDelete: ask("summary delete"),
    },
  };

  const player = usePlayer();
  const mixed = recording.files.find(({ kind }) => kind.type === "mixed_audio");
  const url = mixed ? recordingFileUrl(id, mixed.name) : null;
  const open = url !== null && player.open?.url === url ? player.open : null;
  const playedId = open && text ? playedLine(text.lines, open.seconds) : null;
  const isPlaying = open?.playing;
  const played = useMemo(
    () => (isPlaying === undefined ? null : { id: playedId, playing: isPlaying }),
    [playedId, isPlaying],
  );
  // Thousands of lines have these.
  const { onPlay, ...forLines } = useSame({
    ...lineActions,
    onPlay: (ms: number) => void (url && player.openAt(url, recording, beginAt(ms))),
  });

  function dialog({ kind, services: shown, busy, problem }: Question) {
    const props = { busy, problem, onCancel: () => setQuestion(null), onLostFocus: () => heading.current?.focus() };
    switch (kind) {
      case "make":
        return (
          shown && (
            <Ask
              {...{ roomId, session, recording }}
              services={shown}
              replaces={transcript.status === "complete"}
              onClose={(begun) => {
                setQuestion(null);
                if (!begun) return;
                press("transcript", { isAsking: false, problem: null });
                onChanged();
              }}
              onLostFocus={props.onLostFocus}
            />
          )
        );
      case "stop":
        return loss && <StopQuestion {...props} loss={loss} onConfirm={() => void confirm(stop)} />;
      case "delete": {
        const isDeleted = () => {
          onBack();
          say(transcriptText.delete.done);
        };
        const remove = () => void confirm(() => deleteTranscript(roomId, id, session), isDeleted);
        return <DeleteQuestion {...props} canMakeAgain={services !== null} onConfirm={remove} />;
      }
      case "summary again": {
        if (!shown?.summary) return null;
        const make = () => void confirm(() => makeSummary(roomId, id, shown, session), undefined, "summary");
        return <SummaryAgainQuestion {...props} {...{ texts }} services={shown} onConfirm={make} />;
      }
      case "summary delete": {
        const remove = () => void confirm(() => deleteSummary(roomId, id, session));
        return <SummaryDeleteQuestion {...props} onConfirm={remove} />;
      }
    }
  }

  return (
    <TranscriptView
      {...{ place, onBack, heading, recording, services, controls, reading, pressed, actions }}
      saveUrl={transcriptTextUrl(id, utcOffset(recording.started_at))}
      mix={url === null ? null : { url, player, onToggle: () => player.onToggle(url, recording) }}
      lines={{ ...lines, played, onPlay: url === null ? null : onPlay, actions: forLines }}
      dialog={question && !isOver && dialog(question)}
    />
  );
}

/** The same functions each time, which do what those of the last time would. */
function useSame<T extends Record<string, (...given: never[]) => void>>(functions: T): T {
  const latest = useRef(functions);
  latest.current = functions;
  const [same] = useState(() => {
    const names = Object.keys(functions);
    const each = names.map((name) => [name, (...given: never[]) => latest.current[name]!(...given)]);
    return Object.fromEntries(each) as T;
  });
  return same;
}

import { useEffect, useState, type ComponentProps } from "react";
import type { JoinResponse, RecordingAccess, RecordingId, Role } from "../../generated/protocol";
import type { EndReason } from "../../media";
import { useSay } from "../parts/Toast";
import { Files } from "../records/Files";
import { findRecording, useRecordings } from "../records/Recordings";
import { RecordsView } from "../records/RecordsView";
import { Transcript } from "../transcript/Transcript";
import { EndedView } from "./EndedView";

/** How the call ended, and how it stood with this person until then. */
export type Ending = {
  reason: EndReason;
  role: Role;
  access: RecordingAccess;
  /** Name of the account, if they were logged in. */
  loggedInAs: string | null;
};

type Props = { join: JoinResponse; ending: Ending; onRejoin: () => void };

/** After the call: why it is over, and what can be done now. */
export function Ended({ join, ending, onRejoin }: Props) {
  const { reason, loggedInAs } = ending;
  const page = { title: join.room_title, reason, onRejoin, home: loggedInAs !== null };
  // The recordings went with the place in the meeting, so nobody asks for them.
  if (reason === "removed") return <Removed {...page} />;
  return <WithRecords join={join} ending={ending} page={page} />;
}

type Page = Pick<ComponentProps<typeof EndedView>, "title" | "reason" | "onRejoin" | "home">;

function Removed(page: Page) {
  useNewPage();
  return <EndedView {...page} files={null} />;
}

/** The list stands below, and also on a page of its own. From both one gets to the transcripts. */
function WithRecords({ join, ending: { role, access }, page }: Omit<Props, "onRejoin"> & { page: Page }) {
  const { room_title: title } = join;
  const whose = { roomId: join.room_id, session: join.session_token, role };
  const recorded = useRecordings({ ...whose, access });
  const { step, openRecords, openTranscript } = useSteps();
  useNewPage(step);

  const recording = recorded && findRecording(recorded.listing, step.transcript);
  const back = () => window.history.back();
  if (recording) {
    return (
      <Transcript
        {...whose}
        recording={recording}
        services={recorded.services}
        place={{ kind: "page", title }}
        onBack={back}
        onChanged={recorded.refresh}
      />
    );
  }
  const files = (titled?: boolean) =>
    recorded && (
      <Files
        {...whose}
        listing={recorded.listing}
        titled={titled}
        onOpen={openTranscript}
        onChanged={recorded.refresh}
      />
    );
  if (step.records && recorded) return <RecordsView title={title} files={files()} onBack={back} />;
  return <EndedView {...page} onOpenRecords={recorded ? openRecords : undefined} files={files(true)} />;
}

/**
 * Each page begins at its top, without a notice that belonged to the one before. Only on the way between a transcript
 * and the list it stays: there it says what became of the transcript.
 */
function useNewPage({ records, transcript }: Step = {}) {
  const say = useSay();
  useEffect(() => {
    document.getElementById("root")?.scrollTo(0, 0);
  }, [records, transcript]);
  useEffect(() => {
    say("");
  }, [records, say]);
}

/** How far somebody has gone from the page after the call. The transcript stands behind the list. */
type Step = { records?: true; transcript?: RecordingId };

/** Steps in the browser's history, so that its Back button leads from there to here and not out of the app. */
function useSteps() {
  const [step, setStep] = useState<Step>({});
  useEffect(() => {
    const read = () => (window.history.state ?? {}) as Step;
    // After a reload of such a page the history still says so, but the person has been in the call since.
    const { records, transcript, ...state } = read();
    if (records) window.history.replaceState(state, "");
    const follow = () => {
      const { records, transcript } = read();
      setStep({ records, transcript });
    };
    window.addEventListener("popstate", follow);
    return () => window.removeEventListener("popstate", follow);
  }, []);

  function go(next: Step) {
    window.history.pushState({ ...window.history.state, ...next }, "");
    setStep(next);
  }
  return {
    step,
    openRecords: () => go({ records: true }),
    openTranscript(transcript: RecordingId) {
      // The way back leads to the list also from there.
      if (!step.records) go({ records: true });
      go({ records: true, transcript });
    },
  };
}

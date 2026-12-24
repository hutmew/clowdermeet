import { useEffect, useState, useSyncExternalStore } from "react";
import type { JoinResponse, Role } from "../generated/protocol";
import { mediaMessage, microphoneMessage, roleName, type MediaDevice } from "../logic/messages";
import {
  canSeeRecordings,
  formatDuration,
  parseRecordingMetadata,
  recordingAccess,
  recordingNotice,
} from "../logic/recording";
import {
  canChooseSpeaker,
  listDevices,
  needsPerson,
  onDevicesChanged,
  type CallSession,
  type CallSnapshot,
  type DeviceKind,
  type DeviceOption,
  type EndReason,
  type MediaFailure,
  type Person,
  type Tile,
} from "../media";
import { forgetStay, remember, type Choices } from "../stay";
import { DeviceSelect } from "./DeviceSelect";
import { useFocusOnMount, useNow } from "./hooks";
import { RecordingControl } from "./RecordingControl";
import { Recordings } from "./Recordings";
import { Sharing } from "./Sharing";
import { Video } from "./Video";

type Props = {
  join: JoinResponse;
  session: CallSession;
  joinProblem: Promise<string | null>;
  onEnded: (reason: EndReason) => void;
};

export function CallView({ join, session, joinProblem, onEnded }: Props) {
  const call = useSyncExternalStore(session.subscribe, session.getSnapshot);
  const [problem, setProblem] = useState<string | null>(null);
  const [showRecordings, setShowRecordings] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const heading = useFocusOnMount<HTMLHeadingElement>();
  const recording = parseRecordingMetadata(call.recordingMetadata);
  const access = recordingAccess(call.recordingMetadata, join.recording_access);
  const mayList = canSeeRecordings(join.role, access);

  useEffect(() => {
    if (call.status.kind === "ended") onEnded(call.status.reason);
  }, [call.status, onEnded]);

  useEffect(() => {
    let gone = false;
    void joinProblem.then((found) => {
      if (!gone && found) setProblem(found);
    });
    return () => {
      gone = true;
    };
  }, [joinProblem]);

  /** `choice` is what a reload brings back, if the action works. */
  async function run(device: MediaDevice, action: Promise<MediaFailure | null>, choice: Partial<Choices> = {}) {
    setProblem(null);
    const failure = await action;
    if (failure) setProblem(mediaMessage(device, failure));
    else remember(choice);
  }

  function setMicrophone(on: boolean) {
    session.setMicrophone(on);
    remember({ microphone: on });
  }

  function leave() {
    if (leaving) return;
    setLeaving(true);
    // On purpose, so this tab is not this participant any more.
    forgetStay();
    void session.leave();
  }

  return (
    <div className="call">
      <header className="call-header">
        <h1 ref={heading} tabIndex={-1}>
          {join.room_title}
        </h1>
        <span className="hint">あなたは{roleName[join.role]}です</span>
      </header>

      <section aria-label="お知らせ">
        <RecordingBanner recording={recording} mayList={mayList} />
        <p role="status" className="connection">
          {call.status.kind === "reconnecting" ? "接続が不安定です。再接続しています。" : ""}
        </p>
        {call.audioBlocked && (
          <p className="connection">
            ブラウザが音声の再生を止めています。
            <button type="button" onClick={() => void session.startAudio()}>
              音声を再生する
            </button>
          </p>
        )}
        <div role="alert" data-testid="microphone-notice">
          {call.micProblem && (
            <p className="problem">
              {microphoneMessage[call.micProblem]}
              {needsPerson(call.micProblem) && (
                <button type="button" onClick={() => setMicrophone(true)}>
                  もう一度試す
                </button>
              )}
            </p>
          )}
        </div>
        <div role="alert">
          {problem && (
            <p className="problem">
              {problem}
              <button type="button" onClick={() => setProblem(null)}>
                閉じる
              </button>
            </p>
          )}
        </div>
      </section>

      <div className="call-body">
        <main className="tiles" aria-label="映像">
          {call.tiles.map((tile) => (
            <TileView key={tile.key} tile={tile} />
          ))}
        </main>
        <aside className="sidebar">
          <People people={call.people} ownRole={join.role} />
          <Sharing role={join.role} roomId={join.room_id} session={join.session_token} access={access} />
          <Devices session={session} call={call} run={run} />
          {showRecordings && mayList && (
            <Recordings
              roomId={join.room_id}
              session={join.session_token}
              role={join.role}
              recordingStatus={recording?.status}
            />
          )}
        </aside>
      </div>

      <footer className="toolbar" aria-label="通話の操作">
        <button
          type="button"
          className={call.micSent ? "" : "off"}
          onClick={() => setMicrophone(!call.micOn)}
        >
          {call.micOn ? "ミュートする" : "ミュートを解除"}
        </button>
        <button
          type="button"
          className={call.cameraOn ? "" : "off"}
          onClick={() => void run("camera", session.setCamera(!call.cameraOn), { camera: !call.cameraOn })}
        >
          {call.cameraOn ? "カメラを切る" : "カメラを入れる"}
        </button>
        <button type="button" onClick={() => void run("screen", session.setScreenShare(!call.screenOn))}>
          {call.screenOn ? "画面共有を停止" : "画面を共有"}
        </button>
        <RecordingControl
          state={recording}
          role={join.role}
          roomId={join.room_id}
          session={join.session_token}
        />
        {mayList && (
          <button type="button" aria-expanded={showRecordings} onClick={() => setShowRecordings((v) => !v)}>
            録画一覧
          </button>
        )}
        <button type="button" className="leave" aria-disabled={leaving} onClick={leave}>
          退出
        </button>
      </footer>
    </div>
  );
}

function RecordingBanner({
  recording,
  mayList,
}: {
  recording: ReturnType<typeof parseRecordingMetadata>;
  mayList: boolean;
}) {
  const notice = recordingNotice(recording, mayList);
  const now = useNow(notice?.startedAt != null);
  return (
    <div className={notice ? `banner ${notice.tone}` : undefined}>
      {notice?.tone === "on" && <span className="record-dot" aria-hidden="true" />}
      {/* Always present, so that screen readers announce what appears in it. */}
      <span role="status" data-testid="recording-notice">
        {notice?.text}
      </span>
      {notice?.startedAt != null && (
        <span role="timer" aria-label="経過時間">
          {formatDuration(now - notice.startedAt)}
        </span>
      )}
    </div>
  );
}

function TileView({ tile }: { tile: Tile }) {
  const who = tile.isLocal ? `${tile.name}（あなた）` : tile.name;
  const what = tile.source === "screen" ? `${who}の画面` : who;
  return (
    <figure className={`tile ${tile.source}${tile.speaking ? " speaking" : ""}`}>
      {tile.video ? (
        <Video
          video={tile.video}
          label={tile.source === "screen" ? what : `${who}の映像`}
          mirrored={tile.isLocal && tile.source === "camera"}
        />
      ) : (
        <div className="placeholder" aria-hidden="true">
          {tile.name.slice(0, 1)}
        </div>
      )}
      <figcaption>{what}</figcaption>
    </figure>
  );
}

const voiceName: Record<Person["voice"], string> = { on: "マイクON", muted: "ミュート中", absent: "音声なし" };

function People({ people, ownRole }: { people: Person[]; ownRole: Role }) {
  return (
    <section aria-labelledby="people-heading">
      <h2 id="people-heading">参加者（{people.length}人）</h2>
      <ul className="people">
        {people.map((person) => {
          const role = person.isLocal ? ownRole : person.role;
          return (
            <li key={person.id} className={person.speaking ? "speaking" : undefined}>
              <span className="name">
                {person.name}
                {person.isLocal && "（あなた）"}
              </span>
              {role && <span className="role">{roleName[role]}</span>}
              <span className="hint">{voiceName[person.voice]}</span>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

function Devices({
  session,
  call,
  run,
}: {
  session: CallSession;
  call: CallSnapshot;
  run: (device: MediaDevice, action: Promise<MediaFailure | null>, choice?: Partial<Choices>) => void;
}) {
  const [open, setOpen] = useState(false);
  const [options, setOptions] = useState<Partial<Record<DeviceKind, DeviceOption[]>>>({});
  const [version, setVersion] = useState(0);

  useEffect(() => onDevicesChanged(() => setVersion((v) => v + 1)), []);
  useEffect(() => {
    if (!open) return;
    for (const kind of ["audioinput", "videoinput", "audiooutput"] as const) {
      // Never prompts: names appear for the devices the person has already allowed.
      void listDevices(kind, false).then((found) => setOptions((old) => ({ ...old, [kind]: found })));
    }
  }, [open, version, call.micSent, call.cameraOn]);

  const select = (kind: DeviceKind, label: string, device: MediaDevice) => (
    <DeviceSelect
      label={label}
      options={options[kind] ?? []}
      value={call.devices[kind]}
      onChange={(id) => run(device, session.switchDevice(kind, id), { devices: { [kind]: id } })}
    />
  );

  return (
    <details onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>機器の設定</summary>
      {select("audioinput", "マイク", "microphone")}
      {select("videoinput", "カメラ", "camera")}
      {canChooseSpeaker() && select("audiooutput", "スピーカー", "speaker")}
    </details>
  );
}

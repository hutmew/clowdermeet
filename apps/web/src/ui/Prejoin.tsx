import { useEffect, useRef, useState, type FormEvent } from "react";
import { getInvite, toApiFailure, type ApiFailure } from "../api";
import type { InviteInfo } from "../generated/protocol";
import { apiMessage, mediaMessage, roleName } from "../logic/messages";
import {
  canChooseSpeaker,
  listDevices,
  mediaFailure,
  onDevicesChanged,
  openCameraPreview,
  type DeviceChoice,
  type DeviceKind,
  type DeviceOption,
  type VideoHandle,
} from "../media";
import { DeviceSelect } from "./DeviceSelect";
import { useFocusOnMount, usePolling } from "./hooks";
import type { JoinChoices } from "./JoinPage";
import { SourceLink } from "./SourceLink";
import { Video } from "./Video";

type Invite =
  | { kind: "loading" }
  | { kind: "ready"; info: InviteInfo }
  | { kind: "failed"; failure: ApiFailure };

type Props = {
  invite: string;
  joining: boolean;
  error: string | null;
  onJoin: (choices: JoinChoices) => void;
};

export function Prejoin({ invite, ...form }: Props) {
  const [state, setState] = useState<Invite>({ kind: "loading" });
  const heading = useFocusOnMount<HTMLHeadingElement>();

  // Asked again and again so that the recording warning is still true when the person joins.
  usePolling(async () => {
    try {
      const info = await getInvite(invite);
      setState({ kind: "ready", info });
    } catch (e) {
      const failure = toApiFailure(e);
      // A passing outage must not take away a form the person is filling in.
      setState((old) =>
        old.kind === "ready" && failure.kind === "unreachable" ? old : { kind: "failed", failure },
      );
    }
  }, 4000);

  return (
    <main className="page">
      <h1 ref={heading} tabIndex={-1}>
        {state.kind === "ready" ? state.info.room_title : "ミーティングに参加"}
      </h1>
      {state.kind === "loading" && <p role="status">招待を確認しています</p>}
      {state.kind === "failed" && (
        <p role="alert" className="error">
          {state.failure.kind === "api" && state.failure.code === "not_found"
            ? "この招待リンクは使えません。有効期限が切れているか、リンクが途中で切れている可能性があります。送ってくれた人に確認してください。"
            : apiMessage(state.failure)}
        </p>
      )}
      {state.kind === "ready" && <JoinForm info={state.info} {...form} />}
      <SourceLink />
    </main>
  );
}

function JoinForm({ info, joining, error, onJoin }: Omit<Props, "invite"> & { info: InviteInfo }) {
  const [displayName, setDisplayName] = useState("");
  const [microphone, setMicrophone] = useState(true);
  const [camera, setCamera] = useState(false);
  const [devices, setDevices] = useState<DeviceChoice>({});
  const [options, setOptions] = useState<Record<DeviceKind, DeviceOption[]>>({
    audioinput: [],
    audiooutput: [],
    videoinput: [],
  });
  const [preview, setPreview] = useState<VideoHandle | null>(null);
  const [micProblem, setMicProblem] = useState<string | null>(null);
  const [cameraProblem, setCameraProblem] = useState<string | null>(null);
  const [listVersion, setListVersion] = useState(0);
  const [nameMissing, setNameMissing] = useState(false);
  const askedForMicrophone = useRef(false);

  useEffect(() => onDevicesChanged(() => setListVersion((v) => v + 1)), []);

  useEffect(() => {
    let cancelled = false;
    const load = async (kind: DeviceKind, ask: boolean) => {
      const found = await listDevices(kind, ask);
      if (!cancelled) setOptions((old) => ({ ...old, [kind]: found }));
    };
    void (async () => {
      try {
        const ask = !askedForMicrophone.current;
        await load("audioinput", ask);
        askedForMicrophone.current = true;
        setMicProblem(null);
      } catch (e) {
        setMicProblem(mediaMessage("microphone", mediaFailure(e)));
      }
      await load("audiooutput", false).catch(() => {});
      await load("videoinput", false).catch(() => {});
    })();
    return () => {
      cancelled = true;
    };
  }, [listVersion, preview]);

  useEffect(() => {
    if (!camera) return;
    let cancelled = false;
    let stop: (() => void) | undefined;
    openCameraPreview(devices.videoinput).then(
      (opened) => {
        if (cancelled) return opened.stop();
        stop = opened.stop;
        setCameraProblem(null);
        setPreview(opened.video);
      },
      (e) => {
        if (cancelled) return;
        setCameraProblem(mediaMessage("camera", mediaFailure(e)));
        setCamera(false);
      },
    );
    return () => {
      cancelled = true;
      stop?.();
      setPreview(null);
    };
  }, [camera, devices.videoinput]);

  function submit(event: FormEvent) {
    event.preventDefault();
    if (joining) return;
    const name = displayName.trim();
    // `required` lets a name of only spaces through.
    setNameMissing(!name);
    if (name) onJoin({ displayName: name, devices, microphone, camera });
  }

  const select = (kind: DeviceKind, label: string) => (
    <DeviceSelect
      label={label}
      options={options[kind]}
      value={devices[kind]}
      onChange={(id) => setDevices({ ...devices, [kind]: id })}
    />
  );

  return (
    <form className="stack" onSubmit={submit}>
      <p>
        あなたの役割: <strong>{roleName[info.role]}</strong>
      </p>
      <p role="status" className={info.recording_active ? "recording-warning" : "hint"}>
        {info.recording_active
          ? "このミーティングは現在録画（録音）中です。参加すると、あなたの音声と映像も記録されます。"
          : "現在、録画はしていません。"}
      </p>
      <label className="field">
        表示名
        <input
          value={displayName}
          onChange={(e) => {
            setDisplayName(e.target.value);
            setNameMissing(false);
          }}
          required
          maxLength={60}
          autoComplete="nickname"
        />
      </label>
      <fieldset>
        <legend>機器の設定</legend>
        <label className="check">
          <input type="checkbox" checked={microphone} onChange={(e) => setMicrophone(e.target.checked)} />
          マイクをオンにして参加
        </label>
        {select("audioinput", "マイク")}
        {micProblem && (
          <p role="alert" className="error">
            {micProblem}
            このまま参加すると、聞くことだけができます。
          </p>
        )}
        <label className="check">
          <input type="checkbox" checked={camera} onChange={(e) => setCamera(e.target.checked)} />
          カメラをオンにして参加
        </label>
        {select("videoinput", "カメラ")}
        {cameraProblem && (
          <p role="alert" className="error">
            {cameraProblem}
          </p>
        )}
        {preview && <Video video={preview} label="カメラのプレビュー" mirrored />}
        {canChooseSpeaker() && select("audiooutput", "スピーカー")}
      </fieldset>
      <p role="alert" className="error">
        {nameMissing ? "表示名を入力してください。" : error}
      </p>
      <button type="submit" className="primary" aria-disabled={joining}>
        {joining ? "接続しています" : info.recording_active ? "録画中のミーティングに参加" : "参加する"}
      </button>
    </form>
  );
}

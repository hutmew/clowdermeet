import { useRef, type ComponentProps, type FormEvent } from "react";
import type { Role } from "../../generated/protocol";
import { entryText, loggedInAs, roleName } from "../../logic/messages";
import type { VideoHandle } from "../../media";
import { useFocusOnMount } from "../hooks";
import { Initial } from "../parts/Avatar";
import { IconButton, PassingButton, SubmitButton } from "../parts/Button";
import { Devices } from "../parts/Devices";
import { Field, refuseBlank } from "../parts/Field";
import { Icon } from "../parts/Icon";
import { Notice } from "../parts/Notice";
import { Orb } from "../parts/Orb";
import { Outside } from "../parts/Outside";
import { Video } from "../parts/Video";

/** How far somebody is who has to be let in. */
export type Asking =
  /** Nobody has been asked yet, or it has to be done again: `ended` for too old, `full` for too many who wait. */
  | { kind: "ready" | "ended" | "full" }
  /** The request is on its way to the server. */
  | { kind: "sending" }
  | {
      kind: "waiting";
      /** For 3 minutes already. */
      late: boolean;
      /** The server has not answered last time. */
      offline: boolean;
    }
  /** Not before a minute has passed may they ask again. */
  | { kind: "refused"; mayAskAgain: boolean }
  /** During a recording, or if they could not be connected since. Otherwise the page goes on by itself, as `joining`. */
  | { kind: "let_in" };

type Props = {
  title: string;
  /** What joining gives now. */
  role: Role;
  /** Null as long as the server does not say it, to somebody who has to be let in. */
  recording: boolean | null;
  /** Where what is recorded may go. Only while something is. */
  told?: string | null;
  /** Name of the account that is logged in here. */
  loggedInAs: string | null;
  /** Opens the login. */
  onLogin: () => void;
  /** Null for whoever can join without being let in. */
  asking: Asking | null;
  onAsk: () => void;
  /** Takes the request back, or does not come in after all. */
  onGiveUp: () => void;
  /** The name of an AI that takes part. No meeting has one yet. */
  ai?: string;
  displayName: string;
  onDisplayName: (name: string) => void;
  microphoneOn: boolean;
  onMicrophone: () => void;
  cameraOn: boolean;
  onCamera: () => void;
  /** Their own camera, once it is open. */
  preview: VideoHandle | null;
  devices: ComponentProps<typeof Devices>;
  settingsOpen: boolean;
  onSettings: (open: boolean) => void;
  /** Why a device does not work, or why joining did not. */
  problems: string[];
  joining: boolean;
  onJoin: () => void;
};

const isRecorded = "この会議は録画中です。参加すると、あなたの音声と映像も記録されます。";

/** Whether the device settings are open by themselves: only where they push nothing out of the window. */
export const hasRoomForSettings = () => innerHeight > 960 && innerWidth > 760;

/** Somebody gets ready to join, and sees and hears nobody yet. */
export function PrejoinView(props: Props) {
  const { title, role, recording, told, displayName, preview, microphoneOn, cameraOn, settingsOpen, joining, asking } =
    props;
  const hasAsked = asking?.kind === "waiting" || asking?.kind === "let_in";
  // Whoever lets them in has seen this name.
  const nameStays = hasAsked || asking?.kind === "sending";
  const joins = asking === null || asking.kind === "let_in";
  const busy = joining ? "接続しています…" : waitingFor(asking);
  const heading = useFocusOnMount<HTMLHeadingElement>();

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy || refuseBlank(event.currentTarget)) return;
    if (joins) props.onJoin();
    else props.onAsk();
  }

  return (
    <Outside>
      <main className="pre">
        <section className="monitor">
          <div className="preview">
            {preview ? (
              <Video video={preview} label="カメラのプレビュー" mirrored />
            ) : (
              <Initial name={displayName.trim() || "私"} />
            )}
            <div className="preview-controls">
              <IconButton
                icon={microphoneOn ? "mic" : "mute"}
                label={microphoneOn ? "マイクをオフ" : "マイクをオン"}
                className={microphoneOn ? "" : "off"}
                onClick={props.onMicrophone}
              />
              <IconButton
                icon={cameraOn ? "cam" : "nocam"}
                label={cameraOn ? "カメラをオフ" : "カメラをオン"}
                className={cameraOn ? "" : "off"}
                onClick={props.onCamera}
              />
            </div>
          </div>
          <p className="status">
            <Icon name="info" className="sm" />
            このプレビューは自分にだけ表示されます。
          </p>
        </section>
        <form className="fields" onSubmit={submit}>
          <div>
            <div className="eyebrow">
              <Icon name="cam" />
              参加の準備
            </div>
            <h1 ref={heading} tabIndex={-1}>
              {title}
            </h1>
          </div>
          <div className="row">
            <span className="tag">{roleName[role]}</span>
            {recording === false && <small>現在、録画はしていません。</small>}
          </div>
          <LoginLine role={role} loggedInAs={props.loggedInAs} onLogin={props.onLogin} />
          {(asking?.kind === "ready" || asking?.kind === "sending") && (
            <small data-addition="must-ask">{entryText.mustAsk}</small>
          )}
          {props.ai && <JoiningAi name={props.ai} />}
          <Field
            label="表示名"
            value={displayName}
            onChange={(e) => props.onDisplayName(e.target.value)}
            autoComplete="nickname"
            placeholder="表示名を入力"
            readOnly={nameStays}
            required
          />
          <details
            open={settingsOpen}
            onToggle={({ currentTarget: { open } }) => {
              // The browser also tells about what we have done ourselves.
              if (open !== settingsOpen) props.onSettings(open);
            }}
          >
            <summary className="spread">
              <span className="row">
                <Icon name="settings" className="sm" />
                機器の設定
              </span>
              <Icon name="down" className="sm" />
            </summary>
            <Devices {...props.devices} />
          </details>
          {props.problems.map((problem) => (
            <Notice key={problem} problem>
              {problem}
            </Notice>
          ))}
          {asking && <AskingNotices asking={asking} />}
          {recording && <Notice problem>{isRecorded + (told ?? "")}</Notice>}
          <SubmitButton busy={busy}>
            {!joins ? askLabel(asking) : recording ? "録画中の会議に参加" : "参加する"}
          </SubmitButton>
          {hasAsked && !joining && (
            <PassingButton
              className="btn wide"
              data-addition="give-up"
              onClick={props.onGiveUp}
              // Not to the button above, where Enter would ask again.
              onLostFocus={() => heading.current?.focus()}
            >
              やめる
            </PassingButton>
          )}
        </form>
      </main>
    </Outside>
  );
}

/** Who is logged in, and the way to another role. */
function LoginLine({ role, loggedInAs: name, onLogin }: Pick<Props, "role" | "loggedInAs" | "onLogin">) {
  const line = useRef<HTMLElement>(null);
  if (name !== null && role !== "guest") {
    return (
      <small ref={line} tabIndex={-1} data-addition="login">
        {loggedInAs(name)}
      </small>
    );
  }
  return (
    <div className="login-line" data-addition="login">
      <small>{name === null ? entryText.logIn : loggedInAs(name)}</small>
      <PassingButton className="btn sm" onClick={onLogin} onLostFocus={() => line.current?.focus()}>
        {name === null ? "ログイン" : "別のアカウントでログイン"}
      </PassingButton>
    </div>
  );
}

const waitingFor = (asking: Asking | null) =>
  ((asking?.kind === "sending" || asking?.kind === "waiting") && "許可を待っています…") ||
  (asking?.kind === "refused" && !asking.mayAskAgain && "1分後にもう一度リクエストできます");

const askLabel = (asking: Asking | null) => (asking?.kind === "refused" ? "もう一度リクエスト" : "参加をリクエスト");

function AskingNotices({ asking }: { asking: Asking }) {
  switch (asking.kind) {
    case "ready":
    case "sending":
      return null;
    case "waiting":
      return (
        <>
          <Notice>{entryText.waiting}</Notice>
          {asking.late && <Notice>{entryText.late}</Notice>}
          {asking.offline && <Notice problem>{entryText.offline}</Notice>}
        </>
      );
    case "let_in":
      return <Notice>{entryText.letIn}</Notice>;
    case "refused":
      return <Notice problem>{entryText.refused}</Notice>;
    case "ended":
      return <Notice>{entryText.ended}</Notice>;
    case "full":
      return <Notice problem>{entryText.full}</Notice>;
  }
}

/** Says before joining that an AI takes part. */
function JoiningAi({ name }: { name: string }) {
  return (
    <div className="join-ai flex">
      <Orb />
      <div>
        <div className="row">
          <b>{name}</b>
          <span className="tag">AI</span>
        </div>
        <small>音声で参加します。挙手したら、発言を許可できます。</small>
      </div>
    </div>
  );
}

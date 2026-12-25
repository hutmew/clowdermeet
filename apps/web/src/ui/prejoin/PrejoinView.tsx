import type { ComponentProps, FormEvent } from "react";
import type { Role } from "../../generated/protocol";
import { roleName } from "../../logic/messages";
import type { VideoHandle } from "../../media";
import { useFocusOnMount } from "../hooks";
import { Initial } from "../parts/Avatar";
import { IconButton, SubmitButton } from "../parts/Button";
import { Devices } from "../parts/Devices";
import { Field, refuseBlank } from "../parts/Field";
import { Icon } from "../parts/Icon";
import { Notice } from "../parts/Notice";
import { Orb } from "../parts/Orb";
import { Outside } from "../parts/Outside";
import { Video } from "../parts/Video";

type Props = {
  title: string;
  role: Role;
  recording: boolean;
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

/** Whether the device settings are open by themselves: only where they push nothing out of the window. */
export const hasRoomForSettings = () => innerHeight > 960 && innerWidth > 760;

/** Somebody gets ready to join, and sees and hears nobody yet. */
export function PrejoinView(props: Props) {
  const { title, role, recording, displayName, preview, microphoneOn, cameraOn, settingsOpen, joining } = props;
  const heading = useFocusOnMount<HTMLHeadingElement>();

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!joining && !refuseBlank(event.currentTarget)) props.onJoin();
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
            {!recording && <small>現在、録画はしていません。</small>}
          </div>
          {props.ai && <JoiningAi name={props.ai} />}
          <Field
            label="表示名"
            value={displayName}
            onChange={(e) => props.onDisplayName(e.target.value)}
            autoComplete="nickname"
            placeholder="表示名を入力"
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
          {recording && <Notice problem>この会議は録画中です。参加すると、あなたの音声と映像も記録されます。</Notice>}
          <SubmitButton busy={joining && "接続しています…"}>
            {recording ? "録画中の会議に参加" : "参加する"}
          </SubmitButton>
        </form>
      </main>
    </Outside>
  );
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

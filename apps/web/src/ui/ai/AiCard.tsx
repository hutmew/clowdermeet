import { Button } from "../parts/Button";
import { Icon, type IconName } from "../parts/Icon";
import { Orb } from "../parts/Orb";
import { aiName, type AiActions, type AiParticipant, type AiState } from "./ai";

export const aiStateName: Record<AiState, string> = {
  hand: "挙手中",
  talk: "発言中",
  listen: "聞いています",
  stopped: "発言を停止中",
};

const stateIcon: Record<AiState, IconName> = { hand: "hand", talk: "volume", listen: "mic", stopped: "silent" };

type Props = { participant: AiParticipant; actions: AiActions };

/**
 * The AI, what it wants to say or is saying, and the way to let it speak or to stop it. The same card stands in the
 * side panel, under the pictures, in the column of the stage, and in a strip of its own in narrow windows.
 */
export function AiCard({ participant: { state, text }, actions }: Props) {
  const talks = state === "talk";
  return (
    <section className={`suggestion voice ${state}`} aria-label={`音声で参加する AI ${aiName}`}>
      <div className="about">
        <Orb speaking={talks} />
        <div>
          <div className="row">
            <strong>{aiName}</strong>
            <span className="tag">AI</span>
          </div>
          <small role="status">
            <Icon name={stateIcon[state]} />
            {aiStateName[state]}
          </small>
        </div>
      </div>
      <Meter />
      {(state === "hand" || talks) && <p>{text || "…"}</p>}
      <div className="actions flex">
        <Actions state={state} actions={actions} />
      </div>
    </section>
  );
}

function Actions({ state, actions }: { state: AiState; actions: AiActions }) {
  const named = (name: string) => ({ "aria-label": name, title: name });
  switch (state) {
    case "hand":
      return (
        <>
          <Button icon="volume" className="btn primary" {...named(`${aiName}の発言を許可`)} onClick={actions.allow}>
            発言を許可
          </Button>
          <Button onClick={actions.dismiss}>見送る</Button>
        </>
      );
    case "talk":
      return (
        <Button icon="stop" className="btn primary" {...named(`${aiName}の発言を止める`)} onClick={actions.silence}>
          発言を止める
        </Button>
      );
    case "stopped":
      return (
        <Button icon="mic" {...named(`${aiName}の発言停止を解除`)} onClick={actions.release}>
          停止を解除
        </Button>
      );
    case "listen":
      return (
        <Button icon="wave" className="btn primary" onClick={actions.ask}>
          {`${aiName}に聞く`}
        </Button>
      );
  }
}

const lines = Array.from({ length: 25 }, (_, i) => ({
  "--level": `${Math.round(12 + Math.sin(i * 0.46) ** 2 * Math.sin((i * Math.PI) / 24) * 85)}%`,
  "--delay": `-${i * 0.15}s`,
}));

/** It moves while the AI speaks. */
function Meter() {
  return (
    <div className="voice-meter" aria-hidden="true">
      {lines.map((style, i) => (
        <i key={i} style={style as object} />
      ))}
    </div>
  );
}

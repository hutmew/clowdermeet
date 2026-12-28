import { sendCode } from "../../api";
import type { ProofToken } from "../../generated/protocol";
import { codeText } from "../../logic/messages";
import type { ProofState } from "../../logic/proof";
import type { IconName } from "../parts/Icon";
import { useCode } from "../useCode";
import { CodeView, type Visitor } from "./ProofView";

type Props = {
  visitor: Visitor;
  icon: IconName;
  text: string;
  proof: ProofToken;
  sentAt: number;
  keep: (change: Partial<ProofState>) => void;
  /** To the first step, where `problem` stands above the button. */
  onBack: (problem: { text: string } | null) => void;
};

/** The second step of registering and of a forgotten password. The third one follows it. */
export function CodeStep({ visitor, icon, text, proof, sentAt, keep, onBack }: Props) {
  const code = useCode({
    proof,
    sentAt,
    onSent: (at) => keep({ sentAt: at }),
    check: (code) => sendCode({ proof, code }),
    onProven: () => keep({ step: "password" }),
    onTooLate: () => onBack({ text: codeText.tooLate }),
  });
  return <CodeView {...visitor} icon={icon} text={text} code={code} onOtherAddress={() => onBack(null)} />;
}

import { useRef, useState } from "react";
import { nothing, type GalleryViews } from "../../gallery/gallery";
import { picture, samples } from "../../gallery/samples";
import type { WhoMayRegister } from "../../generated/protocol";
import {
  accountsText,
  codeText,
  passwordText,
  registeringText,
  transcriptText,
  whoMayRegister,
  whoMayRegisterHint,
} from "../../logic/messages";
import { maxLineLetters } from "../../logic/transcript";
import { Avatar, Initial } from "./Avatar";
import { Button } from "./Button";
import { CodeForm } from "./CodeForm";
import { Devices } from "./Devices";
import { Dialog } from "./Dialog";
import { TextArea, WrappingField } from "./Field";
import { Landing } from "./Landing";
import { Menu } from "./Menu";
import { Orb } from "./Orb";
import { Outside } from "./Outside";
import { Question } from "./Question";
import { Segments } from "./Segments";

const { devices, people } = samples;

const field = (names: string[]) => ({
  options: names.map((name) => ({ id: name, label: name })),
  value: names[0],
  onChange: nothing,
});

const allDevices = (
  <Devices
    microphone={field(devices.microphones)}
    camera={field(devices.cameras)}
    speaker={field(devices.speakers)}
    level={19 / 32}
  />
);

/** Unlike the views of the screens, these parts can be used. */
function MenuPart() {
  const button = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(true);
  const [chosen, setChosen] = useState(devices.microphones[0]);
  return (
    <main style={{ padding: 40 }}>
      <h1 className="unseen">メニュー</h1>
      <Button ref={button} icon="mic" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
        マイクを選択
      </Button>
      {open && (
        <Menu
          anchor={button}
          label="マイク"
          titled
          items={[
            ...devices.microphones.slice(0, 2).map((name) => ({
              icon: "mic" as const,
              label: name,
              checked: name === chosen,
              onSelect: () => setChosen(name),
            })),
            { icon: "settings", label: "機器の設定", onSelect: nothing },
          ]}
          onClose={() => setOpen(false)}
        />
      )}
    </main>
  );
}

function DialogPart() {
  const [open, setOpen] = useState(true);
  return (
    <main style={{ padding: 40 }}>
      <Button icon="settings" onClick={() => setOpen(true)}>
        機器の設定を開く
      </Button>
      {open && (
        <Dialog title="機器の設定" onClose={() => setOpen(false)}>
          {allDevices}
          <div style={{ height: 22 }} />
          <Button className="btn primary wide" onClick={() => setOpen(false)}>
            完了
          </Button>
        </Dialog>
      )}
    </main>
  );
}

/** The step with the code. Another one can be sent only once, and the way back leads to the same step anew. */
function CodePart() {
  const [step, setStep] = useState(0);
  const [code, setCode] = useState("");
  const [sentAgain, setSentAgain] = useState(false);
  return (
    <Outside>
      <Landing icon="users" eyebrow="アカウント" title={codeText.title} text={codeText.sent("b@example.com")}>
        <CodeForm
          key={step}
          className="fields"
          code={code}
          onCode={setCode}
          busy={false}
          problem={null}
          sentAgain={sentAgain}
          mayAgain={!sentAgain}
          onAgain={() => setSentAgain(true)}
          onSend={nothing}
          confirm={codeText.next}
          other={{ label: codeText.otherAddress, onSelect: () => setStep(step + 1) }}
        />
      </Landing>
    </Outside>
  );
}

/** Every password is a wrong one. */
function QuestionPart() {
  const [open, setOpen] = useState(true);
  const [password, setPassword] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  return (
    <main style={{ padding: 40 }}>
      <Button icon="settings" onClick={() => setOpen(true)}>
        質問を開く
      </Button>
      {open && (
        <Question
          title={accountsText.makeAdmin}
          confirm={accountsText.makeAdmin}
          password={{ email: "a@example.com", value: password, onChange: setPassword }}
          problem={problem}
          onConfirm={() => setProblem(passwordText.wrongCurrent)}
          onCancel={() => setOpen(false)}
        >
          <p>{accountsText.makeAdminQuestion(people.B, "b@example.com")}</p>
        </Question>
      )}
    </main>
  );
}

/** The longest of them, on a server that cannot send mail, where two of the four cannot be chosen. */
function SegmentsPart() {
  const [who, setWho] = useState<WhoMayRegister>("domains");
  const choices = Object.entries(whoMayRegister).map(([value, label]) => ({ value: value as WhoMayRegister, label }));
  const parts = { label: registeringText.title, value: who, onChange: setWho, hint: whoMayRegisterHint[who] };
  const isOff = (value: WhoMayRegister) => value === "domains" || value === "anybody";
  return (
    <main className="archive">
      <h1 className="unseen">選択肢</h1>
      <div className="fields">
        <Segments {...parts} choices={choices} />
        <Segments {...parts} choices={choices.map((one) => ({ ...one, disabled: isOff(one.value) }))} />
      </div>
    </main>
  );
}

const terms = [people.A, "田んぼの生き物図鑑", "アマガエル", "トノサマガエル", "用水路", "ファシリテーション"].join("\n");
const line =
  "夜になると、田んぼのカエルの声が眠れないほど大きくて、窓を閉めてもまだ聞こえるんです。それで、子どものころに読んだ図鑑をもう一度開いてみたら、鳴き方がカエルの種類ごとに全部書いてありました。";

function LinesPart({ first, problem }: { first: string; problem?: string }) {
  const [text, setText] = useState(first);
  const { termsHint, terms: label } = transcriptText.ask;
  return (
    <TextArea label={label} hint={termsHint} value={text} onChange={(e) => setText(e.target.value)} problem={problem} />
  );
}

function WrappingPart({ first, problem }: { first: string; problem?: string }) {
  const [kept, setKept] = useState(first);
  const [text, setText] = useState(first);
  return (
    <WrappingField
      label={transcriptText.lines.correct}
      hint={transcriptText.lines.emptyHint}
      value={text}
      onChange={setText}
      onSubmit={() => setKept(text)}
      onCancel={() => setText(kept)}
      maxLength={maxLineLetters}
      problem={problem}
    />
  );
}

/** Of several lines, and of one line that wraps: each empty, full and with a problem. */
const fieldsPart = (
  <main className="archive">
    <h1 className="unseen">入力欄</h1>
    <div className="fields">
      <LinesPart first="" />
      <LinesPart first={terms} />
      <LinesPart first={`${terms}\n<図鑑>`} problem={transcriptText.terms.wrongSign} />
      <WrappingPart first="" />
      <WrappingPart first={line} />
      <WrappingPart first="カエルの声が大きいんです。" problem={transcriptText.lines.late("帰るの声が大きいです。")} />
    </div>
  </main>
);

export const views: GalleryViews = {
  "part-menu": { node: <MenuPart />, addition: true },
  "part-dialog": { node: <DialogPart />, addition: true },
  "part-code": { node: <CodePart />, addition: true },
  "part-question": { node: <QuestionPart />, addition: true },
  "part-segments": { node: <SegmentsPart />, addition: true },
  "parts-fields": { node: fieldsPart, addition: true },
  "part-faces": {
    node: (
      <main className="flex" style={{ padding: 40 }}>
        <h1 className="unseen">顔</h1>
        <Avatar name={people.A} />
        <Avatar name={people.A} small />
        <Avatar name={people.B} video={picture(1)} />
        <Initial name={people.C} />
        <Orb />
        <Orb speaking />
      </main>
    ),
    addition: true,
  },
};

import { useRef, useState } from "react";
import { nothing, type GalleryViews } from "../../gallery/gallery";
import { picture, samples } from "../../gallery/samples";
import { Avatar, Initial } from "./Avatar";
import { Button } from "./Button";
import { Devices } from "./Devices";
import { Dialog } from "./Dialog";
import { Menu } from "./Menu";
import { Orb } from "./Orb";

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

/** Unlike the views of the screens, these two can be opened and closed. */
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

export const views: GalleryViews = {
  "part-menu": { node: <MenuPart />, addition: true },
  "part-dialog": { node: <DialogPart />, addition: true },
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

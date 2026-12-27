import { useEffect, useState } from "react";
import type { MediaDevice } from "../../logic/messages";
import {
  canChooseSpeaker,
  listDevices,
  onDevicesChanged,
  type CallSnapshot,
  type DeviceKind,
  type DeviceOption,
  type MediaFailure,
} from "../../media";
import { useLevel } from "../hooks";
import type { DeviceField } from "../parts/Devices";
import type { Look } from "./look";

const devices: Record<DeviceKind, MediaDevice> = {
  audioinput: "microphone",
  videoinput: "camera",
  audiooutput: "speaker",
};

type Switch = (kind: DeviceKind, device: MediaDevice, id: string) => Promise<MediaFailure | null>;

/** The devices there are and the ones in use. */
export function useDevices(call: CallSnapshot, { settings, menu }: Look, onSwitch: Switch) {
  const [options, setOptions] = useState<Partial<Record<DeviceKind, DeviceOption[]>>>({});
  const [version, setVersion] = useState(0);
  const level = useLevel(settings ? call.micTrack : null);
  const isShown = settings || menu === "microphone" || menu === "camera";

  useEffect(() => onDevicesChanged(() => setVersion((v) => v + 1)), []);
  useEffect(() => {
    let gone = false;
    for (const kind of Object.keys(devices) as DeviceKind[]) {
      // Never prompts: names appear for the devices the person has already allowed.
      void listDevices(kind, false).then((found) => !gone && setOptions((old) => ({ ...old, [kind]: found })));
    }
    return () => {
      gone = true;
    };
  }, [version, isShown, call.micSent, call.people[0]?.camera]);

  const choose = (kind: DeviceKind, id: string) => onSwitch(kind, devices[kind], id);
  const field = (kind: DeviceKind): DeviceField => ({
    options: options[kind] ?? [],
    value: call.devices[kind],
    onChange: (id) => void choose(kind, id),
  });

  return {
    microphone: field("audioinput"),
    camera: field("videoinput"),
    speaker: canChooseSpeaker() && field("audiooutput"),
    level,
    choose,
  };
}

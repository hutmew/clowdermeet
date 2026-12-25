import type { DeviceOption } from "../../media";
import { Icon, type IconName } from "./Icon";

export type DeviceField = {
  options: DeviceOption[];
  value: string | undefined;
  onChange: (id: string) => void;
};

type Props = {
  microphone: DeviceField;
  camera: DeviceField;
  /** Absent where the browser does not let a page choose it. */
  speaker?: DeviceField | false;
  /** How loud the microphone is, from 0 to 1. See useLevel. */
  level: number;
};

export function Devices({ microphone, camera, speaker, level }: Props) {
  return (
    <section className="devices">
      <Device icon="mic" label="マイク" {...microphone} level={level} />
      <Device icon="cam" label="カメラ" {...camera} />
      {speaker && <Device icon="volume" label="スピーカー" {...speaker} />}
    </section>
  );
}

function Device({
  icon,
  label,
  options,
  value,
  onChange,
  level,
}: DeviceField & { icon: IconName; label: string; level?: number }) {
  const known = options.some((option) => option.id === value);
  return (
    <label className="field">
      <span>
        <Icon name={icon} />
        {label}
      </span>
      <span className="picker">
        <select
          aria-label={label}
          value={known ? value : ""}
          onChange={(event) => onChange(event.target.value)}
          disabled={options.length === 0}
        >
          {!known && (
            <option value="" disabled>
              {options.length === 0 ? "使える機器がありません" : "ブラウザの既定"}
            </option>
          )}
          {options.map((option) => (
            <option key={option.id} value={option.id}>
              {option.label}
            </option>
          ))}
        </select>
        <Icon name="down" />
      </span>
      {level !== undefined && <Meter level={level} />}
    </label>
  );
}

const bars = 32;

function Meter({ level }: { level: number }) {
  return (
    <span className="meter" aria-hidden="true">
      {Array.from({ length: bars }, (_, i) => (
        <i key={i} className={i < Math.round(level * bars) ? "hot" : undefined} />
      ))}
    </span>
  );
}

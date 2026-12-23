import type { DeviceOption } from "../media";

type Props = {
  label: string;
  options: DeviceOption[];
  value: string | undefined;
  onChange: (id: string) => void;
};

export function DeviceSelect({ label, options, value, onChange }: Props) {
  const known = options.some((o) => o.id === value);
  return (
    <label className="field">
      {label}
      <select
        value={known ? value : ""}
        onChange={(e) => onChange(e.target.value)}
        disabled={options.length === 0}
      >
        {!known && (
          <option value="" disabled>
            {options.length === 0 ? "使える機器がありません" : "ブラウザの既定"}
          </option>
        )}
        {options.map((o) => (
          <option key={o.id} value={o.id}>
            {o.label}
          </option>
        ))}
      </select>
    </label>
  );
}

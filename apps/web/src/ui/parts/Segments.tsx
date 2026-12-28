import { useId } from "react";

type Props<T extends string | number> = {
  /** The heading above them. */
  label?: string;
  /** In place of it, where they are all that a card is about: the id of the title of the card. */
  labelledBy?: string;
  /** In their order, with the words for them. */
  choices: { value: T; label: string; disabled?: boolean }[];
  value: T;
  onChange: (value: T) => void;
  /** Below them, mostly what the chosen one means. */
  hint?: string | false;
  /** For the gallery: what this adds to the design. */
  addition?: string;
};

/** One of a few, side by side in one line. Not in the design: put together from its heading and its switch of views. */
export function Segments<T extends string | number>({ label, labelledBy, ...props }: Props<T>) {
  const { choices, value, onChange, hint, addition } = props;
  const id = useId();
  return (
    <div
      className="extra"
      role="radiogroup"
      aria-labelledby={labelledBy ?? id}
      aria-describedby={hint ? `${id}-hint` : undefined}
      data-addition={addition}
    >
      {label && (
        <span className="heading-line" id={id}>
          {label}
        </span>
      )}
      <div className="choice">
        {choices.map((choice) => (
          <label key={choice.value}>
            <input
              type="radio"
              name={id}
              checked={value === choice.value}
              disabled={choice.disabled}
              onChange={() => onChange(choice.value)}
            />
            {choice.label}
          </label>
        ))}
      </div>
      {hint && (
        <p className="helper" id={`${id}-hint`}>
          {hint}
        </p>
      )}
    </div>
  );
}

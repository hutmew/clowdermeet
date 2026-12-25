/** Four bars that move while somebody speaks. */
export function Sound() {
  return (
    <span className="sound" aria-hidden="true">
      <i />
      <i />
      <i />
      <i />
    </span>
  );
}

/** Stands for the AI, as a face does for a person. */
export function Orb({ speaking }: { speaking?: boolean }) {
  return (
    <span className="orb" aria-hidden="true">
      {speaking && <Sound />}
    </span>
  );
}

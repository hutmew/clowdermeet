/** `newTab` is for the call, where a slip of the hand must not end it. */
export function Brand({ newTab }: { newTab?: boolean }) {
  return (
    <a
      href="/"
      className="brand"
      aria-label="clowdermeet  ミーティングを作成"
      {...(newTab && { target: "_blank", rel: "noreferrer" })}
    >
      <svg
        viewBox="0 0 36 36"
        fill="none"
        stroke="currentColor"
        strokeWidth="5.6"
        strokeLinecap="round"
        aria-hidden="true"
      >
        <path d="M4 16v5M13 8v19M22 5v26M31 13v10" />
      </svg>
      clowdermeet
    </a>
  );
}

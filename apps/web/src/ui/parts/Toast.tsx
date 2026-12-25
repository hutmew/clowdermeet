import { createContext, useCallback, useContext, useEffect, useState, type ReactNode } from "react";

const Say = createContext<(text: string) => void>(() => {});

/** Tells the result of what somebody did, for a moment. For containers: a view gets a callback instead. */
export const useSay = () => useContext(Say);

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toast, setToast] = useState({ text: "" });
  const say = useCallback((text: string) => setToast({ text }), []);

  useEffect(() => {
    if (!toast.text) return;
    const timer = setTimeout(() => setToast({ text: "" }), 2400);
    return () => clearTimeout(timer);
  }, [toast]);

  return (
    <Say value={say}>
      {children}
      <Toast text={toast.text} />
    </Say>
  );
}

export function Toast({ text }: { text: string }) {
  // The outer element is always there, so that screen readers announce what appears in it.
  return <div aria-live="polite">{text && <div id="toast">{text}</div>}</div>;
}

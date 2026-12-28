import { useCallback, useRef } from "react";

/**
 * For changes that are saved at once: runs one task after the other. Otherwise an early answer could come last and
 * bring back what has been changed since.
 */
export function useInTurn() {
  const last = useRef<Promise<unknown>>(Promise.resolve());
  return useCallback(<T>(task: () => Promise<T>): Promise<T> => {
    const mine = last.current.then(task);
    last.current = mine.catch(() => {});
    return mine;
  }, []);
}

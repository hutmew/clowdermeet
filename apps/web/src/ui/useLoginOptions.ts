import { useEffect, useState } from "react";
import { getLoginOptions } from "../api";
import type { LoginOptions } from "../generated/protocol";

/**
 * How people get an account on this server, and whether it sends mail. Null until the server has answered, and if it
 * does not: then a page shows what is the case on most servers, or leaves out what depends on it.
 */
export function useLoginOptions(): LoginOptions | null {
  const [options, setOptions] = useState<LoginOptions | null>(null);
  useEffect(() => {
    getLoginOptions().then(setOptions, () => {});
  }, []);
  return options;
}

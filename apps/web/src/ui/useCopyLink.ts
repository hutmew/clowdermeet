import { copyByHand, linkCopied } from "../logic/messages";
import { useSay } from "./parts/Toast";

/**
 * Copies a link and says so. Resolves to false if the browser refuses, as Safari does when a request came between the
 * press and this. Whoever calls it then shows the link selected, to copy it by hand.
 */
export function useCopyLink(): (url: string) => Promise<boolean> {
  const say = useSay();
  return async (url) => {
    // Browsers have no clipboard on insecure addresses.
    const copied = await navigator.clipboard?.writeText(url).then(
      () => true,
      () => false,
    );
    say(copied ? linkCopied : copyByHand);
    return copied ?? false;
  };
}

/** Four ports from here on. Set WEB_E2E_PORT if somebody else has them. */
const first = Number(process.env.WEB_E2E_PORT ?? 24500);

export const WEB_ORIGIN = `http://127.0.0.1:${first}`;
export const WEB_PORT = first;
export const API_PORT = first + 1;
export const SIGNAL_PROXY_PORT = first + 2;
/** Nothing listens here. */
export const DEAD_PORT = first + 3;

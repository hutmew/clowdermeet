import { getServices } from "../../api";
import type { Login } from "../login/LoginGate";
import { PageState } from "../parts/PageState";
import { useLoaded } from "../useLoaded";
import { ServerView } from "./ServerView";
import { Services } from "./Services";

/** Where administrators set what counts for the whole server. Everybody else is told that this is not for them. */
export function ServerPage({ login }: { login: Login }) {
  return login.account.is_admin ? <Loading login={login} /> : <PageState kind="forbidden" />;
}

function Loading({ login }: { login: Login }) {
  const { state, refresh, change } = useLoaded(getServices, login.toFailure);
  if (state.kind !== "loaded") return <PageState {...state} />;
  const services = (
    <Services
      login={login}
      shared
      settings={state.value}
      onChange={(settings) => change(() => settings)}
      refresh={() => void refresh()}
    />
  );
  return <ServerView account={login.menu} services={services} />;
}

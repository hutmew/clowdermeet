import type { Person } from "../../media";

/** For places without a mark of its own for oneself. */
export const fullName = ({ name, isLocal }: Person) => (isLocal ? `${name}（あなた）` : name);

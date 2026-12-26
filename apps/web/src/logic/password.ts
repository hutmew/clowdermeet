import type { ApiFailure } from "../api";
import { apiMessage, passwordText } from "./messages";

const shortest = 15;

/** The server counts what was typed, and also what is left when different spellings of a character are made one. */
const isTooShort = (password: string) =>
  [password, password.normalize("NFKC")].some((spelling) => [...spelling].length < shortest);

/** Why the server has not taken a new password. */
export function newPasswordProblem(failure: ApiFailure, password: string): string {
  const refused = failure.kind === "api" && failure.code === "invalid_request";
  return refused && isTooShort(password) ? passwordText.tooShort : apiMessage(failure);
}

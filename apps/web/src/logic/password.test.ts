import { expect, it } from "vitest";
import { apiMessage, passwordText } from "./messages";
import { newPasswordProblem } from "./password";

const refused = { kind: "api", code: "invalid_request" } as const;

it("says that a password is too short", () => {
  expect(newPasswordProblem(refused, "x".repeat(14))).toBe(passwordText.tooShort);
  // Two of these come together to one character.
  expect(newPasswordProblem(refused, "か\u{3099}".repeat(14))).toBe(passwordText.tooShort);
  expect(newPasswordProblem(refused, "🔑".repeat(14))).toBe(passwordText.tooShort);
});

it("does not say so of one that is not", () => {
  expect(newPasswordProblem(refused, "x".repeat(129))).toBe(apiMessage(refused));
  const weak = { kind: "api", code: "weak_password" } as const;
  expect(newPasswordProblem(weak, "x".repeat(14))).toBe(apiMessage(weak));
});

import { expect, test } from "vitest";
import {
  addressProblem,
  codeIn,
  pauseLeft,
  readNewEmail,
  readProof,
  registrationLinkIn,
  thisPage,
  waitOf,
} from "./proof";

const beginning = { step: "address", proof: null, email: "", link: null, sentAt: 0, next: "/" };

test("a tab that has kept nothing begins at the beginning", () => {
  for (const kept of [null, undefined, "code", 7, {}, { created: true }]) expect(readProof(kept)).toEqual(beginning);
});

test("after a reload somebody is where they were", () => {
  const kept = {
    step: "code",
    proof: "p",
    email: "new@example.com",
    link: "l",
    sentAt: 5,
    next: "/app-login#port=50000&challenge=c",
  };
  expect(readProof(kept)).toEqual(kept);
  expect(readProof({ ...kept, step: "password" }).step).toBe("password");
});

test("a step without its proof or its address is the first one, with what there is filled in", () => {
  const kept = { step: "password", proof: "p", email: "new@example.com", next: "/settings" };
  expect(readProof({ ...kept, proof: undefined })).toEqual({ ...beginning, email: kept.email, next: "/settings" });
  expect(readProof({ ...kept, email: "" })).toEqual({ ...beginning, next: "/settings" });
  expect(readProof({ ...kept, step: "end" }).step).toBe("address");
});

test("another address is only waited for if all of it is there, and if it is for this account", () => {
  const newEmail = { proof: "p", email: "new@example.com", sentAt: 5, own: false, account: "b" };
  expect(readNewEmail({ newEmail }, "b")).toEqual(newEmail);
  expect(readNewEmail({ newEmail: { ...newEmail, own: true } }, "b")?.own).toBe(true);
  expect(readNewEmail({ newEmail }, "c")).toBeNull();
  for (const kept of [null, undefined, "code", {}, newEmail, { newEmail: null }]) expect(readNewEmail(kept, "b")).toBeNull();
  for (const part of ["proof", "email", "account"]) {
    expect(readNewEmail({ newEmail: { ...newEmail, [part]: undefined } }, "b"), part).toBeNull();
  }
  // Nor is it taken for the way to an account or to a password.
  expect(readProof({ newEmail })).toEqual(beginning);
});

test("the way on is a page of this server with all of its address, or the first page", () => {
  for (const next of ["/", "/settings", "/?link", "/meetings/a%2Fb/recordings", "/app-login#port=50000&challenge=c"]) {
    expect(readProof({ next }).next).toBe(next);
  }
  const elsewhere = ["https://meet.example/", "//meet.example/", "/\\meet.example", "/\t/meet.example"];
  for (const next of [...elsewhere, "settings", 7]) expect(readProof({ next }).next).toBe("/");
});

test("the page that is open is named with what stands after its #", () => {
  const { pathname, search, hash } = new URL("https://meet.example/app-login?a=b#port=50000&challenge=c");
  expect(thisPage({ pathname, search, hash })).toBe("/app-login?a=b#port=50000&challenge=c");
});

test("a code counts however its digits are typed", () => {
  const ways = ["12345678", " 1234 5678 ", "1234-5678", "１２３４５６７８", "１２３４　５６７８", "1234－5678", "1234ー5678"];
  for (const typed of [...ways, "12–34—56−78", "12ｰ34‐5678"]) expect(codeIn(typed), typed).toBe("12345678");
  for (const typed of ["", "1234567", "123456789", "1234567a", "1234.5678", "一二三四五六七八"]) {
    expect(codeIn(typed), typed).toBeNull();
  }
});

test("only a whole link for registering is one", () => {
  const token = "0123456789abcdef".repeat(4);
  expect(registrationLinkIn(` https://meet.example/register#${token}\n`)).toBe(token);
  for (const typed of [
    "",
    token,
    `https://meet.example/join/${token}`,
    "https://meet.example/register",
    `https://meet.example/register#${token.slice(1)}`,
    `https://meet.example/register#${token}0`,
    `https://meet.example/register#${token.toUpperCase()}`,
    `https://meet.example/register#${token} https://meet.example/`,
  ]) {
    expect(registrationLinkIn(typed), typed).toBeNull();
  }
});

test("an address without an @ or with a space is seen before it is sent", () => {
  for (const typed of ["", "a", "a@", "@example.com", "a b@example.com", "a@exam ple.com", "a　b@example.com"]) {
    expect(addressProblem(typed, true), typed).toBe("wrong");
    expect(addressProblem(typed, false), typed).toBe("wrong");
  }
  expect(addressProblem(" new@example.com ", true)).toBeNull();
  // A domain in other letters has a form for mail.
  expect(addressProblem("new@例え.test", true)).toBeNull();
});

test("letters outside ASCII before the @ only matter where a mail has to arrive", () => {
  for (const typed of ["参加者@example.com", "é@example.com", "ａ@example.com"]) {
    expect(addressProblem(typed, true), typed).toBe("notReachable");
    expect(addressProblem(typed, false), typed).toBeNull();
  }
});

test("a wait is named by the next round word", () => {
  expect([undefined, 0, 1, 60, 120].map((seconds) => waitOf(seconds))).toEqual(Array(5).fill("minute"));
  expect([121, 3600, 7200].map((seconds) => waitOf(seconds))).toEqual(Array(3).fill("hour"));
  expect([7201, 86_400].map((seconds) => waitOf(seconds))).toEqual(Array(2).fill("day"));
});

test("the next mail can be asked for a minute after the last one, also after a reload", () => {
  expect(pauseLeft(1000, 1000)).toBe(60_000);
  expect(pauseLeft(1000, 31_000)).toBe(30_000);
  expect(pauseLeft(1000, 61_000)).toBe(0);
  expect(pauseLeft(0, 1_800_000_000_000)).toBe(0);
  // The clock was set back meanwhile.
  expect(pauseLeft(90_000, 1000)).toBe(0);
});

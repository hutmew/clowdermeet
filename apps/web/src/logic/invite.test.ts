import { describe, expect, it } from "vitest";
import { inviteAddress } from "./invite";

const invite = "0123456789abcdef".repeat(4);

describe("inviteAddress", () => {
  it("takes an invite link of any server", () => {
    expect(inviteAddress(`  https://meet.example/join/${invite}\n`)).toBe(`https://meet.example/join/${invite}`);
    expect(inviteAddress(`HTTP://127.0.0.1:8787/join/${invite}/`)).toBe(`HTTP://127.0.0.1:8787/join/${invite}/`);
  });

  it("takes one from before", () => {
    const link = `https://meet.example/join/${invite.slice(32)}`;
    expect(inviteAddress(link)).toBe(link);
  });

  it("takes nothing else", () => {
    const others = ["", "abc", "https://meet.example/", "https://meet.example/join/", `javascript:/join/${invite}`];
    for (const other of [...others, `https://meet.example/rooms/${invite}`, invite]) {
      expect(inviteAddress(other)).toBeNull();
    }
  });

  it("takes none that was damaged on the way", () => {
    for (const damaged of [invite.slice(1), `${invite}a`, invite.toUpperCase(), `${invite.slice(1)}…`, "abc-123"]) {
      expect(inviteAddress(`https://meet.example/join/${damaged}`)).toBeNull();
    }
  });
});

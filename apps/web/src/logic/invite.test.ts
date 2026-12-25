import { describe, expect, it } from "vitest";
import { inviteAddress } from "./invite";

describe("inviteAddress", () => {
  it("takes an invite link of any server", () => {
    expect(inviteAddress("  https://meet.example/join/abc-123\n")).toBe("https://meet.example/join/abc-123");
    expect(inviteAddress("http://127.0.0.1:8787/join/abc/")).toBe("http://127.0.0.1:8787/join/abc/");
  });

  it("takes nothing else", () => {
    for (const other of ["", "abc", "https://meet.example/", "https://meet.example/join/", "javascript:/join/abc"]) {
      expect(inviteAddress(other)).toBeNull();
    }
  });
});

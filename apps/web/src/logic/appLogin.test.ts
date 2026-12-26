import { expect, it, test } from "vitest";
import { answerAddress, readAppLogin } from "./appLogin";

const challenge = "0123456789abcdef".repeat(4);

it("reads what the app has written", () => {
  const read = readAppLogin(`#port=49152&challenge=${challenge}`);
  expect(read).toEqual({ port: 49152, challenge });
  expect(answerAddress(read!, "a&b")).toBe("http://127.0.0.1:49152/?code=a%26b");
  for (const port of [1024, 65535]) expect(readAppLogin(`#challenge=${challenge}&port=${port}`)?.port).toBe(port);
});

test.each([
  ["nothing", ""],
  ["no port", `#challenge=${challenge}`],
  ["a port of the system", `#port=1023&challenge=${challenge}`],
  ["a port that there is not", `#port=65536&challenge=${challenge}`],
  ["a port that is no number", `#port=80a0&challenge=${challenge}`],
  ["a port that leads elsewhere", `#port=8080@example.com&challenge=${challenge}`],
  ["another way to write a number", `#port=1e4&challenge=${challenge}`],
  ["no challenge", "#port=49152"],
  ["a challenge that is too short", `#port=49152&challenge=${challenge.slice(1)}`],
  ["a challenge in capitals", `#port=49152&challenge=${challenge.toUpperCase()}`],
])("takes no address with %s", (_, hash) => {
  expect(readAppLogin(hash)).toBeNull();
});

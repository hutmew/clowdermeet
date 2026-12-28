import assert from "node:assert/strict";
import { once } from "node:events";
import { connect } from "node:net";
import { after, before, describe, it } from "node:test";
import { codeIn, MailServer } from "./mail.ts";

const base64 = (text: string) => Buffer.from(text).toString("base64");

/** Says all of it in pieces, and returns the answers once the other end has hung up. */
async function say(port: number, text: string): Promise<string> {
  const socket = connect(port, "127.0.0.1");
  let answers = "";
  socket.on("data", (answer) => void (answers += answer));
  for (let at = 0; at < text.length; at += 7) socket.write(text.slice(at, at + 7));
  await once(socket, "close");
  return answers;
}

describe("the mail server of the tests", () => {
  const server = new MailServer();
  before(() => server.start());
  after(() => server.stop());

  const text = "確認コードをお送りします。\r\n\r\n  0123 4567\r\n\r\nおわり\r\n";
  const mail = [
    "EHLO there",
    "MAIL FROM:<meet@example.com> BODY=8BITMIME",
    "RCPT TO:<b@example.com>",
    "DATA",
    `Subject: =?utf-8?b?${base64("【確認】")}?=`,
    ` =?utf-8?b?${base64("コード")}?=`,
    "Content-Transfer-Encoding: base64",
    "",
    base64(text).slice(0, 40),
    base64(text).slice(40),
    ".",
    "QUIT",
    "",
  ].join("\r\n");

  it("reads a mail", async () => {
    assert.match(await say(server.port, mail), /^220 [^]*\r\n221 bye\r\n$/);
    const received = await server.wait("b@example.com", 1);
    assert.deepEqual(received, { to: "b@example.com", subject: "【確認】コード", text: text.replaceAll("\r\n", "\n") });
    assert.equal(codeIn(received), "0123 4567");
    assert.deepEqual(server.to("a@example.com"), []);
    assert.deepEqual(server.subjects(), { "b@example.com": ["【確認】コード"] });
  });

  it("counts mails, and not whoever only knocks or hangs up in the middle", async () => {
    const before = server.mails.length;
    await say(server.port, "GET / HTTP/1.1\r\n\r\nQUIT\r\n");
    const socket = connect(server.port, "127.0.0.1");
    socket.write(mail.slice(0, 150));
    await once(socket, "data");
    socket.destroy();
    await say(server.port, mail);
    assert.equal(server.mails.length, before + 1);
  });

  it("goes away, and is back at the same place", async () => {
    const { port, mails } = server;
    const before = mails.length;
    await server.stop();
    await assert.rejects(once(connect(port, "127.0.0.1"), "connect"), { code: "ECONNREFUSED" });
    await server.start();
    assert.equal(server.port, port);
    await say(port, mail);
    assert.equal(mails.length, before + 1);
  });
});

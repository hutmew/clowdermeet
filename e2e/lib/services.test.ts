import assert from "node:assert/strict";
import { after, before, describe, it } from "node:test";
import { hear, keys, PretendServices, voices } from "./services.ts";
import { phrase } from "./signal.ts";

const rate = 16_000;

/** Somebody at 16 kHz, who says the same as in a browser from the first phrase to the last one, and nothing after that. */
function talk(hertz: number, seconds: number, phrases: number[]): Int16Array {
  const samples = new Int16Array(seconds * rate);
  for (const { from, to, gain } of phrases.flatMap((number) => phrase(hertz, number))) {
    for (let n = Math.ceil((from * rate) / 1000); n < Math.min((to * rate) / 1000, samples.length); n++) {
      samples[n] = 32767 * gain * Math.sin((2 * Math.PI * hertz * n) / rate);
    }
  }
  return samples;
}

/** Without a pause, from one second to another. */
function tone(hertz: number, seconds: number, from: number, to: number): Int16Array {
  const wave = (n: number) => (n >= from * rate && n < to * rate ? 8000 * Math.sin((2 * Math.PI * hertz * n) / rate) : 0);
  return Int16Array.from({ length: seconds * rate }, (_, n) => wave(n));
}

const bytesOf = (samples: Int16Array) => new Uint8Array(samples.buffer as ArrayBuffer);

function wavOf(samples: Int16Array): Uint8Array<ArrayBuffer> {
  const wav = Buffer.alloc(44 + 2 * samples.length);
  wav.write("RIFF", 0, "latin1");
  wav.write("WAVEfmt ", 8, "latin1");
  wav.write("data", 36, "latin1");
  for (const [at, value] of [
    [4, wav.length - 8],
    [16, 16],
    [20, 1 | (1 << 16)],
    [24, rate],
    [28, 2 * rate],
    [32, 2 | (16 << 16)],
    [40, 2 * samples.length],
  ] as const) {
    wav.writeUInt32LE(value, at);
  }
  wav.set(bytesOf(samples), 44);
  return new Uint8Array(wav);
}

describe("the ears of the pretend services", () => {
  it("hear the people of these tests, and where they are silent for more than a second", () => {
    for (const hertz of Object.keys(voices).map(Number)) {
      const said = [0, 1, 2, 5, 6].flatMap((number) => phrase(hertz, number));
      const heard = hear(talk(hertz, 16, [0, 1, 2, 5, 6]));
      assert.deepEqual(heard.map((one) => one.hertz), [hertz, hertz], `${hertz} Hz`);
      const [before, after] = [said.findLast(({ to }) => to <= 6000)!, said.find(({ from }) => from >= 10_000)!];
      const expected = [said[0]!.from, before.to, after.from, said.at(-1)!.to];
      const found = heard.flatMap(({ fromMs, toMs }) => [fromMs, toMs]);
      found.forEach((ms, n) => assert.ok(Math.abs(ms - expected[n]!) <= 25, `${ms} ms, and not ${expected[n]}`));
    }
  });

  it("do not take music for somebody", () => {
    const chord = [220, 277.2, 329.6].map((hertz) => tone(hertz, 4, 0, 4));
    const music = Int16Array.from(chord[0]!, (_, n) => chord.reduce((sum, note) => sum + note[n]! / 5, 0));
    assert.deepEqual(hear(music), []);
  });

  it("do not take the click of a note that begins in the middle of a wave for somebody", () => {
    // In the step of 20 ms in which it begins there is a little of every tone, and most of the one an octave above.
    for (const from of [16_084, 16_100, 16_120]) assert.deepEqual(hear(tone(220, 3, from / rate, 2)), [], `from ${from}`);
  });
});

describe("the pretend services", () => {
  const services = new PretendServices();
  before(() => services.start());
  after(() => services.stop());

  type Change = (form: FormData) => void;
  const ofElevenLabs = { "xi-api-key": keys.elevenlabs };
  const elevenLabs = (samples: Int16Array, change: Change = () => {}, headers: HeadersInit = ofElevenLabs) => {
    const form = new FormData();
    for (const [name, value] of [
      ["model_id", "scribe_v3"],
      ["file_format", "pcm_s16le_16"],
      ["language_code", "ja"],
      ["secondary_language_codes", "en"],
      ["timestamps_granularity", "word"],
      ["tag_audio_events", "false"],
      ["diarize", "false"],
      ["keyterms", "参加者A"],
    ] as const) {
      form.append(name, value);
    }
    form.append("file", new Blob([bytesOf(samples) as BufferSource]), "speech.pcm");
    change(form);
    return fetch(`${services.url}/v1/speech-to-text`, { method: "POST", headers, body: form });
  };

  const azure = (samples: Int16Array, more = {}, key = keys.azure) => {
    const form = new FormData();
    form.append("audio", new Blob([wavOf(samples)]), "speech.wav");
    const enhancedMode = {
      enabled: true,
      model: "MAI-Transcribe-2.5",
      modelOptions: { timestamps: "word", transcribeStyle: "verbatim" },
    };
    form.append("definition", JSON.stringify({ enhancedMode, locales: ["ja"], ...more }));
    const headers = { "ocp-apim-subscription-key": key };
    return fetch(`${services.url}/speechtotext/transcriptions:transcribe?api-version=2025-10-15`, {
      method: "POST",
      headers,
      body: form,
    });
  };

  const question = [
    "<terms>",
    "A&amp;B",
    '</terms>\n<transcript title="定例会議" length="0:00:12">',
    "[1] 0:00:01 参加者A: いち、に。",
    "[2] 0:00:04 参加者B: 1 &lt; 2",
    "</transcript>\n\n上の発言録を要約してください。",
  ].join("\n");
  const withFallbacks = "server-side-fallback-2026-07-01";
  const claude = (path: string, change: Record<string, unknown> = {}, beta = withFallbacks, key = `Bearer ${keys.anthropic}`) => {
    const body = {
      model: "claude-opus-5-6",
      system: "要約",
      output_config: { effort: "medium", format: { type: "json_schema", schema: {} } },
      messages: [{ role: "user", content: [{ type: "text", text: question }] }],
      ...change,
    };
    const headers = { authorization: key, "anthropic-version": "2023-06-01", "anthropic-beta": beta };
    return fetch(`${services.url}/v1/messages${path}`, { method: "POST", headers, body: JSON.stringify(body) });
  };
  const whole = { stream: true, max_tokens: 32_000, fallbacks: "default" };

  const schema = { type: "object", properties: { overview: { type: "string" } }, required: ["overview"], additionalProperties: false };
  const post = (path: string, headers: Record<string, string>, body: unknown) =>
    fetch(services.url + path, {
      method: "POST",
      headers: { "content-type": "application/json", ...headers },
      body: JSON.stringify(body),
    });
  const openai = (path: string, change: Record<string, unknown> = {}, key = `Bearer ${keys.openai}`) =>
    post(`/v1/responses${path}`, { authorization: key }, {
      model: "gpt-6.2-sol",
      instructions: "要約",
      input: question,
      reasoning: { effort: "medium" },
      text: { format: { type: "json_schema", name: "summary", strict: true, schema } },
      ...change,
    });
  const wholeOfOpenAi = { max_output_tokens: 32_000, store: false, prompt_cache_options: { mode: "explicit" } };
  const google = (change: Record<string, unknown> = {}, headers: Record<string, string> = { "x-goog-api-key": keys.google }) =>
    post("/v1/interactions", headers, {
      model: "gemini-helium",
      system_instruction: "要約",
      input: question,
      generation_config: { max_output_tokens: 32_000, thinking_level: "medium" },
      response_format: { type: "text", mime_type: "application/json", schema },
      store: false,
      cache_control: { mode: "off" },
      ...change,
    });
  const countsForGoogle = (texts: string[]) =>
    post("/v1/models/gemini-helium:countTokens", { "x-goog-api-key": keys.google }, {
      contents: [{ role: "user", parts: texts.map((text) => ({ text })) }],
    });

  /** What was wrong with the request that this makes. */
  const complaintAbout = async (answer: Promise<Response>) => {
    const { status } = await answer;
    const last = services.asked.at(-1)!;
    assert.deepEqual([status, last.status], [400, 400], last.complaint);
    return last.complaint!;
  };

  it("write a word for each second of a tone, with its times, and a sentence for ten", async () => {
    const samples = tone(660, 14, 1, 13);
    const answer = (await (await elevenLabs(samples)).json()) as { text: string; words: { text: string; start: number; end: number }[] };
    assert.equal(answer.text, "いち、に、さん、し、ご、ろく、しち、はち、きゅう、じゅう。いち、に。");
    assert.deepEqual(answer.words.map(({ start, end }) => [start, end])[1], [2, 3]);
    assert.deepEqual([services.asked.at(-1)!.audioMs, services.asked.at(-1)!.terms], [14_000, ["参加者A"]]);

    const { phrases } = (await (await azure(tone(1000, 4, 1, 3))).json()) as { phrases: { text: string; words: { text: string }[] }[] };
    assert.deepEqual(phrases.map(({ text }) => text), ["one, two."]);
    assert.deepEqual(phrases[0]!.words.map(({ text }) => text), ["one", "two"]);
    const nobody = (await (await elevenLabs(new Int16Array(rate))).json()) as { words: unknown[] };
    assert.deepEqual(nobody.words, []);
  });

  it("delete a transcript once", async () => {
    const [id] = services.kept;
    const forget = (key = keys.elevenlabs) =>
      fetch(`${services.url}/v1/speech-to-text/transcripts/${id}`, { method: "DELETE", headers: { "xi-api-key": key } });
    assert.match(await complaintAbout(forget(keys.azure)), /^another key/);
    assert.equal(services.kept.has(id!), true);
    assert.equal((await forget()).status, 200);
    assert.equal(services.kept.has(id!), false);
    assert.match(await complaintAbout(forget()), /nobody has kept/);
  });

  it("say whether a key works, without making anything", async () => {
    const before = services.asked.length;
    const tryAt = (path: string, headers: Record<string, string>) => fetch(services.url + path, { headers });
    const none = "/v1/speech-to-text/transcripts/none";
    const list = "/speechtotext/transcriptions?top=1&api-version=2025-10-15";
    // Nobody has this one, and whoever may know that has a key that works.
    assert.equal((await tryAt(none, ofElevenLabs)).status, 404);
    assert.match(await complaintAbout(tryAt(none, { "xi-api-key": keys.azure })), /^another key/);
    const listed = await tryAt(list, { "ocp-apim-subscription-key": keys.azure });
    assert.deepEqual([listed.status, await listed.json()], [200, { values: [] }]);
    assert.match(await complaintAbout(tryAt(list, ofElevenLabs)), /^no key/);
    assert.match(await complaintAbout(tryAt(list.replace("top=1", "top=100"), ofElevenLabs)), /^no such address/);
    // A question without lines is for those who have a model.
    const empty = '<terms>\n</terms>\n<transcript title="" length="0:00:00">\n</transcript>\n\n上の発言録を要約してください。';
    assert.equal((await claude("/count_tokens", { messages: [{ role: "user", content: empty }] })).status, 200);
    services.misbehave("trying", { status: 401 });
    assert.equal((await tryAt(none, ofElevenLabs)).status, 401);
    const asked = services.asked.slice(before).filter(({ complaint }) => !complaint);
    assert.deepEqual(asked.map(({ service, wanted, status }) => `${service}: ${wanted} ${status}`), [
      "elevenlabs: trying 404",
      "azure: trying 200",
      "anthropic: counting 200",
      "elevenlabs: trying 401",
    ]);
  });

  it("sum up the lines that they get", async () => {
    assert.deepEqual(await (await claude("/count_tokens")).json(), { input_tokens: [...`要約${question}`].length });
    const events = (await (await claude("", whole)).text()).matchAll(/^data: (.*)$/gm);
    const text = [...events].map(([, data]) => JSON.parse(data!).delta?.text ?? "").join("");
    const { overview, topics, mentions } = JSON.parse(text);
    assert.deepEqual([overview, mentions[0].name], ["2人が2行を話しました。", "A&B"]);
    assert.deepEqual(topics[1], { title: "参加者Bの話", text: "1 < 2", line: 2 });
    assert.deepEqual(services.of("summary")[0]!.lines![1], { name: "参加者B", text: "1 < 2" });

    // The other ones write the same one, each in its own form.
    const tokens = [...`要約${question}`].length;
    const { input_tokens } = (await (await openai("/input_tokens")).json()) as { input_tokens: number };
    assert.equal(input_tokens, tokens);
    const { output } = (await (await openai("", wholeOfOpenAi)).json()) as { output: { type: string; content: { text: string }[] }[] };
    assert.deepEqual(output.map(({ type }) => type), ["reasoning", "message"]);
    assert.equal(output[1]!.content[0]!.text, text);
    const counted = (await (await countsForGoogle(["要約", JSON.stringify(schema), question])).json()) as { totalTokens: number };
    assert.equal(counted.totalTokens, tokens + JSON.stringify(schema).length);
    const { steps } = (await (await google()).json()) as { steps: { type: string; content: { text: string }[] }[] };
    assert.deepEqual(steps.map(({ type }) => type), ["thought", "model_output"]);
    assert.equal(steps[1]!.content[0]!.text, text);
  });

  it("complain about whatever is missing, unknown or wrong", async () => {
    const samples = tone(660, 1, 0, 1);
    const before = services.complaints.length;
    let count = 0;
    const wrong = async (answer: Promise<Response>, complaint: RegExp) => {
      count++;
      assert.match(await complaintAbout(answer), complaint);
    };
    await wrong(elevenLabs(samples, (form) => form.delete("diarize")), /^diarize is not false/);
    await wrong(elevenLabs(samples, (form) => form.append("diarize", "false")), /^diarize is not false/);
    await wrong(elevenLabs(samples, (form) => form.append("webhook", "true")), /^an unknown field: webhook/);
    await wrong(elevenLabs(samples, (form) => form.append("keyterms", "<b>")), /^a term/);
    await wrong(elevenLabs(samples, (form) => form.delete("file")), /^not one file/);
    await wrong(elevenLabs(samples.slice(0, 100)), /^less than 100 ms/);
    await wrong(elevenLabs(samples, undefined, { authorization: "key" }), /^no key/);
    await wrong(elevenLabs(samples, undefined, { ...ofElevenLabs, authorization: "key" }), /^a key beside/);
    await wrong(elevenLabs(samples, undefined, { "xi-api-key": keys.azure }), /^another key than the one of elevenlabs/);
    await wrong(azure(samples, {}, keys.elevenlabs), /^another key than the one of azure/);
    await wrong(claude("", whole, withFallbacks, `Bearer ${keys.elevenlabs}`), /^another key than the one of anthropic/);
    await wrong(claude("/count_tokens", {}, withFallbacks, keys.anthropic), /^another key than the one of anthropic/);
    await wrong(azure(samples, { locales: ["ja", "en"] }), /^not one language/);
    await wrong(azure(samples, { profanityFilterMode: "None" }), /^an unknown part/);
    await wrong(azure(samples, { phraseList: { phrases: [] } }), /^an empty list/);
    await wrong(claude("", { ...whole, fallbacks: undefined }), /^no fallbacks/);
    await wrong(claude("", whole, "another"), /^no fallbacks/);
    await wrong(claude("", { ...whole, temperature: 1 }), /^an unknown field: temperature/);
    await wrong(claude("/count_tokens", whole), /^an unknown field: stream/);
    await wrong(claude("", { ...whole, messages: [{ role: "user", content: question.replace("[2]", "[3]") }] }), /^a line/);
    await wrong(openai("", wholeOfOpenAi, keys.openai), /^another key than the one of openai/);
    await wrong(openai("", wholeOfOpenAi, `Bearer ${keys.anthropic}`), /^another key than the one of openai/);
    await wrong(openai("", { ...wholeOfOpenAi, store: undefined }), /^it would keep/);
    await wrong(openai("", { ...wholeOfOpenAi, prompt_cache_options: undefined }), /^it would write/);
    await wrong(openai("", { ...wholeOfOpenAi, temperature: 1 }), /^an unknown field: temperature/);
    await wrong(openai("/input_tokens", { store: false }), /^an unknown field: store/);
    await wrong(openai("", { ...wholeOfOpenAi, model: "claude-opus-5-6" }), /^no such model/);
    const loose = { type: "json_schema", name: "summary", strict: true, schema: { ...schema, required: [] } };
    await wrong(openai("", { ...wholeOfOpenAi, text: { format: loose } }), /^another format, or no schema/);
    await wrong(google({}, { "x-goog-api-key": keys.openai }), /^another key than the one of google/);
    await wrong(google({}, { "x-goog-api-key": keys.google, authorization: "key" }), /^a key beside/);
    await wrong(google({ store: undefined }), /^it would keep/);
    await wrong(google({ cache_control: undefined }), /^it would write/);
    await wrong(google({ stream: true }), /^an unknown field: stream/);
    await wrong(google({ generation_config: { max_output_tokens: 100_000, thinking_level: "medium" } }), /^no max_output_tokens/);
    await wrong(countsForGoogle(["要約", question]), /^not three texts/);
    await wrong(fetch(`${services.url}/v1/models`), /^no such address/);
    assert.equal(services.complaints.length, before + count);
  });

  it("remember which of them each request was for", async () => {
    const samples = tone(660, 1, 0, 1);
    const before = services.asked.length;
    assert.equal((await elevenLabs(samples)).status, 200);
    assert.equal((await azure(samples)).status, 200);
    assert.equal((await claude("/count_tokens")).status, 200);
    assert.equal((await claude("", whole)).status, 200);
    assert.equal((await openai("", wholeOfOpenAi)).status, 200);
    assert.equal((await google()).status, 200);
    assert.equal((await fetch(`${services.url}/v1/models`)).status, 400);
    const asked = services.asked.slice(before).map(({ service, wanted }) => [service, wanted]);
    assert.deepEqual(asked, [
      ["elevenlabs", "transcript"],
      ["azure", "transcript"],
      ["anthropic", "counting"],
      ["anthropic", "summary"],
      ["openai", "summary"],
      ["google", "summary"],
      [null, null],
    ]);
  });

  it("misbehave as often as they are told to, and only at that", async () => {
    const samples = tone(660, 1, 0, 1);
    services.misbehave("transcript", { status: 503 }, null, "half an answer");
    assert.equal((await claude("/count_tokens")).status, 200);
    assert.equal((await elevenLabs(samples)).status, 503);
    assert.equal((await elevenLabs(samples)).status, 200);
    const broken = await elevenLabs(samples);
    assert.equal(broken.status, 200);
    await assert.rejects(broken.text());
    assert.equal(services.asked.at(-1)!.status, null);
    assert.equal((await elevenLabs(samples)).status, 200);
  });

  it("go away, also while somebody waits for an answer, and are back at the same place", async () => {
    const { port } = services;
    const samples = tone(660, 1, 0, 1);
    services.misbehave("transcript", "silence");
    const before = services.asked.length;
    const waits = assert.rejects(elevenLabs(samples));
    while (services.asked.length === before) await new Promise((resolve) => setTimeout(resolve, 10));
    await services.stop();
    await waits;
    await assert.rejects(elevenLabs(samples));
    await services.start();
    assert.equal(services.port, port);
    assert.equal((await elevenLabs(samples)).status, 200);
  });
});

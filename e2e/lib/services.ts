// The speech services and those for summaries as a small HTTP server of our own on 127.0.0.1, which passes nothing on.
// So no test ever asks a real one, or needs a key. The tests in Rust have one like it in
// crates/server/tests/support/services.rs, which knows more ways to misbehave.
//
// - It is strict: whatever is missing, unknown or wrong in a request is a complaint, and gets 400.
// - It hears: everybody here is a tone, and `voices` says who has which. It writes a word for each second of a tone. A
//   summary is worked out from the lines that it gets.
import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { isDeepStrictEqual } from "node:util";

/** What is written of each tone, in Hz: the first second of a sentence, the second one and so on. */
export const voices: Record<number, string[]> = {
  660: ["いち", "に", "さん", "し", "ご", "ろく", "しち", "はち", "きゅう", "じゅう"],
  1000: ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"],
  820: ["ひとつ", "ふたつ", "みっつ", "よっつ", "いつつ", "むっつ", "ななつ", "やっつ", "ここのつ", "とお"],
  440: ["un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix"],
};

/** Which speech service it is. All of them are here at the same time, at addresses of their own. */
export type SpeechService = "elevenlabs" | "azure";
/** Whose model writes the summaries. */
export type SummaryService = "anthropic" | "openai" | "google";
export type Service = SpeechService | SummaryService;
/** Which one makes the transcripts and which one the summaries, for a server or for somebody. */
export type Services = { speech: SpeechService; summary: SummaryService };
/** What people read. */
export const serviceNames: Record<Service, string> = {
  elevenlabs: "ElevenLabs",
  azure: "Microsoft Azure",
  anthropic: "Anthropic",
  openai: "OpenAI",
  google: "Google",
};
/** Each takes its own and no other one, so a key that goes to the wrong service is noticed. */
export const keys: Record<Service, string> = {
  elevenlabs: "elevenlabs-of-the-tests",
  azure: "azure-of-the-tests",
  anthropic: "anthropic-of-the-tests",
  openai: "openai-of-the-tests",
  google: "google-of-the-tests",
};
/** The models that our server asks for. */
const [scribe, maiTranscribe] = ["scribe_v3", "MAI-Transcribe-2.5"];
export const [opus, sol, helium] = ["claude-opus-5-6", "gpt-6.2-sol", "gemini-helium"];

export type Wanted =
  | "transcript"
  | "deleting"
  /** Whether a key works. ElevenLabs is asked for a transcript that nobody has, and Azure for a list. */
  | "trying"
  /** For this, whoever has a model counts a question without lines. */
  | "counting"
  | "summary";
/** What it does with one request in place of its answer. Null: nothing but answering. */
export type Misbehaviour =
  | { status: number }
  /** Takes the request and never answers. */
  | "silence"
  /** Breaks off in the middle. */
  | "half an answer"
  | null;

/** A request as it came. */
export type Asked = {
  /** Null for an address that no service has. */
  service: Service | null;
  wanted: Wanted | null;
  /** What was wrong with it. */
  complaint?: string;
  /** The status that it got, or null for as long as there is no whole answer. */
  status: number | null;
  /** Of a request for a transcript: how much sound came with it, and the names and terms. */
  audioMs?: number;
  terms?: string[];
  /** Of a request for a summary: what it has to read. */
  lines?: Said[];
};

export type Said = { name: string; text: string };

class Complaint extends Error {}

function must(right: boolean, complaint: string): asserts right {
  if (!right) throw new Complaint(complaint);
}

export class PretendServices {
  /** The system gives it at the first start, and it stays the same after that. */
  port = 0;
  readonly asked: Asked[] = [];
  /** The transcripts that nobody has had deleted. */
  readonly kept = new Set<string>();
  private server: Server | null = null;
  private readonly next: Record<Wanted, Misbehaviour[]> = {
    transcript: [],
    deleting: [],
    trying: [],
    counting: [],
    summary: [],
  };

  /** For all variables that say where a service is. Before the first start nobody is there. */
  get url() {
    return `http://127.0.0.1:${this.port}`;
  }

  /** From the beginning, or again after `stop`. */
  async start() {
    const server = (this.server = createServer((request, response) => void this.answer(request, response)));
    await new Promise<void>((resolve, reject) => {
      server.once("error", reject).listen(this.port, "127.0.0.1", resolve);
    });
    this.port = (server.address() as AddressInfo).port;
  }

  /** From now on nobody reaches it, and whoever waits for an answer gets none. */
  async stop() {
    const { server } = this;
    this.server = null;
    const closed = new Promise((resolve) => (server ? server.close(resolve) : resolve(null)));
    server?.closeAllConnections();
    await closed;
  }

  /** For the next requests of this kind, one after the other. One that is wrong gets 400 all the same. */
  misbehave(wanted: Wanted, ...how: Misbehaviour[]) {
    this.next[wanted].push(...how);
  }

  /** All requests of this kind, the oldest first. */
  of(wanted: Wanted): Asked[] {
    return this.asked.filter((asked) => asked.wanted === wanted);
  }

  /** What was asked for so far, in one text for each request. People pay for them, so a test looks whether more come later. */
  get sent(): string[] {
    return this.asked.map(({ service, wanted }) => `${service}: ${wanted}`);
  }

  /** What was wrong with all that has come. */
  get complaints(): string[] {
    return this.asked.flatMap(({ complaint }) => complaint ?? []);
  }

  private async answer(request: IncomingMessage, response: ServerResponse) {
    // Whoever has asked can be gone before there is an answer.
    response.on("error", () => {});
    const parts: Buffer[] = [];
    try {
      for await (const part of request) parts.push(part as Buffer);
    } catch {
      return;
    }
    const { method, url = "", headers } = request;
    const address = `${method} ${url}`;
    const id = /^DELETE \/v1\/speech-to-text\/transcripts\/([^/?]+)$/.exec(address)?.[1];
    const [service, wanted] = id ? (["elevenlabs", "deleting"] as const) : (addresses[address] ?? [null, null]);
    const asked: Asked = { service, wanted, status: null };
    const number = this.asked.push(asked);
    const say = (status: number, body: string, type = "application/json") => {
      response.writeHead(status, { "content-type": type });
      response.end(body, () => (asked.status = status));
    };
    let answer: () => string;
    /** Of the answer, if nothing is wrong. */
    let status = 200;
    try {
      const body = Buffer.concat(parts);
      must(service !== null, `no such address: ${address}`);
      hasKey(headers, service);
      if (id) {
        must(this.kept.has(id), `nobody has kept ${id}`);
        answer = () => {
          this.kept.delete(id);
          return JSON.stringify({ message: "Delete completed successfully." });
        };
      } else if (wanted === "trying") {
        const isThere = service === "azure";
        if (!isThere) status = 404;
        const missing = { type: "not_found", code: "transcript_not_found", message: "Nobody has this one." };
        answer = () => JSON.stringify(isThere ? { values: [] } : { detail: missing });
      } else if (wanted === "transcript") {
        const read = service === "elevenlabs" ? forElevenLabs : forAzure;
        const { samples, terms, write } = await read(headers, body);
        Object.assign(asked, { audioMs: samples.length / 16, terms });
        answer = () => {
          const id = `transcription-${number}`;
          if (read === forElevenLabs) this.kept.add(id);
          return JSON.stringify(write(hear(samples), samples.length / 16, id));
        };
      } else {
        const counts = wanted === "counting";
        const { question, count, write } = models[service as SummaryService](headers, body, counts);
        asked.lines = question.lines;
        answer = () => (counts ? JSON.stringify(count) : write(draftOf(question)));
      }
    } catch (error) {
      asked.complaint = error instanceof Error ? error.message : String(error);
      return say(400, JSON.stringify({ error: { message: asked.complaint } }));
    }
    const how = this.next[wanted!].shift();
    if (how === "silence") return;
    if (how && typeof how === "object") return say(how.status, JSON.stringify({ error: { message: "not now" } }));
    const text = answer();
    const type = service === "anthropic" && wanted === "summary" ? "text/event-stream" : "application/json";
    if (how !== "half an answer") return say(status, text, type);
    // The first half has to be on its way before the connection ends.
    response.writeHead(status, { "content-type": type });
    response.write(text.slice(0, text.length / 2), () => setTimeout(() => response.destroy(), 50));
  }
}

const addresses: Record<string, [Service, Wanted]> = {
  "POST /v1/speech-to-text": ["elevenlabs", "transcript"],
  "GET /v1/speech-to-text/transcripts/none": ["elevenlabs", "trying"],
  "POST /speechtotext/transcriptions:transcribe?api-version=2025-10-15": ["azure", "transcript"],
  "GET /speechtotext/transcriptions?top=1&api-version=2025-10-15": ["azure", "trying"],
  "POST /v1/messages/count_tokens": ["anthropic", "counting"],
  "POST /v1/messages": ["anthropic", "summary"],
  "POST /v1/responses/input_tokens": ["openai", "counting"],
  "POST /v1/responses": ["openai", "summary"],
  [`POST /v1/models/${helium}:countTokens`]: ["google", "counting"],
  "POST /v1/interactions": ["google", "summary"],
};

/** The key of this service stands in the header where the service looks for it, and in no other one. */
function hasKey(headers: IncomingMessage["headers"], service: Service) {
  const places = {
    elevenlabs: ["xi-api-key", keys.elevenlabs],
    azure: ["ocp-apim-subscription-key", keys.azure],
    anthropic: ["authorization", `Bearer ${keys.anthropic}`],
    openai: ["authorization", `Bearer ${keys.openai}`],
    google: ["x-goog-api-key", keys.google],
  } as const;
  const [name, expected] = places[service];
  const all = [...Object.values(places).map(([name]) => name), "x-api-key"];
  must(name in headers, `no key in ${name}`);
  must(headers[name] === expected, `another key than the one of ${service} in ${name}`);
  must(all.every((other) => other === name || !(other in headers)), `a key beside the one in ${name}`);
}

type ForSpeech = {
  /** At 16 kHz. */
  samples: Int16Array;
  terms: string[];
  /** The answer in the form of the service. */
  write: (heard: Stretch[], lengthMs: number, id: string) => unknown;
};

async function formOf(headers: IncomingMessage["headers"], body: Buffer): Promise<FormData> {
  const form = new Response(new Uint8Array(body), { headers: { "content-type": headers["content-type"] ?? "" } }).formData();
  return form.catch(() => Promise.reject(new Complaint("no form")));
}

async function soundIn(file: FormDataEntryValue | null): Promise<Buffer> {
  must(file instanceof File && file.name !== "", "no file with a name");
  return Buffer.from(await file.arrayBuffer());
}

function samplesOf(bytes: Buffer): Int16Array {
  must(bytes.length % 2 === 0, "half a sample");
  must(bytes.length >= 3200, "less than 100 ms of audio");
  return Int16Array.from({ length: bytes.length / 2 }, (_, n) => bytes.readInt16LE(2 * n));
}

/** As its page has it, with what we want of it: https://elevenlabs.io/docs/api-reference/speech-to-text/convert */
async function forElevenLabs(headers: IncomingMessage["headers"], body: Buffer): Promise<ForSpeech> {
  const form = await formOf(headers, body);
  const expected = {
    model_id: scribe,
    file_format: "pcm_s16le_16",
    language_code: "ja",
    secondary_language_codes: "en",
    timestamps_granularity: "word",
    tag_audio_events: "false",
    diarize: "false",
  };
  for (const [name, value] of Object.entries(expected)) {
    must(isDeepStrictEqual(form.getAll(name), [value]), `${name} is not ${value}, once`);
  }
  const known = new Set([...Object.keys(expected), "keyterms", "file"]);
  for (const name of form.keys()) must(known.has(name), `an unknown field: ${name}`);
  must(form.getAll("file").length === 1, "not one file");
  const terms = form.getAll("keyterms").map(String);
  for (const term of terms) {
    const right = term.trim() !== "" && [...term].length <= 50 && term.split(/\s+/).length <= 5 && !/[<>{}[\]\\]/.test(term);
    must(right, `a term that it does not take: ${term}`);
  }
  return { samples: samplesOf(await soundIn(form.get("file"))), terms, write: ofElevenLabs };
}

/** The signs belong to the words, and a space is an entry of its own. */
function ofElevenLabs(heard: Stretch[], lengthMs: number, id: string) {
  const entry = (text: string, type: "word" | "spacing", fromMs: number, toMs: number) => ({
    text,
    type,
    start: fromMs / 1000,
    end: toMs / 1000,
    speaker_id: "speaker_0",
    logprob: -0.1,
  });
  const words = heard.flatMap(sentences).flatMap(({ words, hasSpaces }, sentence) =>
    words.flatMap(({ text, sign, fromMs, toMs }, n) => [
      ...(hasSpaces && sentence + n > 0 ? [entry(" ", "spacing", fromMs, fromMs)] : []),
      entry(text + sign, "word", fromMs, toMs),
    ]),
  );
  return {
    language_code: "ja",
    language_probability: 0.98,
    text: words.map(({ text }) => text).join(""),
    words,
    transcription_id: id,
    audio_duration_secs: lengthMs / 1000,
  };
}

/** As its page has it, with what we want of it: https://learn.microsoft.com/azure/ai-services/speech-service/mai-transcribe */
async function forAzure(headers: IncomingMessage["headers"], body: Buffer): Promise<ForSpeech> {
  const form = await formOf(headers, body);
  must(isDeepStrictEqual([...form.keys()], ["audio", "definition"]), `other fields: ${[...form.keys()].join()}`);
  const { enhancedMode, locales, phraseList, ...more } = JSON.parse(String(form.get("definition")));
  must(isDeepStrictEqual(more, {}), `an unknown part of the definition: ${Object.keys(more).join()}`);
  const modelOptions = { timestamps: "word", transcribeStyle: "verbatim" };
  must(isDeepStrictEqual(enhancedMode, { enabled: true, model: maiTranscribe, modelOptions }), "another model or other options");
  must(isDeepStrictEqual(locales, ["ja"]), "not one language");
  const terms = phraseList?.phrases ?? [];
  must(!phraseList || terms.length > 0, "an empty list of phrases");

  const wav = await soundIn(form.get("audio"));
  const names = [wav.toString("latin1", 0, 4), wav.toString("latin1", 8, 16), wav.toString("latin1", 36, 40)];
  must(wav.length > 44 && isDeepStrictEqual(names, ["RIFF", "WAVEfmt ", "data"]), "no plain WAV file");
  const format = [16, 20, 24, 28, 32].map((at) => wav.readUInt32LE(at));
  must(isDeepStrictEqual(format, [16, 0x10001, 16_000, 32_000, 0x100002]), "not 16 kHz with one channel and 16 bit");
  const lengths = [wav.readUInt32LE(4) + 8, wav.readUInt32LE(40) + 44];
  must(isDeepStrictEqual(lengths, [wav.length, wav.length]), "a file of another length than it says");
  return { samples: samplesOf(wav.subarray(44)), terms, write: ofAzure };
}

/** The words stand without signs, and the phrase has them. */
function ofAzure(heard: Stretch[], lengthMs: number) {
  const phrases = heard.flatMap(sentences).map(({ words, hasSpaces }) => {
    const [first, last] = [words[0]!, words.at(-1)!];
    return {
      offsetMilliseconds: first.fromMs,
      durationMilliseconds: last.toMs - first.fromMs,
      text: words.map(({ text, sign }) => text + sign).join(hasSpaces ? " " : ""),
      words: words.map(({ text, fromMs, toMs }) => ({
        text,
        offsetMilliseconds: fromMs,
        durationMilliseconds: toMs - fromMs,
      })),
      locale: "ja",
      confidence: 0,
    };
  });
  const combinedPhrases = [{ text: phrases.map(({ text }) => text).join("") }];
  return { durationMilliseconds: lengthMs, combinedPhrases, phrases };
}

/** From when to when somebody of `voices` was heard. */
export type Stretch = { hertz: number; fromMs: number; toMs: number };

/** Longer than anybody here pauses between two syllables, and shorter than what our server puts between two pieces. */
const pauseMs = 1000;

/** Finds in 16 kHz whose tone sounds when, in steps of 20 ms. */
export function hear(samples: Int16Array): Stretch[] {
  const step = 320;
  /** The notes of the music are nobody's own, and do not look like somebody with this. */
  const waves = Object.keys(voices).map((hertz) => {
    const angle = (n: number) => (2 * Math.PI * Number(hertz) * n) / 16_000;
    const hann = (n: number) => (1 - Math.cos((2 * Math.PI * (n + 0.5)) / step)) / step;
    const wave = (of: (angle: number) => number) => Float64Array.from({ length: step }, (_, n) => 2 * hann(n) * of(angle(n)));
    return { hertz: Number(hertz), cosine: wave(Math.cos), sine: wave(Math.sin) };
  });
  /** Whose tone is the loudest in each step, with 0 for nobody's. */
  const loudest: number[] = [];
  for (let first = 0; first + step <= samples.length; first += step) {
    let [most, who] = [200, 0];
    for (const { hertz, cosine, sine } of waves) {
      let [re, im] = [0, 0];
      for (let n = 0; n < step; n++) {
        re += samples[first + n]! * cosine[n]!;
        im += samples[first + n]! * sine[n]!;
      }
      const loudness = Math.hypot(re, im);
      if (loudness > most) [most, who] = [loudness, hertz];
    }
    loudest.push(who);
  }
  const heard: Stretch[] = [];
  loudest.forEach((who, n) => {
    // A single step is no syllable, which are three steps or more. It is the click of something that begins or ends in
    // the middle of a wave, and such a click has a little of every tone in it.
    if (who === 0 || (loudest[n - 1] !== who && loudest[n + 1] !== who)) return;
    const [fromMs, toMs] = [(n * step) / 16, ((n + 1) * step) / 16];
    const last = heard.at(-1);
    if (last?.hertz === who && fromMs - last.toMs < pauseMs) last.toMs = toMs;
    else heard.push({ hertz: who, fromMs, toMs });
  });
  return heard;
}

type Word = { text: string; sign: string; fromMs: number; toMs: number };

/** A word for each second, and a sentence for each ten of them. Each stretch begins with the first word again. */
function sentences({ hertz, fromMs, toMs }: Stretch): { words: Word[]; hasSpaces: boolean }[] {
  const words = voices[hertz]!;
  const hasSpaces = /^[a-z]/.test(words[0]!);
  const [comma, stop] = hasSpaces ? [",", "."] : ["、", "。"];
  const count = Math.max(1, Math.round((toMs - fromMs) / 1000));
  const all = Array.from({ length: count }, (_, n): Word => {
    const [isLast, begins] = [n === count - 1, fromMs + 1000 * n];
    const sign = isLast || n % words.length === words.length - 1 ? stop : comma;
    return { text: words[n % words.length]!, sign, fromMs: begins, toMs: isLast ? toMs : begins + 1000 };
  });
  return Array.from({ length: Math.ceil(count / words.length) }, (_, n) => ({
    words: all.slice(n * words.length, (n + 1) * words.length),
    hasSpaces,
  }));
}

type Question = { terms: string[]; lines: Said[] };

type ForSummary = {
  question: Question;
  /** The answer to whoever only wants to have the tokens counted. Here each letter is one. */
  count: unknown;
  /** The answer with this summary, in the form of the service. */
  write: (draft: string) => string;
};

/** How each of them reads a request. */
const models: Record<SummaryService, (headers: IncomingMessage["headers"], body: Buffer, counts: boolean) => ForSummary> = {
  anthropic: forClaude,
  openai: forOpenAi,
  google: forGoogle,
};

/** As its pages have it, with what we want of it: https://platform.claude.com/docs/en/api/messages */
function forClaude(headers: IncomingMessage["headers"], body: Buffer, counts: boolean): ForSummary {
  must("anthropic-version" in headers, "no anthropic-version");
  const { model, system, output_config, messages, ...more } = JSON.parse(body.toString());
  must(model === opus, "no such model");
  must(typeof system === "string", "no system prompt");
  must(output_config?.effort === "medium" && output_config.format?.type === "json_schema", "another effort, or no schema");
  must(messages?.length === 1 && messages[0].role === "user", "not one message");
  const text = messages[0].content[0].text ?? messages[0].content;
  if (!counts) {
    const { stream, max_tokens, fallbacks, ...unknown } = more;
    must(stream === true && max_tokens > 0 && max_tokens <= 128_000, "no stream, or no max_tokens");
    const beta = String(headers["anthropic-beta"]).split(/, */);
    must(fallbacks === "default" && beta.includes("server-side-fallback-2026-07-01"), "no fallbacks");
    must(isDeepStrictEqual(unknown, {}), `an unknown field: ${Object.keys(unknown).join()}`);
  } else {
    must(isDeepStrictEqual(more, {}), `an unknown field: ${Object.keys(more).join()}`);
  }
  const tokens = [...system, ...text].length;
  return { question: read(text), count: { input_tokens: tokens }, write: (draft) => ofClaude(draft, tokens) };
}

/** A schema that says of everything in it that it has to be there, and that nothing else may be. */
function isSchema(schema: any): boolean {
  if (schema?.type === "array") return isSchema(schema.items);
  if (schema?.type !== "object") return [schema?.type].flat().every((type) => ["string", "integer", "null"].includes(type));
  const { properties = {}, required, additionalProperties } = schema;
  const isWhole = isDeepStrictEqual(Object.keys(properties).toSorted(), required?.toSorted()) && additionalProperties === false;
  return isWhole && Object.values(properties).every(isSchema);
}

/** As its pages have it, with what we want of it: https://developers.openai.com/api/reference/resources/responses/methods/create */
function forOpenAi(headers: IncomingMessage["headers"], body: Buffer, counts: boolean): ForSummary {
  must(headers["content-type"] === "application/json", "no JSON");
  const { model, instructions, input, reasoning, text, ...more } = JSON.parse(body.toString());
  must(model === sol, "no such model");
  must(typeof instructions === "string" && typeof input === "string", "no instructions, or no input");
  must(isDeepStrictEqual(reasoning, { effort: "medium" }), "another effort");
  const { schema, ...format } = text?.format ?? {};
  const expected = { type: "json_schema", name: "summary", strict: true };
  must(isDeepStrictEqual(format, expected) && Object.keys(text).length === 1 && isSchema(schema), "another format, or no schema");
  if (!counts) {
    const { max_output_tokens, store, prompt_cache_options, ...unknown } = more;
    must(max_output_tokens >= 16 && max_output_tokens <= 128_000, "no max_output_tokens");
    must(store === false, "it would keep the answer");
    must(isDeepStrictEqual(prompt_cache_options, { mode: "explicit" }), "it would write the question into a cache");
    must(isDeepStrictEqual(unknown, {}), `an unknown field: ${Object.keys(unknown).join()}`);
  } else {
    must(isDeepStrictEqual(more, {}), `an unknown field: ${Object.keys(more).join()}`);
  }
  const tokens = [...instructions, ...input].length;
  return {
    question: read(input),
    count: { object: "response.input_tokens", input_tokens: tokens },
    write: (draft) => ofOpenAi(draft, tokens),
  };
}

/** As its pages have it, with what we want of it: https://aistudio.google.com/api-reference/interactions-api/create-interaction?api-version=v1 */
function forGoogle(headers: IncomingMessage["headers"], body: Buffer, counts: boolean): ForSummary {
  must(headers["content-type"] === "application/json", "no JSON");
  const request = JSON.parse(body.toString());
  if (counts) {
    // Of an older part of its interface, which knows texts and no interactions. The model stands in the address.
    const texts: unknown[] = request.contents?.[0]?.parts?.map(({ text }: { text: unknown }) => text) ?? [];
    const expected = { contents: [{ role: "user", parts: texts.map((text) => ({ text })) }] };
    must(isDeepStrictEqual(request, expected), "something else than one content of texts");
    must(texts.length === 3 && texts.every((text) => typeof text === "string"), "not three texts");
    const [system, schema, input] = texts as string[];
    must(isSchema(JSON.parse(schema!)), "no schema");
    const tokens = [...system!, ...schema!, ...input!].length;
    return { question: read(input!), count: { totalTokens: tokens }, write: () => "" };
  }
  const { model, system_instruction, input, generation_config, response_format, store, cache_control, ...unknown } = request;
  must(model === helium, "no such model");
  must(typeof system_instruction === "string" && typeof input === "string", "no system_instruction, or no input");
  const { max_output_tokens, ...generation } = generation_config ?? {};
  must(max_output_tokens >= 1 && max_output_tokens <= 65_536, "no max_output_tokens");
  must(isDeepStrictEqual(generation, { thinking_level: "medium" }), "another thinking_level");
  const { schema, ...format } = response_format ?? {};
  const expected = { type: "text", mime_type: "application/json" };
  must(isDeepStrictEqual(format, expected) && isSchema(schema), "another format, or no schema");
  must(store === false, "it would keep the interaction");
  must(isDeepStrictEqual(cache_control, { mode: "off" }), "it would write the question into a cache");
  must(isDeepStrictEqual(unknown, {}), `an unknown field: ${Object.keys(unknown).join()}`);
  const tokens = [...system_instruction, ...input].length;
  return { question: read(input), count: null, write: (draft) => ofGoogle(draft, tokens) };
}

function read(text: string): Question {
  const parts =
    /^<terms>\n([^<>]*)<\/terms>\n<transcript title="[^"<>]*" length="\d+:\d\d:\d\d">\n([^<>]*)<\/transcript>\n\n上の発言録を要約してください。$/.exec(text);
  must(parts !== null, "another question");
  const plain = (text: string) => text.replaceAll("&lt;", "<").replaceAll("&gt;", ">").replaceAll("&amp;", "&");
  const linesOf = (text: string) => text.split("\n").slice(0, -1);
  return {
    terms: linesOf(parts[1]!).map(plain),
    lines: linesOf(parts[2]!).map((line, n) => {
      const said = /^\[(\d+)\] \d+:\d\d:\d\d (.+?): (.+)$/.exec(line);
      must(said !== null && Number(said[1]) === n + 1, `a line that is not [1] 0:00:03 name: text`);
      return { name: plain(said[2]!), text: plain(said[3]!) };
    }),
  };
}

/** The first line of each speaker is a topic. */
function draftOf({ terms, lines }: Question): string {
  const speakers = [...new Set(lines.map(({ name }) => name))];
  const topics = speakers.map((speaker) => {
    const at = lines.findIndex(({ name }) => name === speaker);
    return { title: `${speaker}の話`, text: lines[at]!.text, line: at + 1 };
  });
  return JSON.stringify({
    overview: `${speakers.length}人が${lines.length}行を話しました。`,
    topics,
    mentions: terms.slice(0, 1).map((name) => ({ name, note: "はじめの用語。", line: 1 })),
    decisions: [],
    actions: [{ text: "また話す。", who: speakers[0] ?? null, line: lines.length }],
  });
}

/** What the model has thought comes first, and then a message. */
function ofOpenAi(draft: string, tokens: number): string {
  const content = [{ type: "output_text", text: draft, annotations: [], logprobs: [] }];
  return JSON.stringify({
    id: "resp_1",
    object: "response",
    status: "completed",
    error: null,
    incomplete_details: null,
    model: sol,
    output: [
      { type: "reasoning", id: "rs_1", summary: [], content: null },
      { type: "message", id: "msg_1", status: "completed", role: "assistant", phase: "final_answer", content },
    ],
    store: false,
    usage: { input_tokens: tokens, output_tokens: 500, output_tokens_details: { reasoning_tokens: 300 }, total_tokens: tokens + 500 },
  });
}

/** What the model has thought is a step of its own, and its tokens are not among those of the output. */
function ofGoogle(draft: string, tokens: number): string {
  return JSON.stringify({
    id: "v1_1",
    object: "interaction",
    status: "completed",
    model: helium,
    steps: [
      { type: "thought", signature: "c2lnbmVk" },
      { type: "model_output", content: [{ type: "text", text: draft }] },
    ],
    usage: { total_input_tokens: tokens, total_output_tokens: 200, total_thought_tokens: 300, total_tokens: tokens + 500 },
  });
}

/** An answer as a stream: https://platform.claude.com/docs/en/build-with-claude/streaming */
function ofClaude(draft: string, tokens: number): string {
  const model = opus;
  const usage = { input_tokens: tokens, output_tokens: 500 };
  const iterations = [
    { type: "message", model, ...usage, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 },
  ];
  const message = {
    id: "msg_1",
    type: "message",
    role: "assistant",
    model,
    content: [],
    stop_reason: null,
    stop_sequence: null,
    stop_details: null,
    usage: { ...usage, output_tokens: 1 },
  };
  const pieces = draft.match(/.{1,50}/gsu)!;
  const events = [
    { type: "message_start", message },
    { type: "content_block_start", index: 0, content_block: { type: "text", text: "" } },
    ...pieces.map((text) => ({ type: "content_block_delta", index: 0, delta: { type: "text_delta", text } })),
    { type: "content_block_stop", index: 0 },
    {
      type: "message_delta",
      delta: { stop_reason: "end_turn", stop_sequence: null, stop_details: null },
      usage: { ...usage, iterations },
    },
    { type: "message_stop" },
  ];
  return events.map((event) => `event: ${event.type}\ndata: ${JSON.stringify(event)}\n\n`).join("");
}

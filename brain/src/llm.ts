// How the brain reaches Claude Opus 5.5.
//  1. An Anthropic API key (saved in the system keychain by GENIQ, passed in ANTHROPIC_API_KEY):
//     the official Anthropic SDK, with server-side fallbacks if a request is declined.
//  2. Otherwise the Claude Code app on this computer (DESKMIND_CLAUDE), which uses the person's
//     own Claude login. It runs in print mode with every tool turned off: text in, text out.
import Anthropic from "@anthropic-ai/sdk";
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";

export const MODEL = "claude-opus-5-5";

export type Turn = { role: "user" | "assistant"; content: string };
export type Effort = "low" | "medium" | "high";

export interface Ask {
  system: string;
  messages: Turn[];
  effort: Effort;
  maxTokens?: number;
}

export interface Llm {
  engine: "anthropic-api" | "claude-code";
  detail: string;
  complete(ask: Ask): Promise<string>;
}

class ApiLlm implements Llm {
  engine = "anthropic-api" as const;
  detail = "Claude Opus 5.5 through your Anthropic API key";
  private client = new Anthropic();

  async complete(ask: Ask): Promise<string> {
    const res = await this.client.beta.messages.create({
      model: MODEL,
      max_tokens: ask.maxTokens ?? 16000,
      // The instructions and data block repeat across a chat, so cache them.
      system: [{ type: "text", text: ask.system, cache_control: { type: "ephemeral" } }],
      messages: ask.messages,
      output_config: { effort: ask.effort },
      betas: ["server-side-fallback-2026-07-01"],
      fallbacks: "default",
    } as Parameters<typeof this.client.beta.messages.create>[0]) as Anthropic.Beta.BetaMessage;
    if (res.stop_reason === "refusal") {
      throw new Error("Claude declined to answer that one. Try asking it another way.");
    }
    const text = res.content
      .filter((b): b is Anthropic.Beta.BetaTextBlock => b.type === "text")
      .map((b) => b.text)
      .join("")
      .trim();
    if (!text) throw new Error("Claude sent back an empty answer.");
    return text;
  }
}

class ClaudeCodeLlm implements Llm {
  engine = "claude-code" as const;
  detail = "Claude Opus 5.5 through Claude Code (your Claude login)";
  constructor(private bin: string) {}

  complete(ask: Ask): Promise<string> {
    // One prompt: earlier turns of the conversation, then the new question.
    const prompt =
      ask.messages.length === 1
        ? ask.messages[0].content
        : ask.messages
            .map((m, i) => (i === ask.messages.length - 1 ? m.content : `${m.role === "user" ? "Earlier question" : "Your earlier answer"}: ${m.content}`))
            .join("\n\n");
    const args = [
      "-p",
      "--model", MODEL,
      "--effort", ask.effort,
      "--output-format", "json",
      "--no-session-persistence",
      "--strict-mcp-config",
      "--restricted",
      "--tools", "",
      "--system-prompt", ask.system,
    ];
    return new Promise((resolve, reject) => {
      const child = spawn(this.bin, args, { stdio: ["pipe", "pipe", "pipe"], env: process.env });
      let out = "";
      let err = "";
      const timer = setTimeout(() => {
        child.kill("SIGTERM");
        reject(new Error("Claude took too long to answer."));
      }, 220_000);
      child.stdout.on("data", (d) => (out += d));
      child.stderr.on("data", (d) => (err += d));
      child.on("error", (e) => {
        clearTimeout(timer);
        reject(new Error(`Couldn't start Claude Code: ${e.message}`));
      });
      child.on("close", (code) => {
        clearTimeout(timer);
        try {
          const r = JSON.parse(out);
          if (r.is_error) return reject(new Error(String(r.result || "Claude Code reported an error.")));
          const text = String(r.result ?? "").trim();
          if (!text) return reject(new Error("Claude sent back an empty answer."));
          resolve(text);
        } catch {
          const hint = /log ?in|auth/i.test(err + out) ? " Open Claude Code once and sign in." : "";
          reject(new Error(`Claude Code didn't answer (exit ${code}).${hint}`));
        }
      });
      child.stdin.end(prompt);
    });
  }
}

let cached: Llm | null | undefined;

/** The way to reach Claude on this computer, or null when there is none. */
export function llm(): Llm | null {
  if (cached !== undefined) return cached;
  const cli = process.env.DESKMIND_CLAUDE;
  if (process.env.ANTHROPIC_API_KEY) cached = new ApiLlm();
  else if (cli && existsSync(cli)) cached = new ClaudeCodeLlm(cli);
  else cached = null;
  return cached;
}

export function requireLlm(): Llm {
  const l = llm();
  if (!l) throw new Error("Claude isn't connected. Install Claude Code and sign in, or add an Anthropic API key in GENIQ.");
  return l;
}

/** Find the JSON object in a reply (models sometimes wrap it in a code fence). */
export function parseJson<T>(text: string): T {
  const start = text.indexOf("{");
  const end = text.lastIndexOf("}");
  if (start < 0 || end <= start) throw new Error("Claude's answer wasn't in the expected format.");
  return JSON.parse(text.slice(start, end + 1)) as T;
}

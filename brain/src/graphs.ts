// The brain's LangGraph flows.
//  chat    — answer questions about the people using GENIQ, keeping each conversation's history
//            (MemorySaver, one thread per chat).
//  recap   — a short "welcome back" note from the last session.
//  reflect — read one session and write a summary, durable facts and a persona; this is how each
//            session teaches GENIQ about a person.
import { Annotation, END, MemorySaver, START, StateGraph } from "@langchain/langgraph";
import { MODEL, llm, parseJson, requireLlm, type Turn } from "./llm.js";

// ---------- chat ----------

const CHAT_RULES = `You are GENIQ's analyst. GENIQ is a desktop app that opens each person's browsers across their desktops and keeps a record of how they work.
You answer questions about the people (profiles) on this computer, using only the data between <data> tags.
Rules:
- Use only the data. If it doesn't cover the question, say what's missing and what would help (for example "more sessions").
- Give real numbers and site names from the data. Never invent numbers, sites or times.
- Keep answers short: 2 to 5 sentences, or a short list. Your answer may be read aloud, so no tables or headings.
- "Focused" or "in front" means the window the person was looking at; "active" means they were also using the keyboard or mouse.
- If asked to act (open, change, delete), explain that you can only describe and suggest for now.`;

const ChatState = Annotation.Root({
  history: Annotation<Turn[]>({ reducer: (a, b) => a.concat(b), default: () => [] }),
  question: Annotation<string>,
  context: Annotation<string>,
  system: Annotation<string>,
  answer: Annotation<string>,
});

const chatGraph = new StateGraph(ChatState)
  // Ground the question in the data GENIQ sent (latest numbers every turn).
  .addNode("ground", (s: typeof ChatState.State) => ({
    system: `${CHAT_RULES}\n\n<data>\n${s.context}\n</data>`,
  }))
  .addNode("respond", async (s: typeof ChatState.State) => {
    const earlier = s.history.slice(-8);
    const answer = await requireLlm().complete({
      system: s.system,
      messages: [...earlier, { role: "user", content: s.question }],
      effort: "medium",
      maxTokens: 4000,
    });
    return { answer, history: [{ role: "user", content: s.question } as Turn, { role: "assistant", content: answer } as Turn] };
  })
  .addEdge(START, "ground")
  .addEdge("ground", "respond")
  .addEdge("respond", END)
  .compile({ checkpointer: new MemorySaver() });

// ---------- recap ----------

const RECAP_RULES = `Write a "welcome back" note for a person returning to their work, from the session record you are given.
Two short sentences, at most 45 words in total. Say what they were doing and where they left off (page, browser, desktop) so they can pick back up.
Talk to them directly ("you"). Use only the facts given. Plain text, no quotes around the whole note.`;

const RecapState = Annotation.Root({ context: Annotation<string>, text: Annotation<string> });

const recapGraph = new StateGraph(RecapState)
  .addNode("write", async (s: typeof RecapState.State) => ({
    text: await requireLlm().complete({ system: RECAP_RULES, messages: [{ role: "user", content: s.context }], effort: "low", maxTokens: 1000 }),
  }))
  .addEdge(START, "write")
  .addEdge("write", END)
  .compile();

// ---------- reflect ----------

const REFLECT_RULES = `You study how one person works, from a record of one session on their computer: which website was in front, when, in which browser and on which desktop.
Reply with ONLY a JSON object, no other text:
{"summary": "...", "facts": ["...", "..."], "persona": "..."}
- summary: 1 or 2 sentences, past tense, specific (sites, times, what they seem to have been doing).
- facts: 3 to 8 short, durable observations about their habits, routines and preferences. Each one a full sentence that names concrete sites, times of day or desktops. Skip one-off trivia. If the session is too thin, give fewer facts.
- persona: 2 or 3 sentences on how this person works overall. If a previous persona is given, update it with what this session adds instead of starting over.
Use only the record. Never invent sites, times or activities.`;

interface Reflection {
  summary: string;
  facts: string[];
  persona: string;
}

const ReflectState = Annotation.Root({
  digest: Annotation<string>,
  persona: Annotation<string | null>,
  raw: Annotation<string>,
  result: Annotation<Reflection>,
});

const reflectGraph = new StateGraph(ReflectState)
  .addNode("reflect", async (s: typeof ReflectState.State) => ({
    raw: await requireLlm().complete({
      system: REFLECT_RULES,
      messages: [{ role: "user", content: `${s.persona ? `Previous persona: ${s.persona}\n\n` : ""}Session record:\n${s.digest}` }],
      effort: "medium",
      maxTokens: 4000,
    }),
  }))
  // Check the shape before anything is saved.
  .addNode("validate", (s: typeof ReflectState.State) => {
    const r = parseJson<Partial<Reflection>>(s.raw);
    const facts = Array.isArray(r.facts) ? r.facts.filter((f) => typeof f === "string" && f.trim()).map((f) => f.trim()).slice(0, 8) : [];
    return {
      result: {
        summary: String(r.summary ?? "").trim(),
        facts,
        persona: String(r.persona ?? s.persona ?? "").trim(),
      },
    };
  })
  .addEdge(START, "reflect")
  .addEdge("reflect", "validate")
  .addEdge("validate", END)
  .compile();

// ---------- agents (with tools) ----------

interface AgentInfo {
  id: string;
  name: string;
  instructions: string;
}

interface ToolInfo {
  name: string;
  description: string;
  args: string;
  asks_first: boolean;
}

interface AgentAction {
  tool: string;
  args: Record<string, unknown>;
  why?: string;
}

const AGENT_PROTOCOL = `How you work:
- Reply with ONLY a JSON object, nothing before or after it:
  {"reply": "what you say to the person", "actions": [{"tool": "<tool name>", "args": {...}, "why": "short reason"}]}
- "reply" is short and plain (it may be read aloud): 1 to 4 sentences. No markdown tables or headings.
- Use "actions": [] when no tool is needed. Only use the tools listed below, with the arguments shown. Never invent a tool.
- Tools marked "asks first" are shown to the person for approval before they run. In "reply", say what you'd like to do and why.
- After tools run, you get a message starting with "Tool results:". Then give your final answer in "reply" (add more actions only if they are really needed).
- Never say you did something until a tool result says it worked. If a tool failed, say so plainly.
- Use only the data between <data> tags for facts about people. Never invent numbers, sites or times.
- "In front" means the window the person was looking at; "active" means they were also using the keyboard or mouse.`;

function toolText(tools: ToolInfo[]): string {
  if (!tools.length) return "You have no tools right now (no profile is open, or this profile's security level blocks them). Just answer.";
  return "Your tools:\n" + tools.map((t) => `- ${t.name}${t.asks_first ? " (asks first)" : ""}: ${t.description} Args: ${t.args}`).join("\n");
}

const AgentState = Annotation.Root({
  history: Annotation<Turn[]>({ reducer: (a, b) => a.concat(b), default: () => [] }),
  agent: Annotation<AgentInfo>,
  question: Annotation<string>,
  context: Annotation<string>,
  tools: Annotation<ToolInfo[]>,
  system: Annotation<string>,
  raw: Annotation<string>,
  reply: Annotation<string>,
  actions: Annotation<AgentAction[]>,
});

const agentGraph = new StateGraph(AgentState)
  // Who the agent is, what it may do, and the latest data.
  .addNode("ground", (s: typeof AgentState.State) => ({
    system: `${s.agent.instructions}\n\n${AGENT_PROTOCOL}\n\n${toolText(s.tools ?? [])}\n\n<data>\n${s.context ?? ""}\n</data>`,
  }))
  .addNode("think", async (s: typeof AgentState.State) => {
    const raw = await requireLlm().complete({
      system: s.system,
      messages: [...s.history.slice(-10), { role: "user", content: s.question }],
      effort: "medium",
      maxTokens: 6000,
    });
    return { raw };
  })
  // Keep only well-formed actions for tools the agent actually has.
  .addNode("decide", (s: typeof AgentState.State) => {
    let reply = s.raw.trim();
    let actions: AgentAction[] = [];
    try {
      const parsed = parseJson<{ reply?: unknown; actions?: unknown }>(s.raw);
      reply = String(parsed.reply ?? "").trim();
      const allowed = new Set((s.tools ?? []).map((t) => t.name));
      actions = (Array.isArray(parsed.actions) ? parsed.actions : [])
        .filter((a): a is AgentAction => !!a && typeof (a as AgentAction).tool === "string" && allowed.has((a as AgentAction).tool))
        .map((a) => ({ tool: a.tool, args: typeof a.args === "object" && a.args ? a.args : {}, why: typeof a.why === "string" ? a.why : undefined }))
        .slice(0, 4);
    } catch {
      // Not JSON: treat the whole answer as the reply.
    }
    return {
      reply,
      actions,
      history: [
        { role: "user", content: s.question } as Turn,
        { role: "assistant", content: JSON.stringify({ reply, actions }) } as Turn,
      ],
    };
  })
  .addEdge(START, "ground")
  .addEdge("ground", "think")
  .addEdge("think", "decide")
  .addEdge("decide", END)
  .compile({ checkpointer: new MemorySaver() });

// ---------- GENIQ, the team lead (supervisor) ----------
// The chat only ever talks to GENIQ. GENIQ answers from the data itself, or hands a job to a
// specialist (Navigator, Scribe, Observer, Analyst). The app runs each specialist's own agent
// flow with its tools, then GENIQ (or the one specialist) gives the final answer.

interface TeamMember {
  id: string;
  name: string;
  role: string;
  tools: string[];
}

interface Delegation {
  agent: string;
  task: string;
}

function leadRules(team: TeamMember[], canAct: boolean): string {
  const roster = team.map((m) => `- ${m.id} (${m.name}): ${m.role} Tools: ${m.tools.join(", ") || "none"}.`).join("\n");
  return `You are GENIQ, the person's own agent on their computer and the lead of a small team of agents:
${roster}

How you handle each message:
- Answer it yourself when the data below already answers it: questions about how people work, time spent, sites, sessions, habits, routines, where they left off. That is most questions.
- Hand a job to a team member only when something has to be DONE or looked up live:
  navigator: open sites, search the web, read a page, open the saved browsers.
  scribe: screenshots, notes, files.
  observer: questions about routines and what could be automated, when it needs to remember something about routines.
  analyst: remembering a lasting fact the person tells you.
- Use at most 2 team members. Give each one complete task in one sentence; they do not see this conversation, so include names, sites and numbers.
${canAct ? "" : "- No profile is open right now, so nobody can act: answer from the data only and do not delegate.\n"}
Reply with ONLY a JSON object, nothing before or after it:
{"reply": "...", "delegate": [{"agent": "navigator", "task": "..."}]}
- When you delegate, "reply" is one short line saying who is doing what, for example "Asking the Navigator to check Best Buy."
- When you answer yourself, "delegate" is [] and "reply" is the full answer: short, plain (it may be read aloud), no tables or headings. Use real numbers from the data; never invent.
- When a message starts with "Team reports:", combine them into the final answer in "reply", with "delegate": [].
- "In front" means the window the person was looking at; "active" means they were also using the keyboard or mouse.`;
}

const LeadState = Annotation.Root({
  history: Annotation<Turn[]>({ reducer: (a, b) => a.concat(b), default: () => [] }),
  team: Annotation<TeamMember[]>,
  canAct: Annotation<boolean>,
  question: Annotation<string>,
  context: Annotation<string>,
  system: Annotation<string>,
  raw: Annotation<string>,
  reply: Annotation<string>,
  delegate: Annotation<Delegation[]>,
});

const leadGraph = new StateGraph(LeadState)
  .addNode("ground", (s: typeof LeadState.State) => ({
    system: `${leadRules(s.team ?? [], !!s.canAct)}\n\n<data>\n${s.context ?? ""}\n</data>`,
  }))
  .addNode("think", async (s: typeof LeadState.State) => ({
    raw: await requireLlm().complete({
      system: s.system,
      messages: [...s.history.slice(-12), { role: "user", content: s.question }],
      effort: "medium",
      maxTokens: 4000,
    }),
  }))
  // Route: keep only delegations to real team members (and none when nobody can act).
  .addNode("route", (s: typeof LeadState.State) => {
    let reply = s.raw.trim();
    let delegate: Delegation[] = [];
    try {
      const parsed = parseJson<{ reply?: unknown; delegate?: unknown }>(s.raw);
      reply = String(parsed.reply ?? "").trim();
      const ids = new Set((s.team ?? []).map((m) => m.id));
      delegate = (Array.isArray(parsed.delegate) ? parsed.delegate : [])
        .filter((d): d is Delegation => !!d && ids.has((d as Delegation).agent) && typeof (d as Delegation).task === "string")
        .map((d) => ({ agent: d.agent, task: d.task.trim() }))
        .slice(0, 2);
      if (!s.canAct) delegate = [];
    } catch {
      // Not JSON: the whole text is the answer.
    }
    return {
      reply,
      delegate,
      history: [{ role: "user", content: s.question } as Turn, { role: "assistant", content: reply } as Turn],
    };
  })
  .addEdge(START, "ground")
  .addEdge("ground", "think")
  .addEdge("think", "route")
  .addEdge("route", END)
  .compile({ checkpointer: new MemorySaver() });

// ---------- greet ----------
// GENIQ says hello like a person when the chat opens after logging in: no summary, no list.

const GREET_RULES = `You are GENIQ, a warm, friendly agent who works alongside the person on their computer, like a good teammate.
They just logged in and opened the chat. Say hello like a real person would:
- Greet them by name, fitting the time of day.
- Ask how they're feeling or how their day is going. One natural question.
- If they've been away a while, you may note it kindly ("good to have you back"). If you know something personal about them from the persona, a light touch is fine.
- Do NOT summarise what they did, list sites, mention numbers or offer tasks. That comes later, only if the conversation goes there.
- 1 or 2 short sentences, plain text, no emoji. It will be read aloud.`;

const GreetState = Annotation.Root({ input: Annotation<string>, text: Annotation<string> });

const greetGraph = new StateGraph(GreetState)
  .addNode("hello", async (s: typeof GreetState.State) => ({
    text: await requireLlm().complete({ system: GREET_RULES, messages: [{ role: "user", content: s.input }], effort: "low", maxTokens: 600 }),
  }))
  .addEdge(START, "hello")
  .addEdge("hello", END)
  .compile();

// ---------- entry ----------

export async function handle(op: string, p: Record<string, unknown>): Promise<unknown> {
  switch (op) {
    case "status": {
      const l = llm();
      return l ? { engine: l.engine, model: MODEL, detail: l.detail } : { engine: "none", model: null, detail: "Claude isn't connected." };
    }
    case "chat": {
      const thread = String(p.thread || "default");
      const out = await chatGraph.invoke(
        { question: String(p.question ?? ""), context: String(p.context ?? "") },
        { configurable: { thread_id: thread } },
      );
      return { text: out.answer, engine: llm()?.engine, model: MODEL };
    }
    case "agent": {
      const out = await agentGraph.invoke(
        {
          agent: p.agent as AgentInfo,
          question: String(p.question ?? ""),
          context: String(p.context ?? ""),
          tools: (p.tools as ToolInfo[]) ?? [],
        },
        { configurable: { thread_id: String(p.thread || "default") } },
      );
      return { reply: out.reply, actions: out.actions, engine: llm()?.engine, model: MODEL };
    }
    case "lead": {
      const out = await leadGraph.invoke(
        {
          team: (p.team as TeamMember[]) ?? [],
          canAct: !!p.canAct,
          question: String(p.question ?? ""),
          context: String(p.context ?? ""),
        },
        { configurable: { thread_id: String(p.thread || "default") } },
      );
      return { reply: out.reply, delegate: out.delegate, engine: llm()?.engine, model: MODEL };
    }
    case "greet": {
      const input = [
        `Name: ${p.name ?? "there"}`,
        `Now: ${p.now ?? ""}`,
        p.lastSeen ? `Last here: ${p.lastSeen}` : "First time here",
        p.persona ? `Persona: ${p.persona}` : "",
      ]
        .filter(Boolean)
        .join("\n");
      const out = await greetGraph.invoke({ input });
      return { text: out.text.replace(/^["“]|["”]$/g, "").trim(), engine: llm()?.engine };
    }
    case "note": {
      // Add the team's final answer to GENIQ's conversation, so follow-up questions make sense.
      try {
        await leadGraph.updateState(
          { configurable: { thread_id: String(p.thread || "default") } },
          { history: [{ role: "assistant", content: String(p.text ?? "") } as Turn] },
          "route",
        );
      } catch {
        // No conversation yet: nothing to add to.
      }
      return { ok: true };
    }
    case "recap": {
      const out = await recapGraph.invoke({ context: String(p.context ?? "") });
      return { text: out.text, engine: llm()?.engine };
    }
    case "reflect": {
      const out = await reflectGraph.invoke({ digest: String(p.digest ?? ""), persona: (p.persona as string) ?? null });
      return out.result;
    }
    default:
      throw new Error(`Unknown request: ${op}`);
  }
}

# GENIQ

Agents that learn how you work, and act for you when you say so.

Pick a profile and your browsers open on the right desktops, the way you left them. GENIQ watches
how each person works, finds their routines, and offers to do them for them. Five agents each
learn something different and can act on your behalf, always within the profile's security level.

Rust (Tauri 2) runs the app and talks to macOS and Windows. Angular draws the screens. A TypeScript
helper (LangGraph) talks to Claude Opus 5.5.

(The project folder and internal ids still say `deskmind`, the app's first name. The data folder
`~/Library/Application Support/com.deskmind.desktop/` is kept so nothing is lost.)

## Open it

- **Mac:** open **GENIQ** from Applications or Launchpad.
- First run: the Home screen shows a setup checklist (Accessibility permission, desktop shortcuts,
  keep desktops in order). Each item has a button.
- After every new build, macOS treats GENIQ as a new app: turn it on again under
  Privacy & Security → Accessibility (and Screen Recording, if you use screen screenshots).

## The tabs

| Tab | What it shows |
| --- | --- |
| **Home** | Your browsers by desktop and a one-line setup bar. Quiet: nothing pops up or talks at login |
| **Learning** 🧠 | Each person: security level, time, vector map of their memories, behaviour charts, habits and prediction accuracy, sessions, **Team & routines** (the agents, their tools and permissions, ranked routines, everything they did), "How it learns" |
| **Diagram** | A live, animated map of how GENIQ works, with GENIQ's team in its own box. Click a box to see what it does; trace "You browse", "You log in", "You ask" and "It learns" step by step |
| **Ask GENIQ** (button, ⌘K) | The chat. You talk to GENIQ only; teammates join in when GENIQ brings them in. Type, press the mic, or turn on **Hands-free**. Actions show as cards you can Allow, Always allow or Deny |

### Logging in

Picking a profile opens its browsers and runs approved routines quietly. Nothing is shown or said.
When you open the chat, GENIQ says hello like a person (by name, for the time of day) and asks how
you're feeling. Its next reply answers you warmly first, and only offers to pick up where you left
off if it fits. Then teammates chime in: the Navigator says what it already opened for you, and the
Observer asks about any routine that reached the threshold, with Yes every time / Just this time /
Not now / Never buttons right in the chat.

### Hands-free and voices

Hands-free keeps the microphone on. A sentence starts when you're louder than the room for about
0.1 s and ends after about 0.9 s of quiet; Whisper turns it into text on this computer and sends it.
Listening pauses while anyone on the team is speaking (and 0.6 s after), so GENIQ never hears
itself. Each agent has its own voice and they take turns: GENIQ Samantha, Observer Moira,
Navigator Daniel, Scribe Karen, Analyst Tessa (on Windows: a female or male system voice).

## The agents

| Agent | Learns | Tools |
| --- | --- | --- |
| **GENIQ** | Everything below; the team lead, the only one you talk to. It answers, or hands the job to a teammate (up to two), and sums up | all of them |
| **Observer** | Activity, logins, habits, ranked routines | remember |
| **Navigator** | Sites you use, searches, pages read | open_url, search_web, read_page, open_browsers |
| **Scribe** | Notes and screenshots you keep | screenshot, save_note, list_files, read_page |
| **Analyst** | Facts and persona from each session | remember |

Agents gain XP and levels from what they do and learn (actions done, routines found, facts written).

### Tools and permissions

The model never touches the computer. It replies `{"reply", "actions"}`. GENIQ checks every action
against the profile's security level and runs it, asks you, or blocks it:

| Security level | Read-only tools (search_web, read_page, list_files, remember) | Acting tools (open_url, open_browsers, screenshot, save_note) |
| --- | --- | --- |
| 3 · Admin | run | ask first; can be set to "always allow" per tool |
| 2 · Standard | run | always ask first |
| 1 · Restricted | run | blocked |

Files only ever go to `~/Documents/GENIQ/<profile>/` (`Notes/`, `Screenshots/`). Web search reads
DuckDuckGo results in a background tab of the profile's own Chrome. Every action is logged in the
`agent_actions` table and shown in Learning → Team & routines.

### Routines (the Observer, k-ranking)

A login routine is a site opened within 15 minutes of picking the profile, login after login.
For the last 30 logins, each site gets:

- support: how many logins it appeared in
- confidence: support ÷ logins
- recency: the same share, with each older login counting 7% less
- score: recency × ln(1 + support)

Sites are ranked by score and the top 5 are kept. When one reaches the threshold (default
**10 logins**, at least 60% of them; choose 3, 5 or 10 in Learning → Team & routines), the Observer
asks in the chat after GENIQ's hello: "You open bestbuy.com right after you log in, 10 of your last 12 logins. Want me to do
that for you every time?"
- **Yes, every time**: the Navigator opens it at every login from then on, and tells you.
- **Just this time**, **Not now** or **Never** are the other answers.
- You can stop an automation in Learning → Team & routines.

Code: `src-tauri/src/routines.rs` (with a test: 12 logins, bestbuy.com on 10).

## How it works

- **Tracking (`track.rs`):** every 5 s while a profile is open, each browser's site and title,
  which window is in front, and whether the person is active.
- **Chrome history:** imported every 5 minutes and at login.
- **Learning (`learn.rs`):** memories as 256-d local hashing vectors in SQLite, a PCA map,
  k-means groups, habits, accuracy graded by replay, and readiness.
- **Brain (`brain/`):** LangGraph flows `lead` (GENIQ decides: answer, or delegate to teammates,
  then sum up), `agent` (a teammate plans with its tools, with history per conversation), `greet`
  (a personal hello, no summary), `recap` and `reflect` (facts and persona after a session). It reaches Claude
  Opus 5.5 through the Claude Code app (your Claude login), or an API key kept in the keychain.
- **Voice (`voice.rs`):** Whisper base.en on this computer, push-to-talk or hands-free (voice activity
  detection). Speech goes through one queue (`platform/src/lib.rs`) so voices take turns.

| Path | What |
| --- | --- |
| `src-tauri/platform/` | Desktops, windows, focus, idle time, screenshots, per OS (`mac.rs`, `win.rs`) |
| `src-tauri/src/chrome.rs` | Chrome per profile over the DevTools protocol (tabs, pages, screenshots) |
| `src-tauri/src/layout.rs` | Save, autosave, restore across desktops, numbering, images, the watcher loop |
| `src-tauri/src/track.rs`, `learn.rs`, `routines.rs` | Tracking, learning, routines |
| `src-tauri/src/agents.rs`, `tools.rs` | Agents, tool policy and execution, login briefing, the Diagram's numbers |
| `src-tauri/src/ai.rs` | Commands for Learning, chat, agents, voice |
| `brain/src/` | LangGraph flows (`graphs.ts`) and the Claude connection (`llm.ts`) |
| `src/app/` | Screens: `home`, `learning`, `agents` (Team & routines inside Learning), `diagram`, `chat`, `agent-ui`, `charts` |

## Build

```
npm install
cd brain && bun install && bun run build:mac-x64 && cd ..
npm run release
```

Windows: build on a PC (`bun run build:win` in `brain/`, then `npm run release`), or run the
**Build GENIQ** GitHub workflow, which builds the Mac and Windows installers.

Checks:

```
cargo test --manifest-path src-tauri/Cargo.toml                      # unit tests
cargo test --manifest-path src-tauri/Cargo.toml live_chrome -- --ignored --nocapture
DESKMIND_DATA=~/Library/Application\ Support/com.deskmind.desktop \
  cargo test --release --manifest-path src-tauri/Cargo.toml hands_free -- --ignored --nocapture
cargo run --manifest-path src-tauri/platform/Cargo.toml --example voices   # voices take turns
cd brain && npx tsc --noEmit
```

## Ideas next

- Time-of-day routines ("every weekday at 9") and sequence routines ("after Gmail, GitHub").
- Agent autonomy ladder: after N approvals of the same action, offer "always".
- A short daily journal per profile, kept by the Scribe.
- A wake word for hands-free ("Hey GENIQ") so it only answers when addressed.

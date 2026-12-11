/**
 * AEL for pi: checks the agent's edits against the repository's committed `.ael/` spec.
 *
 * `ael hook install pi` writes this file to `.pi/extensions/ael.ts`, or to the pi agent
 * directory with `--global`. `pi install npm:@0xff-ai/ael` loads it through `package.ts`.
 * In a repository whose base revision has no `.ael/`, every hook prints nothing.
 *
 * | pi event               | `ael hook pi` | Effect                                              |
 * | ---------------------- | ------------- | --------------------------------------------------- |
 * | `before_agent_start`   | session-start | the system map, as a system prompt section          |
 * | `tool_result`          | post-tool-use | new or resolved errors, added to the tool result    |
 * | `agent_before_settle`  | stop          | open errors continue the run once, then only notify |
 */
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";

type Install = { readonly bin: string; readonly base: string | null };

// `ael hook install pi --bin <path> --base <rev>` rewrites the next line.
const INSTALLED: Install = { bin: "ael", base: null };

type HookEvent = "session-start" | "post-tool-use" | "stop";
type Response = { readonly decision: "block" | "context" | "notice"; readonly message: string };

/** Tools that can change files. A result of one runs a check, even a failed one. */
const MUTATING_TOOLS: ReadonlySet<string> = new Set(["edit", "write", "bash"]);
/** The same limit as a Claude Code hook; Esc stops a post-tool-use check early (`ctx.signal`). */
const HOOK_TIMEOUT_MS = 60_000;
/**
 * pi passes `ctx.signal` only while a run is active, so Esc cannot stop session start or stop,
 * which run before and after it. A shorter limit keeps a stuck check from holding pi for a minute;
 * 15 s is arbitrary, and well above a cold compile here.
 */
const UNINTERRUPTIBLE_TIMEOUT_MS = 15_000;
const MAP_SECTION = "ael_system_map";
const CHECK_MESSAGE = "ael-check";

/**
 * The npm package and an installed file can both load in one pi process. The first instance
 * that starts a session owns it, so a session gets each check once.
 */
const OWNERS = Symbol.for("ael.pi.session-owners");

function sessionOwners(): Map<string, object> {
  const registry: typeof globalThis & { [OWNERS]?: Map<string, object> } = globalThis;
  registry[OWNERS] ??= new Map();
  return registry[OWNERS];
}

function parseResponse(stdout: string): Response | undefined {
  const line = stdout.trim();
  if (line === "") return undefined;
  const unexpected = (cause?: unknown) =>
    new Error(`unexpected \`ael hook pi\` output: ${line}`, { cause });
  let value: unknown;
  try {
    value = JSON.parse(line);
  } catch (error) {
    throw unexpected(error);
  }
  if (typeof value === "object" && value !== null && "decision" in value && "message" in value) {
    const { decision, message } = value;
    if (
      (decision === "block" || decision === "context" || decision === "notice") &&
      typeof message === "string"
    ) {
      return { decision, message };
    }
  }
  throw unexpected();
}

const errorText = (error: unknown): string => (error instanceof Error ? error.message : String(error));

function notify(ctx: ExtensionContext, message: string, level: "info" | "warning"): void {
  if (ctx.hasUI) ctx.ui.notify(message, level);
}

export function createAelExtension(install: Install) {
  return function ael(pi: ExtensionAPI): void {
    const owner = {};
    let owns = false;
    /** True after a blocked stop continued the run, until the next run starts. */
    let stopHookActive = false;
    /** Calls whose nested calls changed files: codemode scripts and other tool callers. */
    const changedCalls = new Set<string>();
    let failureShown = false;

    // A broken hook fails open, like a Claude Code hook error: the agent keeps working, and
    // the person sees the first failure until a hook succeeds again.
    function hookFailed(ctx: ExtensionContext, detail: string): undefined {
      if (!failureShown) notify(ctx, `AEL: ${detail}`, "warning");
      failureShown = true;
      return undefined;
    }

    async function hook(
      event: HookEvent,
      ctx: ExtensionContext,
      flags: readonly string[] = [],
    ): Promise<Response | undefined> {
      const args = ["hook", "pi", event, "--session-id", ctx.sessionManager.getSessionId(), ...flags];
      if (install.base !== null) args.push("--base", install.base);
      const command = `${install.bin} hook pi ${event}`;
      let result;
      try {
        result = await pi.exec(install.bin, args, {
          cwd: ctx.cwd,
          timeout: event === "post-tool-use" ? HOOK_TIMEOUT_MS : UNINTERRUPTIBLE_TIMEOUT_MS,
          ...(ctx.signal === undefined ? {} : { signal: ctx.signal }),
        });
      } catch (error) {
        return hookFailed(ctx, `cannot run \`${install.bin}\`: ${errorText(error)}`);
      }
      if (result.killed) {
        return ctx.signal?.aborted ? undefined : hookFailed(ctx, `\`${command}\` did not finish`);
      }
      if (result.code !== 0) {
        return hookFailed(ctx, `\`${command}\` exited ${result.code}: ${result.stderr.trim()}`);
      }
      let response;
      try {
        response = parseResponse(result.stdout);
      } catch (error) {
        return hookFailed(ctx, errorText(error));
      }
      failureShown = false;
      return response;
    }

    pi.on("session_start", (_event, ctx) => {
      const owners = sessionOwners();
      const id = ctx.sessionManager.getSessionId();
      owns = !owners.has(id);
      if (owns) owners.set(id, owner);
      stopHookActive = false;
      changedCalls.clear();
    });

    pi.on("session_shutdown", (_event, ctx) => {
      const owners = sessionOwners();
      const id = ctx.sessionManager.getSessionId();
      if (owners.get(id) === owner) owners.delete(id);
      owns = false;
    });

    pi.on("before_agent_start", async (event, ctx) => {
      if (!owns) return;
      stopHookActive = false;
      const response = await hook("session-start", ctx);
      const sections = event.systemPromptOptions.sections;
      if (response?.decision === "context") {
        sections[MAP_SECTION] = response.message;
      } else {
        delete sections[MAP_SECTION];
        if (response !== undefined) notify(ctx, response.message, "warning");
      }
    });

    pi.on("tool_result", async (event, ctx) => {
      if (!owns) return;
      const changed = changedCalls.delete(event.toolCallId) || MUTATING_TOOLS.has(event.toolName);
      if (!changed) return;
      // A nested result reaches only its caller's script, so the caller's result gets one
      // check after all of its changes.
      if (event.parentToolCallId !== undefined) {
        changedCalls.add(event.parentToolCallId);
        return;
      }
      const response = await hook("post-tool-use", ctx);
      if (response === undefined) return;
      if (response.decision === "notice") {
        notify(ctx, response.message, "warning");
        return;
      }
      return {
        content: [...event.content, { type: "text", text: response.message }],
        // Replacing `content` alone would drop the structured result.
        ...(event.structuredContent === undefined
          ? {}
          : { structuredContent: event.structuredContent }),
      };
    });

    pi.on("agent_before_settle", async (event, ctx) => {
      if (!owns || event.outcome !== "completed") return;
      const response = await hook("stop", ctx, stopHookActive ? ["--stop-hook-active"] : []);
      if (response === undefined) return;
      if (response.decision !== "block") {
        notify(ctx, response.message, "warning");
        return;
      }
      // The run ends on an assistant message, so `event.context` cannot continue yet; the
      // message added here makes it continuable, and pi checks that after it commits it.
      stopHookActive = true;
      return {
        entries: [
          ...event.entries,
          { type: "custom_message", customType: CHECK_MESSAGE, content: response.message, display: true },
        ],
        continue: true,
      };
    });

    pi.on("agent_settled", () => {
      changedCalls.clear();
    });
  };
}

export default createAelExtension(INSTALLED);

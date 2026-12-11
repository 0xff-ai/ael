# AEL

AEL binds a repository's intent, architecture, behavior, and reasoning to its source code, so that people and coding agents work with clarity and rigor.

## Language

### Integrations

**Integration**:
A managed piece of configuration that `ael hook install` writes into an agent or into Git: the Claude Code hooks and skill, the Git pre-commit hook, or the pi extension and skill.
_Avoid_: Hook (for the whole set), plugin, adapter

**Agent skill**:
The `ael` skill text that `ael setup` and `ael hook install` write where an agent loads it: `.agents/skills/ael/SKILL.md`, `.claude/skills/ael/SKILL.md`, or `.pi/skills/ael/SKILL.md`. pi loads `.agents/` and `.pi/` both, so a repository that uses pi gets the `.pi/` copy in place of the `.agents/` one.
_Avoid_: Prompt, instructions file

**Agent hook**:
A coding agent's lifecycle event that `ael hook <agent> <event>` handles: session start, post-tool-use, or stop.
_Avoid_: Claude hook (when the agent does not matter), callback

**Hook response**:
What an **Agent hook** tells the agent: a **Block**, a **Context**, or a **Notice**, or nothing.
_Avoid_: Hook output, verdict

**Block**:
A **Hook response** that holds open errors which the agent must address before it goes on.

**Context**:
A **Hook response** that holds information for the agent, such as the system map or resolved errors.

**Notice**:
A **Hook response** for the person, not for the agent.
_Avoid_: System message

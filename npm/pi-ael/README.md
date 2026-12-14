# @0xff-ai/pi-ael

The [AEL](https://ael.sh) extension for the [pi](https://pi.dev) coding agent. It checks the
agent's edits against the repository's committed `.ael/` spec and answers the agent with what its
edits added or resolved.

```sh
npm install -g @0xff-ai/ael    # the binary the extension runs
pi install npm:@0xff-ai/pi-ael
```

The extension runs `ael hook pi <event> --session-id <id>` in the session folder, so
`@0xff-ai/ael` (`>= 0.3.0`) must be on `PATH` (`0.2.0` does not include `ael hook pi` and fails
open with one warning). Copying `ael.ts` to `.pi/extensions/ael.ts` loads it per project instead.

| pi event              | Effect                                                       |
| --------------------- | ------------------------------------------------------------ |
| `before_agent_start`  | the system map, fetched once per session as a prompt section |
| `tool_result`         | new or resolved errors, added to the tool result             |
| `agent_before_settle` | open errors continue the run once, then only notify          |

## Environment variables

| Variable | Effect |
| --- | --- |
| `AEL_BIN` | Override the `ael` executable path (default: `ael`). |
| `AEL_PI_MUTATING_TOOLS` | Comma-separated extra tool names that trigger `post-tool-use` checks (defaults: `edit`, `write`, `bash`, `powershell`, `apply_patch`, `exec_command`, `exec`, `multiedit`, non-`view` `str_replace_editor`). |
| `AEL_PI_NO_MAP=1` | Skip `ael_system_map` prompt injection while keeping edit and stop checks. |
| `AEL_PI_DISABLE=1` | Disable all AEL hooks (useful for read-only subagents). |

A repository whose base revision has no `.ael/` gets no feedback, and a hook that cannot run fails
open with one warning.

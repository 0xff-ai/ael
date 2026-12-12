# @0xff-ai/ael-pi

The [AEL](https://ael.sh) extension for the [pi](https://pi.dev) coding agent. It checks the
agent's edits against the repository's committed `.ael/` spec and answers the agent with what its
edits added or resolved.

```sh
npm install -g @0xff-ai/ael    # the binary the extension runs
pi install npm:@0xff-ai/ael-pi
```

The extension runs `ael hook pi <event> --session-id <id>` in the session folder, so `ael` must be
on `PATH`; set `AEL_BIN` to use another binary. Copying `ael.ts` to `.pi/extensions/ael.ts` loads
it per project instead.

| pi event              | Effect                                              |
| --------------------- | --------------------------------------------------- |
| `before_agent_start`  | the system map, as a system prompt section          |
| `tool_result`         | new or resolved errors, added to the tool result    |
| `agent_before_settle` | open errors continue the run once, then only notify |

A repository whose base revision has no `.ael/` gets no feedback, and a hook that cannot run fails
open with one warning.

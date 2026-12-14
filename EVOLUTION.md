# How AEL evolves

AEL is moving fast. We're figuring out what a common language for agentic engineering should look like, and we're doing it in public.

What should a coding agent know about a repository before changing it? How much intent can we recover from code? What belongs in a specification? What can we actually verify? How do we keep all of this useful as a codebase evolves?

We're exploring these questions by building AEL, using it on real codebases, running evaluations, and learning from the people trying it.

If you're using AEL today, you're in a particularly good position to influence where it goes.

## Try things. Tell us what you find.

Some of the most useful feedback comes from seeing what happens when someone applies AEL to a codebase we've never seen before.

We'd love to hear about:

- Something you tried that worked surprisingly well.
- Something you expected AEL to understand differently.
- A concept you found yourself wanting to express.
- How your coding agent approached writing or maintaining a spec.
- A language, framework, or workflow you'd like to use with AEL.
- An idea for an experiment, even if you're unsure whether it would work.

[Join the discussion](https://github.com/0xff-ai/ael/discussions/84). A few lines about what you're doing are enough.

If you hit a bug or a rough edge, ask your coding agent to [file an issue](https://github.com/0xff-ai/ael/issues/new/choose). Have it include a small example, what happened, and what you expected. Check the report for private code before posting.

We move quickly on feedback. A good example can change the direction of a feature or inspire an entirely new one.

## Experiments

We like trying ideas in working code. In the [discussion about logical data modeling](https://github.com/0xff-ai/ael/issues/53), a contributor built a prototype locally and tried it on a banking example. A question about joint accounts got us thinking about how to express both sides of a relationship. Can a customer have no accounts? Can an account have no owners?

We want people to try ideas while questions like these are still open.

Features marked **Experimental** are under active exploration. Their syntax, semantics, and interfaces may change substantially. Some will become part of the language. Others will evolve into something quite different or be retired.

For new experiments that affect how AEL checks a repository, our approach is to make participation explicit. Look for activation instructions in the feature's documentation. Some existing experimental language adapters run automatically on matching files.

## What to expect from releases

Expect changes across the language, schemas, CLI, integrations, and machine-readable outputs. We're comfortable revisiting decisions as we learn. We don't guarantee backward compatibility across releases, including patch releases.

We aim to keep upgrades straightforward, explain significant changes in the [Changelog](https://ael.sh/changelog), and provide migration instructions you can hand to your coding agent.

If you're using AEL in CI, pin the same version locally and in CI. When upgrading, run the new binary against your existing spec and pin file. Review new findings and any changes to the spec or pin file before adopting the new version.

The `main` branch often contains work ahead of the latest published release. Run `ael doc` for documentation that matches your installed binary.

## Growing the language

We want different agents, tools, and engineering teams to understand the same specification. That makes it important to think carefully about where new concepts belong.

| Layer | What belongs here |
| --- | --- |
| **Core** | Concepts that engineering tools need to agree on to understand a repository's intent, architecture, behavior, and reasoning. |
| **Packs** | Optional vocabularies and capabilities for particular engineering domains. |
| **Extensions** | Concepts and conventions specific to a project, organization, or community. |

Packs and extensions give us room to explore new domains while keeping the core language small and coherent.

When proposing a new core concept, ask whether independently developed tools would need to agree on its meaning to work together.

## Language support

You can model a repository's architecture and bind specifications to files in any programming language.

Native language support adds capabilities such as resolving symbols, tracking signatures, and checking static dependencies. Coverage varies across languages, frameworks, and project layouts.

Run `ael doc languages` to see what your installed version understands.

If you're interested in a particular language or framework, [tell us how you'd use it](https://github.com/0xff-ai/ael/discussions/85). A small example of the code or dependency you'd like AEL to recognize is especially useful.

## Follow along

- [Changelog](https://ael.sh/changelog) for what shipped.
- [Roadmap](https://github.com/0xff-ai/ael/discussions/87) for what we're working toward.
- [Open pull requests](https://github.com/0xff-ai/ael/pulls) for work you can try and review.
- [Discussions](https://github.com/0xff-ai/ael/discussions) for ideas, experiences, and design conversations.
- [Spec generation campaign](https://github.com/0xff-ai/ael/issues/39) for improving how agents understand and describe repositories.
- [AEL's own specification](https://ael.sh/w/self) to see how we use AEL to develop AEL.

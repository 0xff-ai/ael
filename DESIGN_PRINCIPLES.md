# AEL design principles

AEL aims to be a common language for developers and coding agents to understand, design, build, and evolve a system together. Five principles guide what we build, what we leave out, and how the language stays useful as codebases and models change.

## 1. Containment is a feature

In the age of AI, adding features is cheap, and it is easy to pile on bells and whistles. For AEL, that instinct is actively counterproductive. Our goal is to constrain the space of possibilities for a coding agent so it operates within a clear, unambiguous model of the system.

Containment means keeping the core vocabulary small and coherent, layering domain concepts and local conventions strictly outside the core, and saying no to speculative complexity that dilutes shared understanding.

## 2. Fast and deterministic

AEL is designed to run across every step of the engineering process: orienting before an edit, navigating architecture, verifying changes, and comparing history. Models are getting dramatically faster. Any tool invoked repeatedly in that loop cannot be slow, or it will end up dominating turn latency and getting bypassed.

Verification runs deterministically and offline, without model calls or heavy builds and live language servers. Given the same specification and source tree, it produces the same findings locally, in CI, and against historical revisions.

## 3. LLMs as first-class partners

Traditional static analysis chases completeness because it assumes no intelligence is there to interpret the gaps. AEL does not need compiler-grade perfection, because there is already intelligence in the loop.

Treating LLMs as first-class participants is the lever that lets AEL stay computationally light. AEL computes the fast, deterministic structural facts and surfaces its blind spots openly rather than guessing, knowing an engineer or coding agent can inspect the surrounding code and fill in the rest. Static sight is not runtime proof, and AEL never pretends that checking structure replaces running tests or human judgment.

## 4. Humans keep oversight

Human attention is the scarcest resource. With LLMs, engineers can scale their output across parallel workstreams, spreading that attention even thinner. Models are getting steadily better at discernment and judgment, meaning they can maintain and evolve a system and its specification largely on their own.

AEL is built around that oversight. Judgment and constraints live in the specification so they accrue and compound as output scales, instead of disappearing into chat threads or getting repeated across reviews. The tooling stays quiet inside the agreed envelope and treats false positives as bugs that erode trust. Only when work violates an established condition or proposes changing the rules themselves does it call for human attention.

## 5. Pragmatic, opinionated bets

AEL's design emerges from real-world engineering practice and pain points, not theoretical purity. Separating language-neutral facts from architectural policy and focusing on what actually breaks in real repositories are deliberate bets forged in practice.

When practice exposes a rough edge or a better trade-off, we would rather revise a bet in the open than accumulate knobs and layers of configuration to avoid making a choice.

---

Markdown specifications rot. They drift out of sync with code, become inaccurate, and actively degrade LLM execution over time. Because models are text-generating machines, they also grow verbose by default, piling up past the point any human will read them and interacting in unpredictable ways as the sprawl grows.

Keeping intent, architecture, behavior, and reasoning structured, concise, and verified beside the code puts them to work before a change is written. The goal is to put software evolution on autopilot within clear boundaries, with human steering at consequential moments.

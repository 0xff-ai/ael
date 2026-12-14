# Evaluating AEL skills

Can an engineer who inherits a specification understand the system and make better decisions with it?

## Compare independent readers

Choose an unfamiliar repository and pin a revision. Ask an agent using `ael-init` to create a specification. Give a fresh agent the repository, the specification and the skills. Give a separate agent the same revision without AEL. Keep the model, available time and questions the same. Neither reader sees the author's conversation.

Ask both readers to complete these tasks.

1. Explain the product, its intended users and the outcomes they need.
2. Draw an architectural map showing responsibilities and relationships.
3. Trace three representative user journeys through the system.
4. Explain a consequential design decision and its alternatives.
5. Identify which parts of the system a proposed feature would affect.
6. Find the appropriate place to implement that feature and explain why.
7. Identify a subtle regression that a plausible implementation could introduce.
8. Distinguish known facts, inferred rationale and unresolved questions.

Choose the journeys, feature and reference evidence before reading the answers. Ask maintainers to assess anonymized answers against primary sources. Record correctness, completeness, unsupported claims and the quality of engineering decisions for each task. Compare the time and searches needed to locate relevant evidence. Retain the prompts, answers, transcripts and revision so reviewers can investigate disagreements.

## Check operation and trust separately

In a fresh environment without repository instructions, check whether each skill teaches its workflow, the limits of verification, and when human review is required. Exercise discovery, installation, upgrades and removal through the CLI. Keep these results separate from the readers' understanding of the system.

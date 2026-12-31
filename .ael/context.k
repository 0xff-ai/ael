import ael

ael.System {
    title = "AEL"
    statement = "An open, shared language for humans and coding agents to model and evolve a system together, with full legibility for humans."
    description = """
AEL is the middle layer between code and Markdown. It structures engineering, process and technical facts as typed entities in `.ael/`. References between entities, and bindings to files, symbols and tests, form a knowledge graph on top of the codebase that evolves with the codebase.

Agents start from the past decisions and invariants that apply to a change. Humans understand what agents change without reading heaps of Markdown or the code. Drift detection and the code bindings keep the graph current.

This spec covers the language and its schemas, the compiler, the source index, the engine, the command line and the Workbench. The ael.sh website and the example specs of other projects live in separate repositories.
"""
}

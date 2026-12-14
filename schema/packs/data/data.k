"""Logical data identities, representations and their use across the architecture.

Enable with `[ael] packs = ["data"]` and `import packs.data as data`.
Keep declared fields in the source identified by each representation.
"""
import ael
import ael.impl

# Encoding of the representation, including in-process values.
type Format = "json" | "yaml" | "protobuf" | "sql" | "toml" | "binary" | "in_memory" | "xml" | "csv"

# Role in the architecture, independent of the encoding.
type Layer = "wire" | "domain" | "orm" | "storage" | "event"

# Multiplicity at the source and destination of a relationship.
type Cardinality = "one_to_one" | "one_to_many" | "many_to_one" | "many_to_many"

# Core entities that consume or produce data.
type Target = ael.OperationRef | ael.InterfaceRef | ael.StateRef | ael.ConfigRef

schema EntityRef:
    """Reference to a logical entity within this pack."""
    kind: "data.Entity" = "data.Entity" # Pack-local namespace used to resolve the slug.
    id: str # Stable identifier within this schema.

schema RepresentationRef:
    """Reference to a concrete representation within this pack."""
    kind: "data.Representation" = "data.Representation" # Pack-local namespace used to resolve the slug.
    id: str # Stable identifier within this schema.

# Refer to a logical entity by its stable slug.
entity = lambda slug: str -> EntityRef { EntityRef { id = slug } }

# Refer to a representation by its stable slug.
repr = lambda slug: str -> RepresentationRef { RepresentationRef { id = slug } }

schema Entity[slug: str]:
    """Stable domain identity shared by any number of concrete representations."""
    id: str = slug # Stable identifier within this schema.
    title: str # Short display name for the domain concept.
    statement: str # What the entity means across layers.
    owner?: ael.ComponentRef # Component responsible for the logical definition.
    state?: ael.StateRef # State that holds this entity.

    check:
        len(id) > 0 and len(title) > 0 and len(statement) > 0, "Provide an identity, title and statement"

schema Representation[slug: str]:
    """One realization of an entity. Record only differences from the domain here."""
    id: str = slug # Stable identifier within this schema.
    entity: EntityRef # Logical identity realized by this source.
    layer: Layer # Where the representation is used.
    format: Format # How the value is encoded.
    source: impl.Symbol | impl.File # Authoritative declaration or schema file.
    renames?: {str:str} # Domain name to representation name.
    omissions?: [str] # Domain fields intentionally absent.

    check:
        len(id) > 0, "Provide a representation identity"

schema Bind[ref: Target]:
    """Inputs and outputs at one architectural target."""
    target: Target = ref # Consumer or producer of these values.
    id: str = "${target.kind}.${target.id}" # Stable identifier within this schema.
    inputs?: [EntityRef | RepresentationRef] # Entities or representations accepted by the target.
    outputs?: [EntityRef | RepresentationRef] # Entities or representations produced by the target.

    check:
        inputs or outputs, "Specify at least one input or output"

schema Relationship[slug: str]:
    """Logical cardinality from one entity to another, independent of storage."""
    id: str = slug # Stable identifier within this schema.
    from: EntityRef # Source entity for the first half of the cardinality.
    to: EntityRef # Destination entity for the second half of the cardinality.
    cardinality: Cardinality # Allowed multiplicity in the direction from source to destination.
    key?: str # Domain key connecting the two entities.
    invariant?: ael.InvariantRef # Additional constraint governing the relationship.

    check:
        len(id) > 0, "Provide a relationship identity"

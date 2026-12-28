
    package store
    import (
        "fmt"
        "github.com/acme/app/pkg/wal"
    )
    const MaxBatch = 64
    var GlobalRegistry = map[string]int{}
    var _ Reader = (*Engine)(nil)
    type Reader interface { Read() error }
    type Engine struct { id int }
    type EngineID = string
    func NewEngine() *Engine { return &Engine{} }
    func (e *Engine) Close() error { return nil }
    
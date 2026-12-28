package p
type Reader interface {
    Read() error
}
type EmptyIface interface{}
type Engine struct {
    id int
}
type EmptyStruct struct{}
type Alias = string

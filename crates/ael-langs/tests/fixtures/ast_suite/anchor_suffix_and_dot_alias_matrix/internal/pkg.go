package pkg
type Server struct{}
func Handle() {}
func (s *Server) Handle() {}
func (s *Server) Serve() {}
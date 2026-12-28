package web

import "example.com/app/store"

func Handle(c *store.Client) { store.Get() }

package api

import (
	"example.com/app/client/v3"
	"example.com/app/store"
)

var shared store.Client

func Serve(c *store.Client) {
	store.Get()
	clientv3.New()
	_ = store.Client{}
}

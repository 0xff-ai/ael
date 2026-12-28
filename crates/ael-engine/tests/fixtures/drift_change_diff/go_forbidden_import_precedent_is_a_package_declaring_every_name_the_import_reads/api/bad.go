package api

import "example.com/app/store"

var bad store.Client

func Bad() { store.Open() }

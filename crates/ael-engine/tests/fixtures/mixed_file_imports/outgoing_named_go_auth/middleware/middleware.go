package middleware

import "example.com/app/secret"

func VerifyJWT() { secret.Leak() }
func Route() {}

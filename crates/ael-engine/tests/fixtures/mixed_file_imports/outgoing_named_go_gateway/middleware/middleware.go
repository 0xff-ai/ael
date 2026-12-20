package middleware

import "example.com/app/secret"

func VerifyJWT() {}
func Route() { secret.Leak() }

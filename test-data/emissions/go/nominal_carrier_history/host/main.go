package main

import (
	"fmt"

	"kio/pkg-owned"
)

func main() {
	pkg := owned.New(struct{}{})
	var original owned.Ticket = pkg.Before.Ticket.Mk()
	var later owned.Ticket_ = pkg.After.Ticket.Mk()
	_ = original
	_ = later
	var _ owned.Pass = *new(owned.OldArg0)
	var _ owned.Pass_ = pkg.After.Pass.Mk()
	fmt.Println("nominal names retained")
}

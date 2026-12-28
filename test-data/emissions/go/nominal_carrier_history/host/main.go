package main

import (
	"fmt"

	"owned"
)

func main() {
	pkg := owned.New(struct{}{})
	// At v2 the old type only survives in consume's signature. Its
	// index must keep its name when after.Wrapped arrives at v3.
	var _ owned.WrappedIndex = *new(owned.ConsumeValueIndex)
	var original owned.Ticket = pkg.Before.Ticket.Mk()
	var later owned.Ticket_ = pkg.After.Ticket.Mk()
	_ = original
	_ = later
	var _ owned.Pass = *new(owned.OldValue)
	var _ owned.Pass_ = pkg.After.Pass.Mk()
	fmt.Println("nominal names retained")
}

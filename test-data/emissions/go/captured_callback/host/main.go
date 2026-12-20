package main

import (
	"fmt"
	"probe"
)

type host string

func (h host) Touch() { fmt.Print(h) }

func (h host) Decorate(callback probe.DecorateCallback) probe.DecorateResult {
	fmt.Print(h)
	return func(value probe.Value) probe.Value {
		fmt.Print("(")
		result := callback(value)
		fmt.Print(")")
		return result
	}
}

func main() {
	a := probe.New(host("A")).Api
	saved := a.Capture()
	b := probe.New(host("B")).Api
	b.Deliver(saved)
	a.Deliver(b.Capture())
	b.Deliver(saved)
	chain := b.Relay(saved)
	c := probe.New(host("C")).Api
	c.Deliver(chain)
	a.Deliver(chain)
	b.Deliver(c.Relay(a.Relay(chain)))
	b.Resume(saved)
	fmt.Println()
}

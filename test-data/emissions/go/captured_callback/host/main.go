package main

import (
	"fmt"
	"probe"
)

type host string

func (h host) Touch() { fmt.Print(h) }

func main() {
	a := probe.New(host("A")).Api
	saved := a.Capture()
	b := probe.New(host("B")).Api
	b.Deliver(saved)
	a.Deliver(b.Capture())
	b.Deliver(saved)
	fmt.Println()
}

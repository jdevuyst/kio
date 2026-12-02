package main

import (
	"fmt"

	k "realpack"
)

type host struct{ calls int }

func (h *host) AuditPrint() { h.calls++ }

func main() {
	h := &host{}
	k.New(h).Main.Run()
	if h.calls != 1 {
		panic(h.calls)
	}
	fmt.Println("ok")
}
